//! probe's real verbs through the **broker form**: the service of `probe serve` set up as a file with a `broker` block says, over
//! TLS 1.3 to a **scripted broker** (`p_act::service::broker_testkit`: a TLS server on a Unix socket that says what each test
//! tells it to), with the site's CA standing behind every approval and clearance and one frozen clock.
//!
//! What is probe's here: the file (the `broker` block and the two anchor files, read by `Form` and `BrokerBlock::settings`), the
//! verbs the dispatcher runs in process, and the audit lines they leave (the same as in the local form). What is `p_act`'s is
//! `p_act`'s own tests (the transport, every code): these show that probe wires it, and what an agent is told for each way a
//! call ends. All of it runs in the sandbox (Unix sockets, `ssh-keygen`). What cannot: the TCP path and the listener with TLS
//! and the broker together (`probe serve` binds a TCP port), which only the Linux container runs.

use super::*;
use p_act::service::broker_testkit::{Conn, DECLINED, Offer, ScriptedBroker, Site, TestTls, raw_answer};
use p_act::service::{Approver, BrokerLink, Timing};
use std::os::unix::fs::PermissionsExt as _;

/// The product's times, but for the limits a slow step could run into (a handshake, a write, the first attempts, a
/// silence): none of them is what these tests are about, so none is up before the hang guard's time.
fn timing() -> Timing {
    Timing { silence: HANG_GUARD, io: HANG_GUARD, window: HANG_GUARD, ..Timing::default() }
}

/// The service as `probe serve` builds it for a file with a `broker` block, against a scripted broker.
struct BrokerRig {
    pki: Pki,
    broker: ScriptedBroker,
    /// The site, whose one clock the broker, the service and the dispatcher read.
    site: Site,
    service: Service,
    log: Arc<Mutex<Vec<String>>>,
    audit: PathBuf,
    _dir: tempfile::TempDir,
}

impl BrokerRig {
    fn new<S: Fn(&mut Conn) + Send + Sync + 'static>(script: impl FnOnce(&Site) -> S) -> BrokerRig {
        BrokerRig::with(timing(), script)
    }

    fn with<S: Fn(&mut Conn) + Send + Sync + 'static>(times: Timing, script: impl FnOnce(&Site) -> S) -> BrokerRig {
        let tls = TestTls::new("broker.test");
        let pki = Pki::new();
        let site = Site::new("jan");
        let broker = ScriptedBroker::start_with(tls.server(), tls.root_pem().to_owned(), script(&site));
        let dir = tempfile::tempdir().unwrap();
        let (audit, locks, used) = (dir.path().join("audit.log"), dir.path().join("locks"), dir.path().join("used"));
        std::fs::create_dir(&locks).unwrap();
        // The two anchor files, as an operator writes them (0644: nobody but the owner can write), and the file: probe's own
        // reading of it, then `p_act`'s of the block.
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            path
        };
        let root = write("root.pem", tls.root_pem());
        let ca = write("site-ca.pub", &format!("{}\n", site.site_ca_line()));
        let text = format!(
            r#"{{"host":"{HOST}","service_key":{:?},"used_dir":{:?},"max_waiting":4,
                "broker":{{"address":"broker.test:8443","server_name":"broker.test","tls_root":{:?},"site_ca":{:?}}}}}"#,
            pki.service.to_str().unwrap(),
            used.to_str().unwrap(),
            root.to_str().unwrap(),
            ca.to_str().unwrap()
        );
        let crate::config::Form::Broker(file) = crate::config::Form::parse(&text).unwrap() else {
            panic!("the broker form")
        };
        let settings = file.settings(HOST.into()).unwrap();
        let Approver::Broker(settled) = settings.approver() else { panic!("the broker approver") };
        let socket = broker.socket().to_path_buf();
        let connector =
            Box::new(move || UnixStream::connect(&socket).map(|s| Box::new(s) as Box<dyn p_act::broker_tls::Wire>));
        let link = BrokerLink::with_connector(settled, connector, times).unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = log.clone();
        let of_site = site.clone();
        let runner = InProcess {
            audit_file: audit.clone(),
            lock_dir: locks,
            user: "probe".into(),
            before: None,
            time: Some(Moved::reading(move || of_site.now())),
        };
        let service = Service::open(
            &settings,
            crate::service::ProbeActions::new(Box::new(runner)),
            Box::new(move |line| sink.lock().unwrap().push(line.to_string())),
        )
        .unwrap()
        .with_broker_link(link)
        .with_clock(site.service_clock());
        BrokerRig { pki, broker, site, service, log, audit, _dir: dir }
    }

    /// One call of jan's agent with `seconds` to its deadline: what the agent is told, and the service's log line.
    fn call(&self, action: &str, params: &[&str], seconds: i64) -> (Outcome, String) {
        let sent = sign_at(&CallSpec { secs: seconds, ..spec(&self.pki.jan_agent, action, params) }, self.site.now());
        match self.service.handle(&sent.tool(), &AtomicBool::new(false)) {
            Handled::Outcome { outcome, id } => {
                assert_eq!(id, sent.id);
                (outcome, self.log.lock().unwrap().last().cloned().unwrap_or_default())
            }
            other => panic!("not an outcome: {other:?}"),
        }
    }

    /// What the dispatcher wrote to its audit: empty if nothing ran.
    fn ran(&self) -> Vec<String> {
        std::fs::read_to_string(&self.audit).map(|t| t.lines().map(String::from).collect()).unwrap_or_default()
    }
}

fn exact_has(line: &str, needle: &str) -> bool {
    line.split_once(" exact=").is_some_and(|(_, rest)| rest.contains(needle))
}

