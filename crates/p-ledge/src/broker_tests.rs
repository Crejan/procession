//! The session with the broker, driven line by line with the broker's side played by the tests: real
//! signatures by `ssh-keygen` (a throwaway approvals CA, a broker key it certified), real approvals checked
//! against the CA. The conversation over real TLS against p-age's own code is `tests/broker_tls.rs`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use p_act::broker::{
    ConnectionDocument, FromPledge, NotReadyReason, NotRegisteredReason, Secret32, Signed, Standing, StandingContent,
    ToPledge,
};
use p_act::exchange::{ClearancePolicy, Message, PledgeReason};
use p_act::limits::PING_INTERVAL_SECONDS;
use p_act::rating::Rating;
use p_act::sign::{ApprovalKind, ApprovalTrust, PublicKey, verify_approval};
use p_act::{Document, Request};
use serde_json::{Value, json};

use crate::approvals_tests::{Lab, Svc, approval, dialogs, hold, refusal, settle, yes};
use crate::broker_link::{
    BrokerLink, End, PAUSE_RETRY, RESEND_WITHDRAWALS, RegisterError, SILENCE, Session, SessionConfig, backoff,
};
use crate::broker_state::Withdrawal;
use crate::control::Code;
use crate::testing::guard::{HANG_GUARD, holds, recv};

/// Where the connection stands, and whether the broker sent a certificate, as `pledge status` says it.
#[test]
fn status_follows_the_connection_and_counts_only_a_certificate_for_the_key_there_is() {
    let mut w = W::new();
    let status = |w: &W| crate::status::of(&w.lab.rig.shared);
    let certified = |w: &W| status(w)["purposes"][0]["certificate"].clone();
    assert_eq!((&status(&w)["broker"]["connected"], certified(&w)), (&json!(false), json!(false)));
    w.sign_in();
    let broker = status(&w)["broker"].clone();
    assert_eq!((&broker["connected"], &broker["standing"]), (&json!(true), &json!(false)));
    assert!(broker["since"].is_string());
    let mut content = w.content();
    content.certificates = vec![w.certificate("confirmed")];
    w.send_standing(&content);
    assert_eq!((&status(&w)["broker"]["standing"], certified(&w)), (&json!(true), json!(true)));
    assert_eq!(status(&w)["purposes"][1]["certificate"], false, "none for the automatic key");
    let text = crate::status::text(&status(&w));
    assert!(text.contains("connected since ") && text.contains("  certified\n"), "{text}");
    w.disconnect();
    assert_eq!(status(&w)["broker"]["connected"], false);
    // A certificate of a key that is gone is not the new key's.
    let shared = &w.lab.rig.shared;
    let old = shared.key_with_purpose("confirmed").expect("key").fingerprint;
    let wait = crate::dialog::Wait::up_to(HANG_GUARD);
    shared.retire_key(&old, &crate::holder::Ask { words: "retire", wait: &wait }).expect("retired");
    w.lab.rig.key(crate::shared::KeyMeta::of_purpose("confirmed"));
    let all = status(&w);
    let confirmed = all["purposes"].as_array().expect("purposes").iter().find(|p| p["purpose"] == "confirmed");
    assert_eq!(confirmed.expect("confirmed")["certificate"], false);
}

#[test]
fn a_connection_that_cannot_be_made_is_told_apart_by_closed_codes() {
    for (kind, code) in
        [(std::io::ErrorKind::ConnectionRefused, "unreachable"), (std::io::ErrorKind::InvalidData, "tls")]
    {
        let lab = Lab::stage2();
        let cfg =
            SessionConfig { person: "jan".into(), site_ca: PublicKey::parse(&lab.material.ca_line()).expect("ca") };
        let link = crate::broker_link::start(&lab.rig.shared, cfg, Box::new(move || Err(kind.into())));
        holds("the failure is noted", || link.status().last_failure.is_some());
        link.stop();
        let status = link.status();
        assert_eq!(status.last_failure.map(|(failure, _)| failure.as_str()), Some(code));
        assert!(!status.connected && status.since.is_some());
    }
}

pub(crate) const BINDING: Secret32 = [7; 32];
pub(crate) const NONCE: Secret32 = [9; 32];

fn keygen(args: &[&str]) {
    crate::approvals_tests::keygen(args);
}

/// The broker's side, and pledge's session on a live rig.
pub(crate) struct W {
    pub(crate) lab: Lab,
    pub(crate) link: Arc<BrokerLink>,
    out: Receiver<Vec<u8>>,
    pub(crate) session: Session,
    n: u64,
}

impl W {
    fn new() -> Self {
        Self::of(Lab::stage2())
    }

    pub(crate) fn of(lab: Lab) -> Self {
        let (tx, out) = mpsc::channel();
        let link = BrokerLink::new(tx);
        let _ = lab.rig.shared.link.set(Arc::clone(&link));
        let cfg = Arc::new(SessionConfig {
            person: "jan".into(),
            site_ca: PublicKey::parse(&lab.material.ca_line()).expect("ca"),
        });
        let session = Session::new(Arc::clone(&lab.rig.shared), Arc::clone(&link), cfg, BINDING);
        Self { lab, link, out, session, n: 0 }
    }

    /// Pledge stopped and started again on the same files, with a connection that is not signed in.
    pub(crate) fn restart(self) -> Self {
        let Self { mut lab, session, .. } = self;
        drop(session);
        lab.rig.restart();
        Self::of(lab)
    }

    pub(crate) fn disconnect(&mut self) {
        let cfg = Arc::new(SessionConfig {
            person: "jan".into(),
            site_ca: PublicKey::parse(&self.lab.material.ca_line()).expect("ca"),
        });
        self.session = Session::new(Arc::clone(&self.lab.rig.shared), Arc::clone(&self.link), cfg, BINDING);
        assert!(!self.link.is_ready());
    }

    pub(crate) fn feed(&mut self, message: &ToPledge) -> Result<Vec<Vec<u8>>, End> {
        let line = message.encode().expect("encodes");
        self.session.handle(line.strip_suffix(b"\n").unwrap_or(&line))
    }

    /// The sign-in: returns the line pledge sent in answer to the challenge.
    fn challenge(&mut self) -> Vec<u8> {
        let mut lines = self.feed(&ToPledge::Challenge(NONCE)).expect("challenge");
        assert_eq!(lines.len(), 1);
        lines.remove(0)
    }

    pub(crate) fn sign_in(&mut self) {
        if !self.link.is_ready() {
            self.challenge();
            self.feed(&ToPledge::Ready).expect("ready");
        }
    }

    fn certificate(&self, role: &str) -> String {
        let key = self.lab.rig.shared.key_with_purpose(role).expect("key");
        let dir = &self.lab.material.dir;
        let file = dir.path().join(format!("{role}-stage2.pub"));
        std::fs::write(&file, format!("{}\n", key.public_line())).expect("write");
        keygen(&[
            "-q",
            "-s",
            &dir.path().join("site-ca").to_string_lossy(),
            "-I",
            "id",
            "-n",
            &format!("jan:{role}"),
            "-V",
            "-1m:+1h",
            "-O",
            "clear",
            &file.to_string_lossy(),
        ]);
        std::fs::read_to_string(dir.path().join(format!("{role}-stage2-cert.pub"))).expect("cert").trim().to_owned()
    }

    pub(crate) fn content(&mut self) -> StandingContent {
        let n = self.n;
        self.n += 1;
        StandingContent {
            at: p_act::Timestamp::now().expect("clock"),
            to: "jan".into(),
            nonce: NONCE,
            n,
            blocked: false,
            blocked_keys: vec![],
            withdrawn: vec![],
            certificates: vec![],
            groups: vec!["ops".into()],
            client_release: None,
        }
    }

    fn notice(&self, content: &StandingContent) -> ToPledge {
        let standing = Standing::compose(content).expect("standing");
        let sig = standing.sign(&self.lab.material.signer("broker")).expect("signed by the broker");
        ToPledge::Notice(Signed { doc: standing.as_bytes().to_vec(), sig })
    }

    pub(crate) fn send_standing(&mut self, content: &StandingContent) {
        let notice = self.notice(content);
        self.feed(&notice).expect("standing");
    }

    /// Signed in, with the two approval keys' certificates in the first standing.
    pub(crate) fn ready(&mut self) {
        self.sign_in();
        let mut content = self.content();
        content.certificates = vec![self.certificate("confirmed"), self.certificate("automatic")];
        self.send_standing(&content);
    }

    pub(crate) fn events(&self, name: &str) -> Vec<Value> {
        self.lab.rig.record().into_iter().filter(|e| e["event"] == name).collect()
    }