fn approving(keys: &Site, automatic: bool, at: i64) -> impl Fn(&mut Conn) + Send + Sync + 'static + use<> {
    let keys = keys.clone();
    move |conn: &mut Conn| {
        let submit = conn.submit();
        let mut offer = if automatic { Offer::automatic(&keys, &submit) } else { Offer::new(&keys, &submit) };
        offer.at = at;
        conn.send(&offer.line(&submit));
        conn.wait_for("\"type\":\"ack\"");
    }
}

fn says(tail: &'static str) -> impl Fn(&mut Conn) + Send + Sync + 'static {
    move |conn: &mut Conn| {
        let submit = conn.submit();
        conn.send(&raw_answer(&submit, tail));
        conn.wait_for("\"type\":\"ack\"");
    }
}

#[test]
fn an_approved_call_runs_probes_verb_and_leaves_the_audit_lines_of_the_local_form() {
    for automatic in [false, true] {
        let rig = BrokerRig::new(|site| approving(site, automatic, 0));
        let (outcome, line) = rig.call("sys kit", &[], 30);
        let Outcome::Done { rc: 0, answer } = outcome else { panic!("{outcome:?}: {line}") };
        assert!(answer.contains("\"type\":\"summary\""), "the verb's own records: {answer}");
        assert!(exact_has(&line, if automatic { "approval=automatic" } else { "approval=confirmed" }), "{line}");
        let ran = rig.ran();
        // The dispatcher's own lines for a call that came through the service (as in the local form: the service account is the
        // identity and the call's identifier is named).
        assert_eq!(ran.len(), 2, "{ran:?}");
        assert!(ran[0].starts_with("event=start noun=sys verb=kit args='' identity=probe from=- call="), "{ran:?}");
        assert!(ran[1].starts_with("event=done noun=sys verb=kit args='' identity=probe from=- call="), "{ran:?}");
        assert!(ran[1].contains(" rc=0 "), "{ran:?}");
        assert_eq!((rig.broker.connections(), rig.broker.count("submit")), (1, 1), "one submit, one connection");
        assert_eq!(rig.broker.count_soon("ack", 1), 1);
    }
}

#[test]
fn a_declined_call_is_declined_and_nothing_runs() {
    let rig = BrokerRig::new(|_| says(DECLINED));
    let (outcome, line) = rig.call("sys kit", &[], 30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert!(exact_has(&line, "declined"), "{line}");
    assert!(rig.ran().is_empty(), "nothing ran: {:?}", rig.ran());
}

#[test]
fn a_broker_that_is_not_ready_is_unavailable_with_its_reason_and_is_not_asked_again() {
    for reason in ["not-ready", "directory-stale"] {
        let tail: &'static str =
            Box::leak(format!("\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"{reason}\"").into_boxed_str());
        let rig = BrokerRig::new(|_| says(tail));
        let (outcome, line) = rig.call("sys kit", &[], 30);
        assert_eq!(outcome, Outcome::Unavailable, "{reason}: {line}");
        assert!(exact_has(&line, &format!("broker:{reason}")), "{line}");
        assert!(rig.ran().is_empty(), "nothing ran");
        assert_eq!((rig.broker.connections(), rig.broker.count("submit")), (1, 1), "not sent again in a loop");
    }
}

#[test]
fn a_broker_that_cannot_be_reached_is_unavailable_and_nothing_runs() {
    // A window that is up after the first attempt: how long a service goes on trying is `p_act`'s, and its tests'.
    let rig = BrokerRig::with(Timing { window: Duration::ZERO, ..timing() }, |_| |_: &mut Conn| {});
    std::fs::remove_file(rig.broker.socket()).unwrap();
    let (outcome, line) = rig.call("sys kit", &[], 30);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(exact_has(&line, "no-route:broker-connect:connect:"), "{line}");
    assert!(rig.ran().is_empty());
}

#[test]
fn a_clearance_outside_its_time_is_refused_exactly_at_the_edges_and_nothing_runs() {
    for (at, want) in [(-61, Some("clearance-stale")), (-60, None), (60, None), (61, Some("clearance-ahead"))] {
        let rig = BrokerRig::new(|site| approving(site, false, at));
        let (outcome, line) = rig.call("sys kit", &[], 30);
        match want {
            None => assert!(matches!(outcome, Outcome::Done { rc: 0, .. }), "at {at}: {outcome:?} {line}"),
            Some(code) => {
                assert_eq!(outcome, Outcome::Unavailable, "at {at}: {line}");
                assert!(exact_has(&line, &format!("approval-invalid:{code}")), "at {at}: {line}");
                assert!(rig.ran().is_empty(), "at {at}: nothing ran");
            }
        }
    }
}

#[test]
fn a_call_that_probe_would_refuse_is_refused_before_the_broker_is_asked() {
    // Parameters the table does not accept: refused as invalid (as in the local form), and nobody is asked.
    let rig = BrokerRig::new(|site| approving(site, false, 0));
    let (outcome, line) = rig.call("sys kit", &["extra"], 30);
    assert_eq!(word(&outcome), "refused/invalid", "{line}");
    let (outcome, _) = rig.call("sys nothing", &[], 30);
    assert_eq!(word(&outcome), "refused/invalid");
    // A good call after them: its connection is the first the broker has seen.
    let (outcome, line) = rig.call("sys kit", &[], 30);
    assert!(matches!(outcome, Outcome::Done { rc: 0, .. }), "{outcome:?}: {line}");
    assert_eq!((rig.broker.connections(), rig.broker.count("submit")), (1, 1), "the broker was asked once");
}