    pub(crate) fn written(&self) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| self.out.try_recv().ok()).collect()
    }

    /// An agent under a delegation issued through the broker: signed in, a standing (without
    /// certificates), the registration answered, the bundle delivered.
    pub(crate) fn agent(&mut self) -> crate::approvals_tests::Agent {
        let args = Lab::start_args(
            &["admins"],
            Some(crate::approvals_tests::words("open", "none", "none")),
            Some(crate::approvals_tests::words("secret", "lasting", "outage")),
            Some(3600),
        );
        self.start(args).1
    }

    /// The reply of `agents.start` with `args`, and the agent.
    pub(crate) fn start(&mut self, args: crate::agents::StartArgs) -> (Value, crate::approvals_tests::Agent) {
        if !self.link.can_issue() {
            self.sign_in();
            let content = self.content();
            self.send_standing(&content);
        }
        let shared = Arc::clone(&self.lab.rig.shared);
        self.lab.rig.dialogs.push(yes());
        let started = thread::spawn(move || crate::agents::start(&shared, args));
        let line = wait_for_line(self);
        let FromPledge::Delegation(sent) =
            FromPledge::parse(line.strip_suffix(b"\n").expect("line")).expect("a registration")
        else {
            panic!("delegation")
        };
        self.feed(&ToPledge::Registered(sent.agent.delegation.clone())).expect("registered");
        let (data, delegation) = started.join().expect("thread").expect("issued");
        let signer = self.lab.write_bundle(&data, "agent-stage2");
        let id = delegation.id.clone();
        crate::agents::delivered(&self.lab.rig.shared, delegation).expect("delivered");
        (data, crate::approvals_tests::Agent { id, signer })
    }

    pub(crate) fn verifies_with_ca(&self, request: &Request, approval: &str) -> ApprovalKind {
        let ca = PublicKey::parse(&self.lab.material.ca_line()).expect("ca");
        verify_approval(request, approval, ApprovalTrust::SiteCa(&ca))
            .expect("verifies against the approvals CA's single line")
    }
}

// ---------------------------------------------------------------------------

#[test]
fn the_sign_in_is_the_connection_document_signed_by_the_connection_key_over_this_connection() {
    let mut w = W::new();
    let line = w.challenge();
    let FromPledge::Signin(signed) = FromPledge::parse(line.strip_suffix(b"\n").expect("line")).expect("a sign-in")
    else {
        panic!("signin")
    };
    let doc = ConnectionDocument::parse_unverified(signed.doc.clone()).expect("document");
    assert_eq!(
        (doc.person(), doc.nonce(), doc.tls()),
        ("jan", &NONCE, &BINDING),
        "the broker's nonce and this connection's binding"
    );
    let key = w.lab.rig.shared.key_with_purpose("connection").expect("connection key");
    doc.verify(&PublicKey::parse(&key.public_line()).expect("key"), &signed.sig)
        .expect("verifies as connection-v1@procession with ssh-keygen");
    assert!(!w.link.is_ready(), "not ready until the broker says so");
}

#[test]
fn what_is_out_of_order_ends_the_connection_and_carried_is_ignored() {
    let mut w = W::new();
    assert!(matches!(w.feed(&ToPledge::Ready), Err(End::Protocol(_))), "ready before a challenge");
    let mut w = W::new();
    w.challenge();
    assert!(matches!(w.feed(&ToPledge::Challenge(NONCE)), Err(End::Protocol(_))), "a second challenge");
    let mut w = W::new();
    w.sign_in();
    assert!(w.link.is_ready());
    let content = w.content();
    let ToPledge::Notice(signed) = w.notice(&content) else { unreachable!("a notice") };
    for (namespace, host_cert) in [("hosts-v1@procession", None), ("service-v1@procession", Some("x".to_owned()))] {
        let carried = ToPledge::Carried { namespace: namespace.into(), signed: signed.clone(), host_cert };
        assert!(w.feed(&carried).expect("ignored, by type").is_empty(), "{namespace}");
    }
    assert!(matches!(w.session.handle(b"not json"), Err(End::Protocol(_))));
    let mut w = W::new();
    w.sign_in();
    let error = Message::Error(p_act::exchange::ErrorMessage { error: p_act::exchange::ErrorCode::Timeout })
        .encode(ClearancePolicy::Refused)
        .expect("error");
    assert!(matches!(w.session.handle(error.strip_suffix(b"\n").expect("line")), Err(End::Protocol(_))));
}

#[test]
fn a_standing_counts_only_if_it_verifies_is_for_this_person_and_connection_and_is_newer() {
    let mut w = W::new();
    w.sign_in();
    let mut content = w.content();
    content.blocked = true;
    // Verifies, for this person and connection: accepted.
    w.send_standing(&content);
    assert!(w.lab.rig.shared.broker_state.is_blocked());
    assert!(w.link.can_issue());
    // Each way to be ignored, with the state unchanged.
    let mut lifted = w.content();
    lifted.blocked = false;
    let mut other_person = lifted.clone();
    other_person.to = "eva".into();
    let mut other_connection = lifted.clone();
    other_connection.nonce = [1; 32];
    let mut stale = lifted.clone();
    stale.n = 0;
    for (what, notice) in [
        ("another person", w.notice(&other_person)),
        ("another connection", w.notice(&other_connection)),
        ("not newer", w.notice(&stale)),
    ] {
        w.feed(&notice).expect("ignored, not an error");
        assert!(w.lab.rig.shared.broker_state.is_blocked(), "{what}");
    }
    // Not signed by the broker's key (signed by the approvals CA's own key: a different name): ignored.
    let standing = Standing::compose(&lifted).expect("standing");
    let sig = p_act::sign::sign_broker(
        &p_act::sign::Signer::plain(w.lab.material.dir.path().join("site-ca")),
        standing.as_bytes(),
    )
    .expect("signed");
    w.feed(&ToPledge::Notice(Signed { doc: standing.as_bytes().to_vec(), sig })).expect("ignored");
    assert!(w.lab.rig.shared.broker_state.is_blocked(), "not signed as `broker`");
    assert_eq!(w.events("standing-ignored").len(), 4);
    // The right one, newer: the absence of a restriction lifts it.
    w.send_standing(&lifted);
    assert!(!w.lab.rig.shared.broker_state.is_blocked());
}

#[test]
fn approvals_carry_the_certificate_and_verify_against_the_single_site_ca_line_and_not_before_one_is_held() {
    let mut w = W::new();
    let agent = w.agent();
    let (request, sig) = w.lab.make(&agent, &["a"], Rating::HARMLESS);
    // Signed in, but no certificate yet: not signed at all.
    w.sign_in();
    assert_eq!(refusal(&w.lab.connect().ask(&request, &sig)), PledgeReason::Unavailable);
    // The certificates arrive in the standing: now approved, as a service holding only the CA line verifies it.
    let mut content = w.content();
    content.certificates = vec![w.certificate("confirmed"), w.certificate("automatic")];
    w.send_standing(&content);
    let answer = w.lab.connect().ask(&request, &sig);
    assert_eq!(w.verifies_with_ca(&request, approval(&answer)), ApprovalKind::Automatic);
    // A confirmed approval too.
    w.lab.rig.dialogs.push(yes());
    w.lab.rig.dialogs.push(yes());
    let (asked, asked_sig) = w.lab.make(&agent, &["b"], crate::approvals_tests::INTERNAL);
    let answer = w.lab.connect().ask(&asked, &asked_sig);
    assert_eq!(w.verifies_with_ca(&asked, approval(&answer)), ApprovalKind::Confirmed);
}

#[test]
fn a_certificate_the_ca_did_not_sign_for_this_key_is_not_kept() {
    let mut w = W::new();
    w.sign_in();
    let mut content = w.content();
    let good = w.certificate("confirmed");
    // A certificate for the right key and name from another CA.
    let dir = &w.lab.material.dir;
    let key = w.lab.rig.shared.key_with_purpose("automatic").expect("key");
    std::fs::write(dir.path().join("rogue-auto.pub"), format!("{}\n", key.public_line())).expect("write");
    keygen(&[
        "-q",
        "-s",
        &dir.path().join("other-host").to_string_lossy(),
        "-I",
        "id",
        "-n",
        "jan:automatic",
        "-V",
        "-1m:+1h",
        "-O",
        "clear",
        &dir.path().join("rogue-auto.pub").to_string_lossy(),
    ]);
    let rogue = std::fs::read_to_string(dir.path().join("rogue-auto-cert.pub")).expect("cert").trim().to_owned();
    content.certificates = vec![good.clone(), rogue];
    w.send_standing(&content);
    let state = &w.lab.rig.shared.broker_state;
    assert_eq!(state.certificate_for("confirmed").as_deref(), Some(good.as_str()));
    assert!(
        state.certificate_for("automatic").is_none(),
        "the broker's signature on the standing does not make a certificate good"
    );
}

#[test]
fn a_block_and_a_withdrawal_in_a_standing_stop_asking_and_signing_and_a_restart_does_not_lift_them() {
    let mut w = W::new();
    let agent = w.agent();
    w.sign_in();
    let mut content = w.content();
    content.certificates = vec![w.certificate("confirmed"), w.certificate("automatic")];
    w.send_standing(&content);
    let (request, sig) = w.lab.make(&agent, &["a"], Rating::HARMLESS);
    approval(&w.lab.connect().ask(&request, &sig));
    // An administrator blocks the person: refused `blocked` (a passing condition: not kept).
    let mut blocked = w.content();
    blocked.certificates = content.certificates.clone();
    blocked.blocked = true;
    w.send_standing(&blocked);
    let (next, next_sig) = w.lab.make(&agent, &["b"], Rating::HARMLESS);
    assert_eq!(refusal(&w.lab.connect().ask(&next, &next_sig)), PledgeReason::Blocked);
    assert!(
        w.lab
            .rig
            .shared
            .approvals
            .answers
            .answer(&next.hash().to_string(), p_act::Timestamp::now().expect("clock").unix())
            .is_none()
    );
    // A restart: still blocked, until a newer verified standing says otherwise.
    w.lab.rig.restart();
    assert!(w.lab.rig.shared.broker_state.is_blocked());
    let (again, again_sig) = w.lab.make(&agent, &["c"], Rating::HARMLESS);
    assert_eq!(refusal(&w.lab.connect().ask(&again, &again_sig)), PledgeReason::Blocked);
}

#[test]
fn a_withdrawal_by_an_administrator_refuses_what_waits_and_what_comes() {
    let mut w = W::new();
    let agent = w.agent();
    w.sign_in();
    let mut content = w.content();
    content.certificates = vec![w.certificate("confirmed"), w.certificate("automatic")];
    w.send_standing(&content);
    // A request waits for the person.
    w.lab.rig.dialogs.push(hold());
    let (waiting, waiting_sig) = w.lab.make(&agent, &["w"], crate::approvals_tests::INTERNAL);
    let mut svc: Svc = w.lab.connect();
    svc.submit(&waiting, &waiting_sig);
    // Its dialog is up: pledge holds it under its delegation.
    settle(|| dialogs(&w.lab) == 1);
    // The administrator withdraws the delegation.
    let mut withdrawn = w.content();
    withdrawn.certificates = content.certificates.clone();
    withdrawn.withdrawn = vec![agent.id.parse().expect("fingerprint")];
    w.send_standing(&withdrawn);
    assert_eq!(
        refusal(&svc.answer()),
        PledgeReason::DelegationWithdrawn,
        "the waiting request is refused, its dialog closed"
    );
    let (next, next_sig) = w.lab.make(&agent, &["n"], Rating::HARMLESS);
    assert_eq!(refusal(&svc.ask(&next, &next_sig)), PledgeReason::DelegationWithdrawn);
}

#[test]
fn a_block_of_the_delegation_key_refuses_what_waits_under_its_delegations() {
    let mut w = W::new();
    let agent = w.agent();
    w.ready();
    w.lab.rig.dialogs.push(hold());
    let (waiting, waiting_sig) = w.lab.make(&agent, &["w"], crate::approvals_tests::INTERNAL);
    let mut svc: Svc = w.lab.connect();
    svc.submit(&waiting, &waiting_sig);
    crate::approvals_tests::settle(|| crate::approvals_tests::dialogs(&w.lab) == 1);
    let key = w.lab.rig.shared.key_with_purpose("delegation").expect("key");
    let mut blocked = w.content();
    blocked.certificates = vec![w.certificate("confirmed"), w.certificate("automatic")];
    blocked.blocked_keys = vec![key.fingerprint.parse().expect("fingerprint")];
    w.send_standing(&blocked);
    assert_eq!(refusal(&svc.answer()), PledgeReason::Blocked, "the waiting request is refused, its dialog closed");
}

#[test]
fn a_standing_that_cannot_be_saved_refuses_what_waits() {
    let mut w = W::new();
    let agent = w.agent();
    w.ready();
    w.lab.rig.dialogs.push(hold());
    let (waiting, waiting_sig) = w.lab.make(&agent, &["w"], crate::approvals_tests::INTERNAL);
    let mut svc: Svc = w.lab.connect();
    svc.submit(&waiting, &waiting_sig);
    settle(|| dialogs(&w.lab) == 1);
    // The file cannot be written: its temporary name is taken by a directory.
    std::fs::create_dir(w.lab.rig.shared.state_dir().join("broker-state.json.new")).expect("dir");
    let mut withdrawn = w.content();
    withdrawn.certificates = vec![w.certificate("confirmed"), w.certificate("automatic")];
    withdrawn.withdrawn = vec![agent.id.parse().expect("fingerprint")];
    w.send_standing(&withdrawn);
    assert_eq!(refusal(&svc.answer()), PledgeReason::DelegationWithdrawn, "refused, its dialog closed");
    assert_eq!(w.events("standing-ignored").len(), 1, "and said that it could not be kept");
}

#[test]
fn a_blocked_person_starts_no_agent_and_is_not_asked() {
    let mut w = W::new();
    w.ready();
    let mut blocked = w.content();
    blocked.certificates = vec![w.certificate("confirmed"), w.certificate("automatic")];
    blocked.blocked = true;
    w.send_standing(&blocked);
    let shown = w.lab.rig.shown().len();
    w.lab.rig.dialogs.push(yes());
    let started = crate::agents::start(&w.lab.rig.shared, Lab::start_args(&[], None, None, None));
    assert_eq!(started.err(), Some(Code::Refused));
    assert_eq!(w.lab.rig.shown().len(), shown, "no question");
}

#[test]
fn a_request_from_the_broker_is_answered_on_the_connection_and_cancel_closes_its_dialog() {
    let mut w = W::new();
    let agent = w.agent();
    w.ready();
    // submit from the broker; the answer goes out on the link.
    let (request, _) = w.lab.make(&agent, &["x"], Rating::HARMLESS);
    let submit = p_act::exchange::Submit::new(request.clone(), &sig_for(&w, &request)).expect("submit");
    w.feed(&ToPledge::Exchange(Box::new(Message::Submit(submit)))).expect("submit");
    let line = wait_for_line(&w);
    let Message::Answer(answer) =
        Message::parse(line.strip_suffix(b"\n").expect("line"), ClearancePolicy::Refused).expect("answer")
    else {
        panic!("an answer")
    };
    assert_eq!(answer.request, request.hash());
    let p_act::exchange::Outcome::Approved(approved) = answer.outcome else { panic!("approved") };
    assert_eq!(w.verifies_with_ca(&request, approved.approval()), ApprovalKind::Automatic);
    assert_eq!(w.lab.entries()[0]["via"], "broker", "the record says it came by the broker");
    // A request that waits: cancel from the broker closes it, no answer follows.
    w.lab.rig.dialogs.push(hold());
    let (waiting, _) = w.lab.make(&agent, &["y"], crate::approvals_tests::INTERNAL);
    let submit = p_act::exchange::Submit::new(waiting.clone(), &sig_for(&w, &waiting)).expect("submit");
    w.feed(&ToPledge::Exchange(Box::new(Message::Submit(submit)))).expect("submit");
    settle(|| dialogs(&w.lab) == 1);
    let before = ended(&w);
    w.feed(&ToPledge::Exchange(Box::new(Message::Cancel(p_act::exchange::Cancel { request: waiting.hash() }))))
        .expect("cancel");
    settle(|| ended(&w) > before);
    assert!(w.written().is_empty(), "no answer follows a cancel");
    assert!(w.lab.results().iter().any(|(r, _)| r == "cancelled"));
}

fn sig_for(w: &W, request: &Request) -> String {
    p_act::sign::sign_request(&w.lab.material.signer("svc"), request).expect("service signature")
}

pub(crate) fn wait_for_line(w: &W) -> Vec<u8> {
    recv("a line on the link", &w.out)
}

/// How many requests pledge is done with, their answers handed on.
fn ended(w: &W) -> usize {
    w.lab.rig.shared.approvals.stops.ended.load(Ordering::SeqCst)
}

#[test]
fn an_answer_made_for_an_older_connection_is_not_written_to_a_newer_one() {
    let mut w = W::new();
    let agent = w.agent();
    w.ready();
    w.lab.rig.dialogs.push(hold());
    let (waiting, _) = w.lab.make(&agent, &["old"], crate::approvals_tests::INTERNAL);
    let submit = p_act::exchange::Submit::new(waiting.clone(), &sig_for(&w, &waiting)).expect("submit");
    w.feed(&ToPledge::Exchange(Box::new(Message::Submit(submit)))).expect("submit");
    settle(|| dialogs(&w.lab) == 1);
    // The connection ends and a new one begins (a newer generation); the old responder is stale.
    let cfg = Arc::new(SessionConfig {
        person: "jan".into(),
        site_ca: PublicKey::parse(&w.lab.material.ca_line()).expect("ca"),
    });
    let _newer = Session::new(Arc::clone(&w.lab.rig.shared), Arc::clone(&w.link), cfg, BINDING);
    w.lab.rig.shared.approvals.refuse_waiting(|_| true, PledgeReason::Blocked);
    settle(|| ended(&w) == 1);
    assert!(
        w.written().is_empty(),
        "the old connection's answer is not sent on the new one; the request is submitted again and answered from the store"
    );
}

#[test]
fn registration_waits_for_the_broker_and_maps_every_answer() {
    let mut w = W::new();
    // Without a connection, nothing is registered.
    assert_eq!(w.link.register("ssh-ed25519-cert-v01@openssh.com AAAA", "SHA256:x"), Err(RegisterError::Unavailable));
    w.ready();
    let mut lab_agent = w.agent();
    let delegation = w.lab.rig.shared.approvals.delegations.get(&lab_agent.id).expect("a delegation");
    let _ = &mut lab_agent;
    for (answer, expected) in [
        (Some(ToPledgeKind::Registered), Ok(())),
        (Some(ToPledgeKind::Refused(NotRegisteredReason::NotYours)), Err(RegisterError::Refused("not-yours"))),
        (Some(ToPledgeKind::Refused(NotRegisteredReason::Unavailable)), Err(RegisterError::Unavailable)),
    ] {
        let link = Arc::clone(&w.link);
        let (cert, id) = (delegation.certificate.clone(), delegation.id.clone());
        let handle = thread::spawn(move || link.register(&cert, &id));
        let line = wait_for_line(&w);
        let FromPledge::Delegation(sent) =
            FromPledge::parse(line.strip_suffix(b"\n").expect("line")).expect("a delegation message")
        else {
            panic!("delegation")
        };
        assert_eq!(sent.certificate, delegation.certificate);
        let id: p_act::sign::Fingerprint = delegation.id.parse().expect("fingerprint");
        let reply = match answer.expect("some") {
            ToPledgeKind::Registered => ToPledge::Registered(id),
            ToPledgeKind::Refused(reason) => ToPledge::NotRegistered { delegation: id, reason },
        };
        w.feed(&reply).expect("answer");
        assert_eq!(handle.join().expect("thread"), expected);
    }
}

enum ToPledgeKind {
    Registered,
    Refused(NotRegisteredReason),
}

#[test]
fn issuing_with_a_broker_needs_the_connection_a_standing_and_a_registration_and_never_issues_local_only() {
    let mut w = W::new();
    // Not connected: refused, nothing issued.
    w.lab.rig.dialogs.push(yes());
    let args = Lab::start_args(&[], None, None, None);
    assert_eq!(crate::agents::start(&w.lab.rig.shared, args).err(), Some(Code::BrokerUnavailable));
    // Signed in but no standing on this connection yet: still not.
    w.sign_in();
    w.lab.rig.dialogs.push(yes());
    assert_eq!(
        crate::agents::start(&w.lab.rig.shared, Lab::start_args(&[], None, None, None)).err(),
        Some(Code::BrokerUnavailable)
    );
    // With a standing: issued, registered (the answer is `registered`), bundle handed over.
    let content = w.content();
    w.send_standing(&content);
    let started = {
        let shared = Arc::clone(&w.lab.rig.shared);
        w.lab.rig.dialogs.push(yes());
        thread::spawn(move || crate::agents::start(&shared, Lab::start_args(&["ops"], None, None, None)))
    };
    let line = wait_for_line(&w);
    let FromPledge::Delegation(sent) =
        FromPledge::parse(line.strip_suffix(b"\n").expect("line")).expect("a registration")
    else {
        panic!("delegation")
    };
    w.feed(&ToPledge::Registered(sent.agent.delegation.clone())).expect("registered");
    let (data, delegation) = started.join().expect("thread").expect("issued after the registration");
    assert!(data["bundle"].is_string());
    assert!(
        w.lab.rig.shared.approvals.delegations.get(&delegation.id).is_none(),
        "it exists only from agents.delivered"
    );
    // A refusal by the broker: nothing handed over.
    let shared = Arc::clone(&w.lab.rig.shared);
    w.lab.rig.dialogs.push(yes());
    let refused = thread::spawn(move || crate::agents::start(&shared, Lab::start_args(&[], None, None, None)));
    let line = wait_for_line(&w);
    let FromPledge::Delegation(sent) =
        FromPledge::parse(line.strip_suffix(b"\n").expect("line")).expect("a registration")
    else {
        panic!("delegation")
    };
    w.feed(&ToPledge::NotRegistered {
        delegation: sent.agent.delegation.clone(),
        reason: NotRegisteredReason::BadCertificate,
    })
    .expect("refused");
    assert_eq!(refused.join().expect("thread").err(), Some(Code::BrokerRefused));
}

/// The lab of a pledge whose broker's TLS root is `ca`'s: the revocation lists it signs are the site's.
fn lab_with_root(ca: &p_act::crl_testkit::SiteCa) -> Lab {
    let root = ca.root_pem().to_owned();
    Lab::build_with(
        move |m| {
            json!({"broker": {
                "address": "broker.test:8443", "server_name": "broker.test", "tls_root": root, "site_ca": m.ca_line(),
            }})
        },
        crate::holder::KeyType::Ed25519,
    )
}

/// The agent's bundle that pledge issues now (the broker registers what it is asked to), and what its configuration line says.
fn issued_bundle_line(w: &mut W, tls_root: &str) -> Value {
    let shared = Arc::clone(&w.lab.rig.shared);
    w.lab.rig.dialogs.push(yes());
    let mut args = Lab::start_args(&["ops"], None, None, None);
    args.tls_root = Some(tls_root.to_owned());
    let started = thread::spawn(move || crate::agents::start(&shared, args));
    let line = wait_for_line(w);
    let FromPledge::Delegation(sent) =
        FromPledge::parse(line.strip_suffix(b"\n").expect("line")).expect("a registration")
    else {
        panic!("delegation")
    };
    w.feed(&ToPledge::Registered(sent.agent.delegation.clone())).expect("registered");
    let (data, _) = started.join().expect("thread").expect("issued");
    let bundle = String::from_utf8(
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data["bundle"].as_str().expect("bundle"))
            .expect("base64"),
    )
    .expect("text");
    serde_json::from_str(bundle.split_once('\n').expect("a configuration line").0).expect("one JSON object")
}

#[test]
fn a_revocation_list_is_kept_only_if_the_root_signed_it_and_it_is_newer_and_every_bundle_carries_the_held_one() {
    use p_act::crl_testkit::{Life, SiteCa};
    let (ca, other) = (SiteCa::new(), SiteCa::new());
    let mut w = W::of(lab_with_root(&ca));
    w.ready();
    let held = |w: &W| crate::status::of(&w.lab.rig.shared)["tls_crl"].clone();
    let send = |w: &mut W, list: &str| {
        w.feed(&ToPledge::TlsCrl { crl: list.to_owned() }).expect("a list that is not kept is not an error");
    };
    assert_eq!(held(&w), Value::Null);
    send(&mut w, &ca.crl(5, Life::Past, &[3]));
    assert_eq!((held(&w)["number"].clone(), held(&w)["past"].clone()), (json!(5), json!(true)));
    // Not kept, the held list stays: a lower and an equal number, a list another key signed (also with a higher number), and
    // what is no list.
    for list in
        [ca.crl(4, Life::Current, &[]), ca.crl(5, Life::Current, &[]), other.crl(9, Life::Current, &[]), "nope".into()]
    {
        send(&mut w, &list);
        assert_eq!(held(&w)["number"], 5);
    }
    send(&mut w, &ca.crl(6, Life::Current, &[3, 4]));
    assert_eq!((held(&w)["number"].clone(), held(&w)["past"].clone()), (json!(6), json!(false)));
    assert!(crate::status::text(&crate::status::of(&w.lab.rig.shared)).contains("tls revocation list: number 6"));
    // A restart reads it again from the state file; the broker says nothing of it at this sign-in, and the bundle has it.
    let mut w = w.restart();
    w.sign_in();
    let content = w.content();
    w.send_standing(&content);
    let line = issued_bundle_line(&mut w, ca.root_pem());
    let list = p_act::tls_crl::TlsCrl::parse(line["tls_crl"].as_str().expect("the member tls_crl")).expect("a list");
    assert_eq!(list.number(), 6);
    list.verify_under(ca.root_pem()).expect("signed by the root of the bundle");
    assert_eq!(line["tls_root"], ca.root_pem());
}

#[test]
fn a_registration_for_a_bundle_never_delivered_is_withdrawn_at_the_broker_until_stored() {
    let mut w = W::new();
    w.ready();
    let id = w.agent().id;
    let _ = w.written();
    crate::agents::abandoned(&w.lab.rig.shared, &id);
    let line = wait_for_line(&w);
    assert!(
        matches!(FromPledge::parse(line.strip_suffix(b"\n").expect("line")), Ok(FromPledge::Withdraw(f)) if f.as_str() == id)
    );
    let shared = Arc::clone(&w.lab.rig.shared);
    let state = &shared.broker_state;
    assert_eq!(state.withdrawal(&id), Some(Withdrawal::InForce));
    assert!(w.events("delegation-not-delivered").len() == 1);
    // `stored: false`: in force at the broker, not stored: noted, and sent again at the next sign-in.
    w.feed(&ToPledge::Withdrawn { delegation: id.parse().expect("fp"), stored: false }).expect("withdrawn");
    assert_eq!(state.withdrawal(&id), Some(Withdrawal::InForce));
    assert!(w.events("withdrawal-not-stored").is_empty(), "nothing changed, nothing recorded");
    let again = W::new_session_on(&w);
    let resent = again;
    assert!(resent.iter().any(|l| matches!(FromPledge::parse(l.strip_suffix(b"\n").expect("line")), Ok(FromPledge::Withdraw(f)) if f.as_str() == id)), "re-sent at the sign-in");
    w.feed(&ToPledge::Withdrawn { delegation: id.parse().expect("fp"), stored: true }).expect("stored");
    assert_eq!(state.withdrawal(&id), Some(Withdrawal::Stored));
    assert_eq!(w.events("withdrawal-stored").len(), 1);
    assert!(state.unstored_withdrawals().is_empty(), "no more re-sending");
}

impl W {
    /// A new connection's session: sign in again; the lines sent at `ready`.
    fn new_session_on(w: &W) -> Vec<Vec<u8>> {
        let cfg = Arc::new(SessionConfig {
            person: "jan".into(),
            site_ca: PublicKey::parse(&w.lab.material.ca_line()).expect("ca"),
        });
        let mut session = Session::new(Arc::clone(&w.lab.rig.shared), Arc::clone(&w.link), cfg, BINDING);
        let encode = |m: &ToPledge| m.encode().expect("encodes");
        let strip = |l: Vec<u8>| l.strip_suffix(b"\n").map(<[u8]>::to_vec).unwrap_or(l);
        session.handle(&strip(encode(&ToPledge::Challenge(NONCE)))).expect("challenge");
        session.handle(&strip(encode(&ToPledge::Ready))).expect("ready")
    }
}

#[test]
fn a_person_withdrawing_while_disconnected_is_told_to_the_broker_at_the_next_sign_in_and_shown() {
    let mut w = W::new();
    let agent = w.agent();
    let delegation = agent.id.clone();
    // Not connected (the session of the connection that ended is dropped): withdrawn here at once; the broker has not been told.
    w.disconnect();
    crate::agents::withdraw(&w.lab.rig.shared, &delegation).expect("withdrawn");
    assert_eq!(w.lab.rig.shared.broker_state.withdrawal(&delegation), Some(Withdrawal::NotTold));
    let listed = crate::agents::page(&w.lab.rig.shared, None);
    assert_eq!(listed["delegations"][0]["state"], "withdrawn");
    assert_eq!(listed["delegations"][0]["broker"], "not told");
    // The next sign-in: told.
    let lines = W::new_session_on(&w);
    assert!(lines.iter().any(|l| matches!(FromPledge::parse(l.strip_suffix(b"\n").expect("line")), Ok(FromPledge::Withdraw(f)) if f.as_str() == delegation)));
    assert_eq!(crate::agents::page(&w.lab.rig.shared, None)["delegations"][0]["broker"], "not stored yet");
}

#[test]
fn reconnecting_waits_longer_and_longer_up_to_a_minute_and_a_good_connection_starts_over() {
    let d = |s: f64| Duration::from_secs_f64(s);
    assert_eq!(backoff(d(1.0), false, 0.0), d(2.0));
    assert_eq!(backoff(d(2.0), false, 0.0), d(4.0));
    assert_eq!(backoff(d(40.0), false, 0.0), d(60.0));
    assert_eq!(backoff(d(60.0), false, 0.0), d(60.0));
    assert_eq!(backoff(d(60.0), true, 0.0), d(1.0));
    assert_eq!(backoff(d(2.0), false, 1.0), d(5.0), "jitter adds up to a quarter");
    assert_eq!(json!(backoff(d(1.0), false, 5.0).as_millis() <= 2500), json!(true), "and no more");
}

#[test]
fn a_blocked_approval_key_is_not_signed_with_and_the_record_says_which_and_why() {
    let mut w = W::new();
    let agent = w.agent();
    w.ready();
    for (role, mode_rating) in [("automatic", Rating::HARMLESS), ("confirmed", crate::approvals_tests::INTERNAL)] {
        let key = w.lab.rig.shared.key_with_purpose(role).expect("key");
        let mut content = w.content();
        content.certificates = vec![w.certificate("confirmed"), w.certificate("automatic")];
        content.blocked_keys = vec![key.fingerprint.parse().expect("fingerprint")];
        w.send_standing(&content);
        let (request, sig) = w.lab.make(&agent, &[role], mode_rating);
        assert_eq!(
            refusal(&w.lab.connect().ask(&request, &sig)),
            PledgeReason::Blocked,
            "{role}: the agent hears the coarse class"
        );
        let entry = w.lab.entries().into_iter().rev().find(|e| e["type"] == "request").expect("entry");
        assert_eq!(entry["reason"], "blocked");
        assert!(
            entry["why"].as_str().is_some_and(|why| why.contains(role) && why.contains("blocked by the broker")),
            "{entry}"
        );
        // Lifted by a newer standing that no longer lists it.
        let mut lifted = w.content();
        lifted.certificates = content.certificates.clone();
        w.send_standing(&lifted);
    }
}

#[test]
fn a_blocked_delegation_key_issues_nothing_and_signs_nothing_under_what_it_issued() {
    let mut w = W::new();
    let agent = w.agent();
    let key = w.lab.rig.shared.key_with_purpose("delegation").expect("key");
    let mut content = w.content();
    content.certificates = vec![w.certificate("confirmed"), w.certificate("automatic")];
    content.blocked_keys = vec![key.fingerprint.parse().expect("fingerprint")];
    w.send_standing(&content);
    w.lab.rig.dialogs.push(yes());
    assert_eq!(
        crate::agents::start(&w.lab.rig.shared, Lab::start_args(&[], None, None, None)).err(),
        Some(Code::Refused)
    );
    assert_eq!(w.events("issuing-refused").len(), 1);
    let (request, sig) = w.lab.make(&agent, &["d"], Rating::HARMLESS);
    assert_eq!(refusal(&w.lab.connect().ask(&request, &sig)), PledgeReason::Blocked);
}

#[test]
fn a_delegation_key_blocked_while_the_question_is_up_issues_nothing() {
    let lab = Lab::new();
    let shared = Arc::clone(&lab.rig.shared);
    let blocked = [shared.key_with_purpose("delegation").expect("key").fingerprint];
    let signatures = crate::testing::count_signatures(&shared);
    lab.rig.dialogs.push(yes());
    lab.rig.dialogs.meanwhile(move || {
        let standing = crate::broker_state::Applied {
            blocked: false,
            blocked_keys: &blocked,
            withdrawn: &[],
            certificates: &[],
            groups: &[],
            now: crate::approvals_tests::now(),
            at: None,
        };
        shared.broker_state.apply(&standing, &|_| None).expect("block");
    });
    let started = crate::agents::start(&lab.rig.shared, Lab::start_args(&[], None, None, None));
    assert_eq!(started.err(), Some(Code::Refused));
    assert_eq!(signatures.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn a_refused_sign_in_for_a_blocked_connection_key_is_its_own_ending_and_not_one_to_retry_in_a_loop() {
    let mut w = W::new();
    w.challenge();
    let blocked = ToPledge::Exchange(Box::new(Message::Error(p_act::exchange::ErrorMessage {
        error: p_act::exchange::ErrorCode::Blocked,
    })));
    assert!(matches!(w.feed(&blocked), Err(End::Blocked)));
}

#[test]
fn the_tls_client_is_what_the_contract_names() {
    // The version and provider the code builds are the words of p-act's constants.
    assert_eq!(p_act::broker::TLS_PROTOCOL_VERSION, "TLSv1.3");
    assert_eq!(p_act::broker::TLS_CRYPTO_PROVIDER, "ring");
    crate::broker_link::client_config(include_str!("../testdata/tls_root.pem")).expect("config");
}

#[test]
fn not_ready_ends_the_right_to_issue_not_the_restrictions_and_is_told_once() {
    let mut w = W::new();
    w.sign_in();
    let mut content = w.content();
    content.blocked = true;
    w.send_standing(&content);
    assert!(w.link.can_issue());
    w.feed(&ToPledge::NotReady { reason: NotReadyReason::Certificate }).expect("not ready");
    w.feed(&ToPledge::NotReady { reason: NotReadyReason::Certificate }).expect("again");
    assert!(!w.link.can_issue(), "no standing: nothing is issued");
    assert!(w.link.is_ready(), "the connection stays");
    assert!(w.lab.rig.shared.broker_state.is_blocked(), "the restrictions stay");
    assert_eq!(w.events("broker-not-ready").len(), 1, "told once");
    // The standing arrives later, without a new sign-in.
    let mut again = w.content();
    again.blocked = true;
    w.send_standing(&again);
    assert!(w.link.can_issue());
    // And a broker that is not ready from the start: connected, no standing, no issuing.
    let mut fresh = W::new();
    fresh.sign_in();
    fresh.feed(&ToPledge::NotReady { reason: NotReadyReason::Certificate }).expect("not ready");
    assert!(fresh.link.is_ready() && !fresh.link.can_issue());
}

#[test]
fn the_standings_at_is_shown_as_of_and_never_decides_anything() {
    let mut w = W::new();
    w.sign_in();
    // An old, a future and an ordinary `at`: each standing is accepted exactly as before.
    for (n, at) in [1_i64, 4_000_000_000, p_act::Timestamp::now().expect("clock").unix()].into_iter().enumerate() {
        let mut content = w.content();
        content.at = p_act::Timestamp::from_unix(at).expect("time");
        content.blocked = n % 2 == 0;
        w.send_standing(&content);
        assert!(w.link.can_issue());
        assert_eq!(
            w.lab.rig.shared.broker_state.is_blocked(),
            n % 2 == 0,
            "the restrictions are the standing's, not its age's"
        );
        assert_eq!(w.lab.rig.shared.broker_state.as_of(), Some(content.at.to_string()));
    }
    assert!(w.events("standing-ignored").is_empty());
    // Shown: `pledge agents list` and `status` carry it; it survives a restart with the restrictions.
    let listed = crate::agents::page(&w.lab.rig.shared, None);
    assert!(listed["broker_as_of"].is_string());
    w.lab.rig.restart();
    assert!(w.lab.rig.shared.broker_state.as_of().is_some());
}

#[test]
fn a_request_whose_result_may_carry_text_of_others_shows_one_fixed_line_and_the_record_keeps_the_member() {
    let mut w = W::new();
    let agent = w.agent();
    w.ready();
    for host_text in [false, true] {
        let (call, call_sig) = w.lab.call(&agent, &["h"], 120);
        let (request, sig) =
            w.lab.request_with_host_text(&call, &call_sig, crate::approvals_tests::INTERNAL, "svc", host_text);
        w.lab.rig.dialogs.push(yes());
        w.lab.rig.dialogs.push(yes());
        let answer = w.lab.connect().ask(&request, &sig);
        approval(&answer);
        let shown = w.lab.rig.shown().join("\n");
        assert_eq!(shown.contains(crate::approvals::HOST_TEXT_LINE), host_text, "{shown}");
        let entry = w.lab.entries().into_iter().rev().find(|e| e["type"] == "request").expect("entry");
        assert_eq!(entry["host_text"], host_text);
        assert_eq!(entry["result"], "approved", "it decides nothing: approved either way");
    }
}

/// `not-ready` as the broker sends it: a reason this pledge does not know exists only on the wire.
fn say_not_ready(w: &mut W, reason: NotReadyReason) {
    let line: &[u8] = match reason {
        NotReadyReason::Certificate => br#"{"schema_version":1,"type":"not-ready","reason":"certificate"}"#,
        NotReadyReason::Directory => br#"{"schema_version":1,"type":"not-ready","reason":"directory"}"#,
        NotReadyReason::Unknown => br#"{"schema_version":1,"type":"not-ready","reason":"a-reason-from-later"}"#,
    };
    w.session.handle(line).expect("not ready is no protocol error");
}

#[test]
fn not_ready_is_one_state_with_a_reason_at_sign_in_and_on_a_live_connection() {
    for (reason, event) in [
        (NotReadyReason::Certificate, "broker-not-ready"),
        (NotReadyReason::Directory, "broker-directory-stale"),
        (NotReadyReason::Unknown, "broker-not-ready-unknown"),
    ] {
        // At sign-in: let in (`ready`), no standing, the broker says it cannot clear.
        let mut w = W::new();
        let agent = w.agent();
        w.sign_in();
        let mut content = w.content();
        content.blocked = true;
        w.send_standing(&content);
        w.disconnect();
        w.sign_in();
        say_not_ready(&mut w, reason);
        say_not_ready(&mut w, reason);
        assert!(w.link.is_ready() && !w.link.can_issue(), "{reason:?}: connected, no standing");
        assert_eq!(w.events(event).len(), 1, "{reason:?}: recorded once per entering");
        assert!(
            w.lab.rig.shown().iter().filter(|s| s.contains("cannot")).count() == 1,
            "{reason:?}: told once: {:?}",
            w.lab.rig.shown()
        );
        // Nothing is issued meanwhile, the restrictions on disk stay.
        w.lab.rig.dialogs.push(yes());
        assert_eq!(
            crate::agents::start(&w.lab.rig.shared, Lab::start_args(&[], None, None, None)).err(),
            Some(Code::BrokerUnavailable)
        );
        assert!(w.lab.rig.shared.broker_state.is_blocked(), "{reason:?}: restrictions kept");
        // A withdrawal made in the state reaches the broker.
        let _ = w.written();
        crate::agents::withdraw(&w.lab.rig.shared, &agent.id).expect("withdrawn");
        let line = wait_for_line(&w);
        assert!(
            matches!(FromPledge::parse(line.strip_suffix(b"\n").expect("line")), Ok(FromPledge::Withdraw(f)) if f.as_str() == agent.id)
        );
        // A standing the broker sends by itself ends the state; entering it again is recorded again.
        let mut next = w.content();
        next.blocked = true;
        w.send_standing(&next);
        assert!(w.link.can_issue(), "{reason:?}: the standing ends it, with no new sign-in");
        say_not_ready(&mut w, reason);
        assert_eq!(w.events(event).len(), 2, "{reason:?}: a new entering");
    }
}

#[test]
fn a_not_ready_on_a_live_connection_ends_the_right_to_issue_and_a_changed_reason_is_a_new_word() {
    let mut w = W::new();
    w.ready();
    assert!(w.link.can_issue());
    say_not_ready(&mut w, NotReadyReason::Directory);
    assert!(!w.link.can_issue() && w.link.is_ready());
    say_not_ready(&mut w, NotReadyReason::Certificate);
    assert_eq!(w.events("broker-directory-stale").len(), 1);
    assert_eq!(w.events("broker-not-ready").len(), 1, "the reason changed: said again, in the right words");
    // A word this pledge does not know on the wire reads as `unknown`: not an error.
    let line = br#"{"schema_version":1,"type":"not-ready","reason":"some-new-reason"}"#;
    w.session.handle(line).expect("not a protocol error");
    assert_eq!(w.events("broker-not-ready-unknown").len(), 1);
    // An unknown `error` code stays a protocol error, and `directory-stale` is no code any more.
    assert!(matches!(w.feed(&error_line(p_act::exchange::ErrorCode::Unknown)), Err(End::Protocol(_))));
}

fn error_line(code: p_act::exchange::ErrorCode) -> ToPledge {
    ToPledge::Exchange(Box::new(Message::Error(p_act::exchange::ErrorMessage { error: code })))
}

// ---------------------------------------------------------------------------
// The package: silence, dialogs closed on not-ready, the standing's `n`, superseded, sign-in refusals.

/// A broker the test speaks for: pledge reads the lines the test says, and what pledge writes is kept.
pub(crate) struct Played {
    lines: mpsc::Receiver<Vec<u8>>,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
    handled: Arc<AtomicUsize>,
    took_one: bool,
}

/// The test's end of a [`Played`] broker.
pub(crate) struct Speaker {
    lines: mpsc::Sender<Vec<u8>>,
    pub(crate) written: Arc<Mutex<Vec<Vec<u8>>>>,
    handled: Arc<AtomicUsize>,
    said: usize,
}

pub(crate) fn played() -> (Played, Speaker) {
    let (said, lines) = mpsc::channel();
    let written: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let handled: Arc<AtomicUsize> = Arc::default();
    let broker = Played { lines, written: Arc::clone(&written), handled: Arc::clone(&handled), took_one: false };
    (broker, Speaker { lines: said, written, handled, said: 0 })
}

impl Speaker {
    pub(crate) fn say(&mut self, message: &ToPledge) {
        self.lines.send(message.encode().expect("encodes").trim_ascii_end().to_vec()).expect("pledge reads");
        self.said += 1;
    }

    /// Waits until pledge has dealt with all that was said and reads again.
    #[track_caller]
    pub(crate) fn heard(&self) {
        holds("pledge reads on", || self.handled.load(Ordering::SeqCst) >= self.said);
    }
}

impl crate::broker_link::Transport for Played {
    fn binding(&mut self) -> std::io::Result<Secret32> {
        Ok(BINDING)
    }
    fn write_line(&mut self, line: &[u8]) -> std::io::Result<()> {
        self.written.lock().expect("written").push(line.to_vec());
        Ok(())
    }
    fn read_line(&mut self, wait: Duration) -> std::io::Result<Option<Vec<u8>>> {
        if std::mem::take(&mut self.took_one) {
            self.handled.fetch_add(1, Ordering::SeqCst);
        }
        // As a socket's: at most as long as pledge asks.
        let line = self.lines.recv_timeout(wait).ok();
        self.took_one = line.is_some();
        Ok(line)
    }
}

/// A connection the broker closes as pledge writes the line `closes_at` picks: that write and every later one fail, what
/// the broker sent before it closed (`last`) is still read, and then comes the end. Until then pledge reads `before`, and
/// `then` is done once, when it has: what makes pledge write.
struct Closing<'a> {
    before: VecDeque<ToPledge>,
    then: Option<Box<dyn FnOnce() + 'a>>,
    closes_at: Box<dyn FnMut(&FromPledge) -> bool + 'a>,
    last: VecDeque<ToPledge>,
    closed: bool,
    idle: usize,
}

impl crate::broker_link::Transport for Closing<'_> {
    fn binding(&mut self) -> std::io::Result<Secret32> {
        Ok(BINDING)
    }
    fn write_line(&mut self, line: &[u8]) -> std::io::Result<()> {
        self.closed |= FromPledge::parse(line.trim_ascii_end()).is_ok_and(|said| (self.closes_at)(&said));
        if self.closed { Err(std::io::ErrorKind::BrokenPipe.into()) } else { Ok(()) }
    }
    fn read_line(&mut self, _: Duration) -> std::io::Result<Option<Vec<u8>>> {
        let next = if self.closed {
            Some(self.last.pop_front().ok_or(std::io::ErrorKind::UnexpectedEof)?)
        } else {
            let next = self.before.pop_front();
            if next.is_none() {
                if let Some(then) = self.then.take() {
                    then();
                }
                self.idle += 1;
                assert!(self.idle < 10, "pledge did not write the line the case closes at");
            }
            next
        };
        Ok(next.map(|message| message.encode().expect("encodes").trim_ascii_end().to_vec()))
    }
}

/// A session of its own run on a [`Closing`] connection, signed in first: how it ended.
fn run_closing<'a>(
    w: &W,
    before: Vec<ToPledge>,
    closes_at: impl FnMut(&FromPledge) -> bool + 'a,
    then: impl FnOnce(mpsc::Sender<Vec<u8>>) + 'a,
    last: Vec<ToPledge>,
) -> End {
    let cfg = Arc::new(SessionConfig {
        person: "jan".into(),
        site_ca: PublicKey::parse(&w.lab.material.ca_line()).expect("ca"),
    });
    let (out, outgoing) = mpsc::channel();
    let mut transport = Closing {
        before: [ToPledge::Challenge(NONCE), ToPledge::Ready].into_iter().chain(before).collect(),
        then: Some(Box::new(move || then(out))),
        closes_at: Box::new(closes_at),
        last: last.into(),
        closed: false,
        idle: 0,
    };
    let mut session = Session::new(Arc::clone(&w.lab.rig.shared), Arc::clone(&w.link), cfg, BINDING);
    let end = session.run(&mut transport, &outgoing).expect_err("a connection ends");
    assert!(transport.closed && transport.last.is_empty(), "closed at the write, and read to the end: {end:?}");
    end
}

#[test]
fn pledge_acts_on_what_the_broker_sent_before_it_closed_whatever_it_was_about_to_write() {
    let exchange = |message| ToPledge::Exchange(Box::new(message));
    // A ping: the person was blocked, so the broker took back what waited and sent the standing that says so.
    let mut w = W::new();
    let agent = w.agent();
    w.ready();
    w.lab.rig.dialogs.push(hold());
    let (waiting, _) = w.lab.make(&agent, &["x"], crate::approvals_tests::INTERNAL);
    let submit = p_act::exchange::Submit::new(waiting.clone(), &sig_for(&w, &waiting)).expect("submit");
    let mut content = w.content();
    content.blocked = true;
    let cancel = exchange(Message::Cancel(p_act::exchange::Cancel { request: waiting.hash() }));
    let end = run_closing(
        &w,
        vec![exchange(Message::Submit(submit))],
        |said| matches!(said, FromPledge::Ping),
        |_| {
            settle(|| dialogs(&w.lab) == 1);
            w.lab.rig.dialogs.hand.advance(Duration::from_secs(PING_INTERVAL_SECONDS));
        },
        vec![cancel, w.notice(&content)],
    );
    assert!(matches!(end, End::Io(_)), "{end:?}");
    assert!(w.lab.rig.shared.broker_state.is_blocked(), "the block in the standing is kept");
    settle(|| w.lab.results().iter().any(|(result, _)| result == "cancelled"));

    // A line another thread wants written (an answer, a registration, a withdrawal): the connection key is blocked.
    let w = W::new();
    let id: p_act::sign::Fingerprint = format!("SHA256:{}", "A".repeat(43)).parse().expect("fingerprint");
    let line = FromPledge::Withdraw(id.clone()).encode().expect("encodes");
    let end = run_closing(
        &w,
        vec![],
        |said| matches!(said, FromPledge::Withdraw(_)),
        |out| out.send(line).expect("queued"),
        vec![error_line(p_act::exchange::ErrorCode::Blocked)],
    );
    assert!(matches!(end, End::Blocked), "{end:?}");

    // The withdrawals told at `ready`: the standing behind it names a delegation an administrator withdrew.
    let mut w = W::new();
    w.lab.rig.shared.broker_state.note_withdrawal(id.as_str()).expect("noted");
    let mut content = w.content();
    content.withdrawn = vec![id.clone()];
    let end = run_closing(&w, vec![], |said| matches!(said, FromPledge::Withdraw(_)), |_| {}, vec![w.notice(&content)]);
    assert!(matches!(end, End::Io(_)), "{end:?}");
    assert!(w.lab.rig.shared.broker_state.is_withdrawn(id.as_str()), "the administrator's withdrawal is kept");

    // The withdrawal sent again a minute later: the broker cannot clear any more.
    let w = W::new();
    w.lab.rig.shared.broker_state.note_withdrawal(id.as_str()).expect("noted");
    let mut told = 0;
    let end = run_closing(
        &w,
        vec![],
        move |said| {
            told += usize::from(matches!(said, FromPledge::Withdraw(_)));
            told == 2
        },
        |_| w.lab.rig.dialogs.hand.advance(RESEND_WITHDRAWALS),
        vec![ToPledge::NotReady { reason: NotReadyReason::Directory }],
    );
    assert!(matches!(end, End::Io(_)), "{end:?}");
    assert_eq!(w.events("broker-directory-stale").len(), 1, "`not-ready` is acted on");
}

#[test]
fn a_connection_that_receives_nothing_for_the_silence_limit_is_closed_and_anything_received_counts() {
    let w = W::new();
    let cfg = Arc::new(SessionConfig {
        person: "jan".into(),
        site_ca: PublicKey::parse(&w.lab.material.ca_line()).expect("ca"),
    });
    let (_tx, rx) = mpsc::channel();
    let (mut transport, mut broker) = played();
    let mut session = Session::new(Arc::clone(&w.lab.rig.shared), Arc::clone(&w.link), cfg, BINDING);
    let running = thread::spawn(move || session.run(&mut transport, &rx));
    broker.say(&ToPledge::Challenge(NONCE));
    broker.say(&ToPledge::Ready);
    broker.heard();
    // Five times two thirds of the limit, each time with something received (not `pong`: anything counts).
    for n in 0..5 {
        let content = StandingContent {
            at: p_act::Timestamp::now().expect("clock"),
            to: "jan".into(),
            nonce: NONCE,
            n,
            blocked: false,
            blocked_keys: vec![],
            withdrawn: vec![],
            certificates: vec![],
            groups: vec![],
            client_release: None,
        };
        let standing = Standing::compose(&content).expect("standing");
        let sig = standing.sign(&w.lab.material.signer("broker")).expect("signed");
        w.lab.rig.dialogs.hand.advance(SILENCE * 2 / 3);
        broker.say(&ToPledge::Notice(Signed { doc: standing.as_bytes().to_vec(), sig }));
        broker.heard();
    }
    assert!(!running.is_finished(), "what was received kept the connection for over three times the limit");
    // Then nothing, for the limit.
    w.lab.rig.dialogs.hand.advance(SILENCE);
    holds("the silent connection is closed", || running.is_finished());
    let result = running.join().expect("thread");
    assert!(matches!(result, Err(End::Silent)), "{result:?}");
    assert!(!w.link.is_ready(), "the connection is gone");
}

#[test]
fn entering_not_ready_closes_what_came_through_the_broker_without_answer_or_store_and_it_comes_again() {
    let mut w = W::new();
    let agent = w.agent();
    w.ready();
    // A request through the broker waits for the person; another came over service.sock and waits too.
    w.lab.rig.dialogs.push(hold());
    let (waiting, _) = w.lab.make(&agent, &["b"], crate::approvals_tests::INTERNAL);
    let submit = p_act::exchange::Submit::new(waiting.clone(), &sig_for(&w, &waiting)).expect("submit");
    w.feed(&ToPledge::Exchange(Box::new(Message::Submit(submit.clone())))).expect("submit");
    w.lab.rig.dialogs.push(hold());
    let (local, local_sig) = w.lab.make(&agent, &["s"], crate::approvals_tests::INTERNAL);
    let mut svc = w.lab.connect();
    svc.submit(&local, &local_sig);
    settle(|| dialogs(&w.lab) == 2);
    let _ = w.written();
    say_not_ready(&mut w, NotReadyReason::Directory);
    settle(|| ended(&w) == 1);
    assert!(w.written().is_empty(), "no answer for what was closed");
    let closed: Vec<Value> = w.lab.entries().into_iter().filter(|e| e["result"] == "closed").collect();
    assert_eq!(closed.len(), 1, "one entry per closed request: {closed:?}");
    assert_eq!(closed[0]["request_hash"], waiting.hash().to_string());
    assert!(closed[0]["why"].as_str().is_some_and(|why| why.contains("broker")));
    assert!(
        w.lab
            .rig
            .shared
            .approvals
            .answers
            .answer(&waiting.hash().to_string(), p_act::Timestamp::now().expect("clock").unix())
            .is_none(),
        "nothing stored"
    );
    assert!(w.lab.results().iter().all(|(r, _)| r != "cancelled"), "the service.sock request is untouched");
    // The standing comes: the broker sends the request again, and now it is answered (approved at once, automatic).
    let mut next = w.content();
    next.certificates = vec![w.certificate("confirmed"), w.certificate("automatic")];
    w.send_standing(&next);
    w.lab.rig.dialogs.push(yes());
    w.lab.rig.dialogs.push(yes());
    w.feed(&ToPledge::Exchange(Box::new(Message::Submit(submit)))).expect("again");
    let line = wait_for_line(&w);
    assert!(matches!(
        Message::parse(line.strip_suffix(b"\n").expect("line"), ClearancePolicy::Refused),
        Ok(Message::Answer(_))
    ));
}

#[test]
fn the_standings_n_is_kept_while_there_is_no_standing_and_continues_after_not_ready() {
    let mut w = W::new();
    w.ready();
    let mut second = w.content();
    second.blocked = false;
    w.send_standing(&second);
    say_not_ready(&mut w, NotReadyReason::Certificate);
    // The broker continues counting: the first standing after not-ready has the next n and is accepted...
    let next = w.content();
    w.send_standing(&next);
    assert!(w.link.can_issue());
    // ...and an `n` that goes back (as it would if the count started again) is ignored.
    say_not_ready(&mut w, NotReadyReason::Directory);
    let mut again = w.content();
    again.n = 0;
    let notice = w.notice(&again);
    w.feed(&notice).expect("ignored");
    assert!(!w.link.can_issue(), "n = 0 after n = 2 does not end the state");
    assert!(!w.events("standing-ignored").is_empty());
}

#[test]
fn superseded_is_its_own_ending_on_any_phase_and_signin_and_blocked_are_sign_in_refusals() {
    let mut w = W::new();
    w.challenge();
    assert!(matches!(w.feed(&error_line(p_act::exchange::ErrorCode::Superseded)), Err(End::Superseded)));
    let mut up = W::new();
    up.sign_in();
    assert!(matches!(up.feed(&error_line(p_act::exchange::ErrorCode::Superseded)), Err(End::Superseded)));
    let mut w = W::new();
    w.challenge();
    assert!(matches!(w.feed(&error_line(p_act::exchange::ErrorCode::Signin)), Err(End::SignIn)));
    let mut w = W::new();
    w.challenge();
    assert!(matches!(w.feed(&error_line(p_act::exchange::ErrorCode::Blocked)), Err(End::Blocked)));
}

/// The supervisor with a broker that ends each connection with `error` `code`, after `ready` if `in_ready`: what was
/// recorded, the attempts, and the link.
fn refused_sign_ins(code: p_act::exchange::ErrorCode, in_ready: bool) -> (Lab, usize, Arc<BrokerLink>) {
    let lab = Lab::stage2();
    let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&attempts);
    let connect = Box::new(move || -> std::io::Result<Box<dyn crate::broker_link::DynTransport>> {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (transport, mut broker) = played();
        broker.say(&ToPledge::Challenge(NONCE));
        if in_ready {
            broker.say(&ToPledge::Ready);
        }
        broker.say(&error_line(code));
        Ok(Box::new(transport))
    });
    let cfg = SessionConfig { person: "jan".into(), site_ca: PublicKey::parse(&lab.material.ca_line()).expect("ca") };
    let link = crate::broker_link::start(&lab.rig.shared, cfg, connect);
    // The refusal is recorded and told; then, just short of the ceiling, pledge has its chance to ask again.
    let names = ["broker-signin-refused", "broker-signin-blocked", "broker-superseded"];
    settle(|| {
        lab.rig.record().iter().any(|e| names.iter().any(|name| e["event"] == *name))
            && lab.rig.shown().iter().any(|s| s.starts_with("tell "))
            && link.status().last_failure.is_some()
    });
    let hand = &lab.rig.dialogs.hand;
    hand.looked_again();
    hand.advance(PAUSE_RETRY - Duration::from_secs(1));
    hand.looked_again();
    link.stop();
    (lab, attempts.load(std::sync::atomic::Ordering::SeqCst), link)
}

#[test]
fn a_refused_sign_in_is_recorded_once_told_once_and_asked_again_at_the_ceiling_not_from_one_second() {
    for (code, event, in_ready) in [
        (p_act::exchange::ErrorCode::Signin, "broker-signin-refused", false),
        (p_act::exchange::ErrorCode::Blocked, "broker-signin-blocked", false),
        (p_act::exchange::ErrorCode::Superseded, "broker-superseded", true),
    ] {
        let (lab, attempts, _) = refused_sign_ins(code, in_ready);
        assert_eq!(attempts, 1, "{event}: one attempt, then the ceiling (a minute), not 1 s");
        let events = lab.rig.record().iter().filter(|e| e["event"] == event).count();
        assert_eq!(events, 1, "{event}: recorded once");
        assert_eq!(
            lab.rig.shown().iter().filter(|s| s.starts_with("tell ")).count(),
            1,
            "{event}: told once: {:?}",
            lab.rig.shown()
        );
        // `blocked` heard at the sign-in is kept like a block in a standing; the others change nothing kept.
        assert_eq!(lab.rig.shared.broker_state.is_blocked(), event == "broker-signin-blocked", "{event}");
    }
}

#[test]
fn a_live_link_the_broker_closes_with_signin_records_the_refusal_and_no_protocol_fault() {
    let (lab, attempts, link) = refused_sign_ins(p_act::exchange::ErrorCode::Signin, true);
    assert_eq!(attempts, 1, "asked again at the ceiling (a minute), not after 1 s");
    let record = lab.rig.record();
    let events = |name: &str| record.iter().filter(|e| e["event"] == name).count();
    assert_eq!(events("broker-signed-in"), 1, "the link was up");
    assert_eq!(events("broker-signin-refused"), 1);
    assert_eq!(events("broker-connection-ended"), 0, "no fault");
    assert_eq!(link.status().last_failure.map(|(f, _)| f.as_str()), Some("signin-refused"));
}

#[test]
fn a_live_link_the_broker_closes_with_blocked_keeps_the_block_and_records_no_protocol_fault() {
    let (lab, attempts, link) = refused_sign_ins(p_act::exchange::ErrorCode::Blocked, true);
    assert_eq!(attempts, 1, "asked again at the ceiling (a minute), not after 1 s");
    assert!(lab.rig.shared.broker_state.is_blocked(), "the block is kept");
    let record = lab.rig.record();
    let events = |name: &str| record.iter().filter(|e| e["event"] == name).count();
    assert_eq!(events("broker-signed-in"), 1, "the link was up");
    assert_eq!(events("broker-signin-blocked"), 1);
    assert_eq!(events("broker-connection-ended"), 0, "no fault");
    assert_eq!(link.status().last_failure.map(|(f, _)| f.as_str()), Some("signin-blocked"));
}

#[test]
fn a_pong_is_the_keep_alive_and_nothing_else() {
    let mut w = W::new();
    w.sign_in();
    assert!(w.feed(&ToPledge::Pong).expect("pong").is_empty(), "nothing is answered");
    assert!(w.link.is_ready());
    // Before the sign-in it is not allowed.
    let mut early = W::new();
    early.challenge();
    assert!(matches!(early.feed(&ToPledge::Pong), Err(End::Protocol(_))));
}

#[test]
fn the_release_the_site_pins_is_told_and_recorded_once_for_each_tag_and_stays_in_the_status() {
    let mut w = W::new();
    w.sign_in();
    let sha = format!("sha256:{}", "ab".repeat(32));
    let pin = |w: &mut W, tag: Option<&str>| {
        let mut content = w.content();
        content.client_release = tag.map(|tag| p_act::broker::ClientRelease::new(tag, &sha).expect("release"));
        w.send_standing(&content);
    };
    let told = |w: &W| w.lab.rig.shown().into_iter().filter(|s| s.contains("The site has pinned")).collect::<Vec<_>>();
    let status = |w: &W| crate::status::of(&w.lab.rig.shared);
    pin(&mut w, None);
    assert!(told(&w).is_empty() && status(&w)["pinned_release"].is_null() && status(&w)["pin_notice"].is_null());
    pin(&mut w, Some("release-1"));
    pin(&mut w, Some("release-1"));
    let words = crate::setup_client::pin_notice("release-1", crate::version::release()).expect("another release");
    assert_eq!(told(&w), [format!("tell {words}")], "the words of the setup, once");
    assert!(words.contains("no release") && !words.contains("http"), "{words}");
    let mut w = w.restart();
    assert_eq!(status(&w)["pinned_release"], "release-1", "also before a sign-in");
    assert!(crate::status::text(&status(&w)).contains(&format!("{words}\n")));
    w.sign_in();
    pin(&mut w, Some("release-1"));
    assert_eq!(told(&w).len(), 1, "nor again after a restart");
    for (tag, times) in [("release-2", 2), ("release-1", 2)] {
        pin(&mut w, Some(tag));
        assert_eq!((told(&w).len(), w.events("release-pinned").len()), (times, times), "{tag}");
        assert_eq!(status(&w)["pinned_release"], tag);
    }
    let event = &w.events("release-pinned")[0];
    assert_eq!((&event["tag"], &event["release"]), (&json!("release-1"), &Value::Null));
    pin(&mut w, None);
    assert!(status(&w)["pin_notice"].is_null());
    // The pin decides nothing, and this pledge's own release is no news.
    assert!(w.link.can_issue());
    assert_eq!(crate::setup_client::pin_notice("release-1", Some("release-1")), None);
    let state = &w.lab.rig.shared.broker_state;
    assert!(!state.note_release(Some("release-3"), Some("release-3")) && state.note_release(Some("release-3"), None));
}
