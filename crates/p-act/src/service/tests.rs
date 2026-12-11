//! The core against a service that is not probe: a small [`Actions`] of its own, a fake pledge on a Unix socket, and calls
//! made here (an agent key certified by a delegation key, as pledge issues it). The service's own tests (its table, its
//! dispatcher) are with the service; these are for what is the same for every service. Needs `ssh-keygen`, and a directory where
//! Unix sockets can be bound.

use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
#[cfg(feature = "service-http")]
use p_ermit::testing::HeldPort;

use crate::exchange::{
    Answer, By, ClearancePolicy, LineReader, Message, Outcome as Answered, PledgeReason, Refused, write_message,
};
use crate::rating::Rating;
use crate::service::outcome::{Outcome, Why};
use crate::service::pledge::POLICY;
use crate::service::{
    Actions, Approved, Caller, Handled, LocalParts, ParamSpec, Rejected, Service, Settings, ToolCall, ToolSpec,
};
use crate::sign::{PublicKey, Signer, sign_approval, sign_call, signature_to_base64};
use crate::testing::{HANG_GUARD, holds};
use crate::{Call, CallContent, CallId, Document, ServiceId, Timestamp};

const HOST: &str = "demohost";

fn keygen(args: &[&str]) {
    let out = Command::new("ssh-keygen").args(args).stdin(Stdio::null()).output().expect("these tests need ssh-keygen");
    assert!(out.status.success(), "ssh-keygen {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn key(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", path.to_str().unwrap()]);
    path
}

/// A service that is not probe: one action, `do it` (no parameters, rated harmless, output with outside text), and one that
/// takes a parameter, `look` (rated by the parameter: `x` is harmless, anything else is the top of a scale).
pub(crate) struct Demo {
    performed: Mutex<Vec<String>>,
    /// The parameters `arguments_ok` was asked about.
    judged: Mutex<Vec<String>>,
    /// Who each rated call was for, as `person:groups`.
    rated_for: Mutex<Vec<String>>,
    /// How many times each `look` parameter was rated: what rates differently the second time (below).
    rated_times: Mutex<std::collections::HashMap<String, usize>>,
    /// `rate` of `look stuck` waits here until it is set: a service whose own code does not come back.
    gate: (Mutex<bool>, std::sync::Condvar),
    tools: Vec<ToolSpec>,
}

impl Demo {
    fn new() -> Demo {
        let tool = |action: &str, max_params: usize, host_text: bool| ToolSpec {
            action: action.into(),
            title: action.into(),
            description: format!("Rated (worst case): exposure secret, damage lasting, disruption outage. {action}."),
            rating: Rating::WORST,
            host_text,
            max_params,
            param_max_len: 64,
            param_pattern: Some("^[a-z]+$".into()),
            positions: Vec::new(),
            min_params: 0,
        };
        Demo {
            performed: Mutex::new(Vec::new()),
            judged: Mutex::new(Vec::new()),
            rated_for: Mutex::new(Vec::new()),
            rated_times: Mutex::new(std::collections::HashMap::new()),
            gate: (Mutex::new(false), std::sync::Condvar::new()),
            tools: vec![tool("do it", 0, true), tool("look", 2, false)],
        }
    }
}

impl Actions for Demo {
    fn name(&self) -> &str {
        "demo"
    }

    fn catalogue(&self) -> &[ToolSpec] {
        &self.tools
    }

    fn instructions(&self) -> &str {
        "Each tool is one action of the demo service."
    }

    fn arguments_ok(&self, action: &str, params: &[String]) -> bool {
        self.judged.lock().unwrap().push(params.join(" "));
        // `look` takes lower-case words; `do it` takes none, whatever they are.
        action == "look" && params.len() <= 2 && params.iter().all(|p| p.chars().all(|c| c.is_ascii_lowercase()))
            || action == "do it" && params.is_empty()
    }

    fn rate(&self, caller: &Caller, action: &str, params: &[String]) -> Result<Rating, Rejected> {
        self.rated_for.lock().unwrap().push(format!("{}:{}", caller.person(), caller.groups().join(",")));
        match (action, params.first().map(String::as_str)) {
            ("look", Some("x")) | ("do it", None) => Ok(Rating::HARMLESS),
            ("look", Some("stuck")) => {
                let (open, changed) = &self.gate;
                // A test that fails while a call is in here must not leave it there for ever.
                let _open = changed.wait_timeout_while(open.lock().unwrap(), HANG_GUARD, |open| !*open).unwrap();
                Ok(Rating::HARMLESS)
            }
            ("look", Some("bad")) => Err(Rejected::Invalid("bad is not a thing to look at".into())),
            // Rated differently the second time a call is rated (before the approval, and again before it runs).
            ("look", Some(word @ ("rise" | "reject"))) => {
                let mut times = self.rated_times.lock().unwrap();
                let n = times.entry(word.to_owned()).or_insert(0);
                *n += 1;
                match (word, *n) {
                    (_, 1) => Ok(Rating::HARMLESS),
                    ("rise", _) => Ok(Rating::WORST),
                    _ => Err(Rejected::NotAllowed("changed while asking".into())),
                }
            }
            ("look", Some("denied")) => Err(Rejected::NotAllowed("denied by a rule".into())),
            ("look", Some("later")) => Err(Rejected::TryLater("busy with something else".into())),
            _ => Ok(Rating::WORST),
        }
    }

    fn perform(
        &self,
        caller: &Caller,
        approved: Approved,
        call_id: &str,
        _until: i64,
        action: &str,
        _params: &[String],
    ) -> (Outcome, String) {
        self.performed.lock().unwrap().push(format!(
            "{call_id} {action} host_text={} for={}",
            approved.host_text,
            caller.person()
        ));
        (Outcome::Done { rc: 0, answer: "ok\n".into() }, "ran".into())
    }
}

struct Pki {
    dir: tempfile::TempDir,
    agent: Signer,
    confirmed: PathBuf,
    automatic: PathBuf,
    service: PathBuf,
    host_pub: PublicKey,
}

impl Pki {
    fn new() -> Pki {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let host = key(p, "host");
        crate::service::setup::run(&host, HOST, &p.join("svc"), "demo").expect("setup");
        let ca = key(p, "jan-delegation");
        let agent_key = key(p, "agent");
        keygen(&[
            "-q",
            "-s",
            ca.to_str().unwrap(),
            "-I",
            "jan",
            "-n",
            "jan",
            "-V",
            "20200101Z:20990101Z",
            "-O",
            "clear",
            "-O",
            "extension:groups@procession=ops,rt",
            &format!("{}.pub", agent_key.display()),
        ]);
        Pki {
            host_pub: PublicKey::read(&p.join("host.pub")).unwrap(),
            service: p.join("svc/service-key"),
            agent: Signer::certified(agent_key).unwrap(),
            confirmed: key(p, "confirmed"),
            automatic: key(p, "automatic"),
            dir,
        }
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
enum Plan {
    Approve(PathBuf),
    Decline,
    Refuse(PledgeReason),
    Expire,
    Close,
    /// Declines once the test lets go of its end.
    #[cfg_attr(not(feature = "service-http"), allow(dead_code))]
    Hold(Arc<Mutex<std::sync::mpsc::Receiver<()>>>),
}

struct FakePledge {
    dir: PathBuf,
    socket: PathBuf,
    submitted: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
}

impl FakePledge {
    fn start(plan: Plan) -> FakePledge {
        let base = if Path::new("/tmp/claude").is_dir() { PathBuf::from("/tmp/claude") } else { std::env::temp_dir() };
        let dir = base.join(format!("pa{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("service.sock");
        let listener = UnixListener::bind(&socket).expect("a socket can be bound here");
        let (submitted, stop) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (s, st) = (submitted.clone(), stop.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                // `Drop` sets the flag and connects once, to wake this accept.
                let Ok(stream) = stream else { break };
                if st.load(Ordering::SeqCst) {
                    break;
                }
                let (plan, s) = (plan.clone(), s.clone());
                std::thread::spawn(move || connection(&stream, &plan, &s));
            }
        });
        FakePledge { dir, socket, submitted, stop }
    }
}

impl Drop for FakePledge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.socket);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn connection(stream: &UnixStream, plan: &Plan, submitted: &Mutex<Vec<String>>) {
    let mut reader = LineReader::new(stream);
    let Ok(Some(Message::Submit(submit))) = reader.read_message(POLICY) else { return };
    submitted.lock().unwrap().push(String::from_utf8_lossy(submit.request().as_bytes()).into_owned());
    let hash = submit.hash();
    let say = |outcome| {
        let _ =
            write_message(&mut &*stream, &Message::Answer(Answer { request: hash, outcome }), ClearancePolicy::Refused);
    };
    match plan {
        Plan::Approve(path) => {
            let signed = sign_approval(&Signer::plain(path), submit.request()).unwrap();
            say(Answered::Approved(crate::exchange::Approved::new(&signed, None).unwrap()));
        }
        Plan::Decline => say(Answered::Declined),
        Plan::Refuse(reason) => say(Answered::Refused(Refused::Pledge(*reason))),
        Plan::Expire => say(Answered::Expired(By::Pledge)),
        Plan::Close => {}
        Plan::Hold(held) => {
            let _ = held.lock().unwrap().recv_timeout(HANG_GUARD);
            say(Answered::Declined);
        }
    }
}

/// A signed call for `action` with `params`, for the service `service_name` on the demo host, with a fresh identifier and
/// a deadline `seconds` after `now` (a test's own clock).
fn signed_call_at(
    pki: &Pki,
    action: &str,
    params: &[&str],
    service_name: &str,
    now: i64,
    seconds: i64,
) -> (String, Vec<String>, String, String, String) {
    let id = format!("{:08x}-0000-4000-8000-{:012x}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst));
    let params: Vec<String> = params.iter().map(ToString::to_string).collect();
    let deadline = Timestamp::from_unix(now + seconds).unwrap();
    let call = Call::compose(&CallContent {
        id: CallId::parse(&id).unwrap(),
        deadline,
        service: ServiceId { host: HOST.into(), name: service_name.into() },
        action: action.into(),
        params: params.clone(),
        claim: None,
    })
    .unwrap();
    let sig = sign_call(&pki.agent, &call).unwrap();
    (
        action.replace(' ', "_"),
        params,
        base64::engine::general_purpose::STANDARD.encode(call.as_bytes()),
        signature_to_base64(&sig),
        id,
    )
}

struct Rig {
    /// The service's clock, which stands still: a call's deadline passes by no test's slowness.
    now: i64,
    pki: Pki,
    pledge: FakePledge,
    service: Service<Demo>,
    log: Arc<Mutex<Vec<String>>>,
}

impl Rig {
    fn new(plan: impl FnOnce(&Pki) -> Plan) -> Rig {
        Rig::with_slots(4, plan)
    }

    /// A rig whose service lets `max_waiting` calls be rated, waiting or performed at once.
    fn with_slots(max_waiting: usize, plan: impl FnOnce(&Pki) -> Plan) -> Rig {
        let pki = Pki::new();
        let pledge = FakePledge::start(plan(&pki));
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = log.clone();
        let public = |path: &Path| PathBuf::from(format!("{}.pub", path.display()));
        let used = pki.dir.path().join("used");
        let settings = Settings::local(LocalParts {
            host: HOST.into(),
            service_key: pki.service.clone(),
            used_dir: used.clone(),
            max_waiting,
            person: "jan".into(),
            confirmed_key: public(&pki.confirmed),
            automatic_key: public(&pki.automatic),
            pledge_socket: pledge.socket.clone(),
            pledge_uid: p_ermit::peer::own_uid(),
        })
        .unwrap();
        // The directory of identifiers is made by `open`, mode 0700.
        let now = Timestamp::now().unwrap().unix();
        let service =
            Service::open(&settings, Demo::new(), Box::new(move |line| sink.lock().unwrap().push(line.to_string())))
                .unwrap()
                .with_clock(Box::new(move || Timestamp::from_unix(now).unwrap()));
        assert_eq!(std::fs::metadata(&used).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(pki.host_pub.to_string().starts_with("ssh-ed25519"));
        Rig { now, pki, pledge, service, log }
    }

    /// A signed call for `action` with `params`, for this service (or `service_name`), with a fresh identifier.
    fn call(&self, action: &str, params: &[&str], service_name: &str) -> (String, Vec<String>, String, String, String) {
        signed_call_at(&self.pki, action, params, service_name, self.now, 30)
    }

    fn handle(&self, call: &(String, Vec<String>, String, String, String)) -> (Outcome, String) {
        let tool = ToolCall { name: &call.0, params: &call.1, claim: None, call: &call.2, call_sig: &call.3 };
        match self.service.handle(&tool, &AtomicBool::new(false)) {
            Handled::Outcome { outcome, id } => {
                assert_eq!(id, call.4);
                let exact = self.log.lock().unwrap().last().cloned().unwrap_or_default();
                (outcome, exact)
            }
            other => panic!("not an outcome: {other:?}"),
        }
    }
}

#[test]
fn an_approved_call_is_performed_by_the_service_with_what_was_approved_and_logged_in_the_documented_words() {
    let rig = Rig::new(|pki| Plan::Approve(pki.automatic.clone()));
    let call = rig.call("do it", &[], "demo");
    let (outcome, line) = rig.handle(&call);
    assert_eq!(outcome, Outcome::Done { rc: 0, answer: "ok\n".into() });
    // The log line: the words every service shares, and the words a script greps.
    assert!(line.starts_with(&format!("call id={} hash=sha256:", call.4)), "{line}");
    assert!(line.contains(" person=jan action='do it' outcome=done exact='ran approval=automatic'"), "{line}");
    // What was approved reaches the service's action: the rating and the mark the request carried (signed with the rating).
    let performed = rig.service.actions.performed.lock().unwrap().clone();
    assert_eq!(performed, [format!("{} do it host_text=true for=jan", call.4)]);
    let request = rig.pledge.submitted.lock().unwrap()[0].clone();
    assert!(request.contains("\"host_text\":true") && request.contains("\"exposure\":\"open\""), "{request}");
}

#[test]
fn what_pledge_answers_is_told_to_the_agent_in_the_closed_list_and_nothing_is_performed() {
    for (plan, expected, exact) in [
        (Plan::Decline, Outcome::Declined, "declined"),
        (Plan::Expire, Outcome::Expired, "expired-by-pledge"),
        (Plan::Refuse(PledgeReason::Ceiling), Outcome::Refused(Why::NotAllowed), "pledge:ceiling"),
        (Plan::Refuse(PledgeReason::Limit), Outcome::Refused(Why::TryLater), "pledge:limit"),
        (Plan::Refuse(PledgeReason::Malformed), Outcome::Refused(Why::Invalid), "pledge:malformed"),
        (Plan::Refuse(PledgeReason::ServiceMismatch), Outcome::Unavailable, "pledge:service-mismatch"),
        (Plan::Close, Outcome::Unavailable, "no-route:pledge closed the connection"),
    ] {
        let rig = Rig::new(move |_| plan);
        let (outcome, line) = rig.handle(&rig.call("do it", &[], "demo"));
        assert_eq!(outcome, expected, "{exact}");
        assert!(line.contains(&format!("exact={}", crate::service::audit::quote(exact))), "{line}");
        assert!(rig.service.actions.performed.lock().unwrap().is_empty());
    }
}

#[test]
fn what_the_service_refuses_before_anybody_is_asked_is_refused_as_invalid_with_its_exact_code() {
    let rig = Rig::new(|_| Plan::Close);
    for (call, exact) in [
        (rig.call("do it", &[], "other"), "wrong-service"),
        (rig.call("nothing", &[], "demo"), "unknown-action"),
        (rig.call("do it", &["x"], "demo"), "params-not-accepted"),
        (rig.call("look", &["UPPER"], "demo"), "params-not-accepted"),
        (rig.call("look", &["bad"], "demo"), "params-not-accepted:bad is not a thing to look at"),
    ] {
        let (outcome, line) = rig.handle(&call);
        assert_eq!(outcome, Outcome::Refused(Why::Invalid), "{exact}");
        assert!(line.contains(&format!("exact={}", crate::service::audit::quote(exact))), "{line}");
    }
    assert!(rig.pledge.submitted.lock().unwrap().is_empty(), "nobody was asked");
    // The tool call must say what the call says.
    let mut call = rig.call("do it", &[], "demo");
    call.0 = "look".into();
    assert_eq!(rig.handle(&call).0, Outcome::Refused(Why::Invalid));
    assert!(rig.log.lock().unwrap().last().unwrap().contains("exact=mismatch"));
}

#[test]
fn a_value_outside_its_catalogue_pattern_reaches_no_rule_of_the_service() {
    let mut rig = Rig::new(|_| Plan::Decline);
    // `arguments_ok` takes any lower-case words; the catalogue's patterns take less, and are not anchored.
    let look = &mut rig.service.actions.tools[1];
    look.param_pattern = None;
    look.max_params = 2;
    look.positions = vec![
        ParamSpec { name: "what".into(), max_len: 8, pattern: Some("x|ab".into()), narrowable: false },
        ParamSpec { name: "how".into(), max_len: 8, pattern: Some("cd".into()), narrowable: false },
    ];
    for params in [&["abz"][..], &["zab"], &["cd"], &["ab", "ab"], &["ab", "cdz"]] {
        let (outcome, line) = rig.handle(&rig.call("look", params, "demo"));
        assert_eq!(outcome, Outcome::Refused(Why::Invalid), "{params:?}");
        assert!(line.contains(&format!("exact={}", crate::service::audit::quote("params-not-accepted"))), "{line}");
    }
    assert!(rig.service.actions.judged.lock().unwrap().is_empty(), "arguments_ok saw none");
    assert!(rig.service.actions.rated_for.lock().unwrap().is_empty(), "rate saw none");
    assert!(rig.pledge.submitted.lock().unwrap().is_empty(), "nobody was asked");
    assert_eq!(rig.handle(&rig.call("look", &["ab", "cd"], "demo")).0, Outcome::Declined);
    // One pattern for all parameters holds each of them.
    let look = &mut rig.service.actions.tools[1];
    look.positions.clear();
    look.param_pattern = Some("ab".into());
    assert_eq!(rig.handle(&rig.call("look", &["ab", "abz"], "demo")).0, Outcome::Refused(Why::Invalid));
    assert_eq!(rig.handle(&rig.call("look", &["ab", "ab"], "demo")).0, Outcome::Declined);
}

#[test]
fn a_services_own_refusal_is_refused_with_the_class_it_gave_and_its_exact_code_and_nobody_is_asked() {
    let rig = Rig::new(|_| Plan::Close);
    for (call, class, exact) in [
        (rig.call("look", &["bad"], "demo"), Why::Invalid, "params-not-accepted:bad is not a thing to look at"),
        (rig.call("look", &["denied"], "demo"), Why::NotAllowed, "service-rule:denied by a rule"),
        (rig.call("look", &["later"], "demo"), Why::TryLater, "service-rule:busy with something else"),
    ] {
        let (outcome, line) = rig.handle(&call);
        assert_eq!(outcome, Outcome::Refused(class), "{exact}");
        assert!(line.contains(&format!("exact={}", crate::service::audit::quote(exact))), "{line}");
    }
    assert!(rig.pledge.submitted.lock().unwrap().is_empty(), "nobody was asked");
}

#[test]
fn the_core_rates_again_before_it_performs_and_performs_nothing_if_the_rating_rose_or_the_rule_now_rejects() {
    for (word, exact) in [("rise", "rating-rose"), ("reject", "service-rule:changed while asking")] {
        let rig = Rig::new(|pki| Plan::Approve(pki.automatic.clone()));
        let call = rig.call("look", &[word], "demo");
        let (outcome, line) = rig.handle(&call);
        assert_eq!(outcome, Outcome::Refused(Why::TryLater), "{word}");
        assert!(line.contains(&format!("exact={}", crate::service::audit::quote(exact))), "{line}");
        assert!(rig.service.actions.performed.lock().unwrap().is_empty(), "{word}: nothing was performed");
        assert_eq!(
            rig.pledge.submitted.lock().unwrap().len(),
            1,
            "{word}: the person was asked once, with the first rating"
        );
        assert_eq!(
            rig.service.actions.rated_times.lock().unwrap()[word],
            2,
            "rated before it was asked and again before it ran"
        );
    }
    // A rule that rates the same both times performs: the case for every service whose rating is a function of the parameters.
    let rig = Rig::new(|pki| Plan::Approve(pki.automatic.clone()));
    let call = rig.call("look", &["x"], "demo");
    assert!(matches!(rig.handle(&call).0, Outcome::Done { .. }));
    assert_eq!(rig.service.actions.performed.lock().unwrap().len(), 1);
}

#[test]
fn an_identifier_is_taken_once_and_the_service_name_is_the_actions() {
    let rig = Rig::new(|pki| Plan::Approve(pki.automatic.clone()));
    let call = rig.call("look", &["x"], "demo");
    assert!(matches!(rig.handle(&call).0, Outcome::Done { .. }));
    let (again, line) = rig.handle(&call);
    assert_eq!(again, Outcome::Refused(Why::Invalid));
    assert!(line.contains("exact=call-used"), "{line}");
    // A rating above what the automatic key may approve is not performed: the approval does not verify.
    let top = rig.call("look", &["y"], "demo");
    let (outcome, line) = rig.handle(&top);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(line.contains("exact=") && line.contains("approval-invalid"), "{line}");
    assert_eq!(rig.service.actions.performed.lock().unwrap().len(), 1);
}

// ---- the catalogue: one source ---------------------------------------------------------------

#[test]
fn what_the_core_knows_of_an_action_and_the_listing_are_derived_from_the_one_catalogue() {
    let demo = Demo::new();
    assert!(demo.check_catalogue().is_ok());
    // `find` is derived: it cannot say what the catalogue does not.
    let found = demo.find("do it").unwrap();
    assert!(!found.takes_params && found.host_text);
    let found = demo.find("look").unwrap();
    assert!(found.takes_params && !found.host_text);
    assert_eq!(demo.find("look at"), None);
    assert_eq!(demo.find(""), None);
    // The listing is the catalogue's, tool by tool.
    let listing = demo.listing();
    assert_eq!(listing.len(), 2);
    let tool = &listing[0];
    assert_eq!(tool["name"], "do_it");
    assert_eq!(tool["title"], "do it");
    assert_eq!(tool["_meta"]["procession/host_text"], true);
    assert_eq!(
        tool["_meta"]["procession/rating"],
        serde_json::json!({"exposure": "secret", "damage": "lasting", "disruption": "outage"})
    );
    assert_eq!(tool["inputSchema"]["properties"]["params"]["maxItems"], 0);
    assert_eq!(tool["inputSchema"]["properties"]["params"]["items"]["pattern"], "^(?:^[a-z]+$)$");
    assert_eq!(tool["inputSchema"]["properties"]["claim"]["maxLength"], 200);
    assert_eq!(tool["inputSchema"]["required"], serde_json::json!(["params"]));
    assert!(tool["inputSchema"]["properties"].get("wait_seconds").is_none(), "wait_seconds is pact's");
    assert_eq!(
        tool["annotations"],
        serde_json::json!({"readOnlyHint": false, "destructiveHint": true, "openWorldHint": false})
    );
    assert_eq!(listing[1]["inputSchema"]["properties"]["params"]["maxItems"], 2);
    assert_eq!(listing[1]["_meta"]["procession/host_text"], false);
}

#[test]
fn a_catalogue_pact_would_drop_from_is_refused_at_the_service() {
    let good = Demo::new().tools[0].clone();
    let with = |change: &dyn Fn(&mut ToolSpec)| {
        let mut tool = good.clone();
        change(&mut tool);
        tool.check()
    };
    assert!(with(&|_| {}).is_ok());
    for (what, change) in [
        ("an action that is not words", (&|t: &mut ToolSpec| t.action = "Do It".into()) as &dyn Fn(&mut ToolSpec)),
        ("an empty action", &|t| t.action = String::new()),
        ("two spaces", &|t| t.action = "do  it".into()),
        ("a name over 64", &|t| t.action = "a".repeat(65)),
        ("a description over 600", &|t| t.description = "d".repeat(601)),
        ("a line break in the description", &|t| t.description = "a\nb".into()),
        ("a bidi mark in the title", &|t| t.title = "a\u{202e}b".into()),
        ("a title over 100", &|t| t.title = "t".repeat(101)),
        ("too many parameters", &|t| t.max_params = 65),
        ("a parameter length of 0", &|t| t.param_max_len = 0),
        ("a parameter length over 512", &|t| t.param_max_len = 513),
        ("a pattern that is not printable ASCII", &|t| t.param_pattern = Some("\u{e9}".into())),
        ("a pattern over 506", &|t| t.param_pattern = Some("a".repeat(507))),
        ("a pattern the engine refuses", &|t| t.param_pattern = Some("a)|(?:b".into())),
    ] {
        let e = with(change).unwrap_err();
        assert!(e.starts_with("the tool `"), "{what}: {e}");
        assert!(p_ermit::text::check(&e).is_ok(), "{what}: {e:?}");
    }
    assert!(with(&|t| t.description = "d".repeat(600)).is_ok(), "600 is the limit");
    assert!(with(&|t| t.action = "a".repeat(64)).is_ok());
    // Two tools with one action.
    let twice = [good.clone(), good];
    assert!(
        crate::service::catalogue::check_catalogue(&twice).unwrap_err().contains("action `do it` is offered twice")
    );
    // The name is the action's words joined by `_` and nothing else: a `-` stays, so these two differ and both are offered.
    let mut dashed = twice[0].clone();
    dashed.action = "a-b c".into();
    let mut other = twice[0].clone();
    other.action = "a b-c".into();
    assert_eq!((dashed.tool_name(), other.tool_name()), ("a-b_c".to_owned(), "a_b-c".to_owned()));
    assert!(crate::service::catalogue::check_catalogue(&[dashed, other]).is_ok());
}

/// The listing of every tool of a catalogue passes `pact`'s own reading of it with nothing dropped: the model's signer takes
/// exactly the tools the service means.
#[cfg(feature = "pact")]
#[test]
fn every_tool_of_the_catalogue_passes_pacts_catalogue_with_nothing_dropped() {
    use crate::pact::catalogue::{Catalogue, HOST_TEXT_SENTENCE};
    use crate::pact::transport::Memory;
    use crate::pact::{Service as PactService, Settings as PactSettings};

    let demo = Demo::new();
    let listing = serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {"tools": demo.listing()}});
    let transport = Memory::new(move |_, _, _| Ok(listing.clone()));
    let service = PactService { host: "a.example".into(), name: "demo".into(), url: "http://127.0.0.1:1/mcp".into() };
    let (catalogue, log) = Catalogue::build(&[service], &PactSettings::new(120, None), &transport);
    assert!(log.is_empty(), "{log:?}");
    assert_eq!(catalogue.tools.len(), demo.catalogue().len(), "nothing dropped");
    for spec in demo.catalogue() {
        let tool = catalogue.find(&spec.tool_name()).unwrap_or_else(|| panic!("{} dropped", spec.action));
        assert_eq!((tool.host_text, tool.action.as_str()), (spec.host_text, spec.action.as_str()));
        assert_eq!(tool.description, spec.description, "the service's words, as it wrote them");
        // pact's own sentence is only on the tool that is marked, after the service's text.
        assert_eq!(tool.shown_description().ends_with(HOST_TEXT_SENTENCE), spec.host_text);
        assert_eq!(tool.bounds.max_items, spec.max_params);
        assert_eq!(tool.bounds.item_max_len, spec.param_max_len);
    }
}

#[test]
fn opening_settings_names_the_path_that_cannot_be_read_and_never_half_builds_a_service() {
    let pki = Pki::new();
    let good = |used: PathBuf| LocalParts {
        host: HOST.into(),
        service_key: pki.service.clone(),
        used_dir: used,
        max_waiting: 4,
        person: "jan".into(),
        confirmed_key: PathBuf::from(format!("{}.pub", pki.confirmed.display())),
        automatic_key: PathBuf::from(format!("{}.pub", pki.automatic.display())),
        pledge_socket: pki.dir.path().join("none.sock"),
        pledge_uid: p_ermit::peer::own_uid(),
    };
    let open =
        |parts: LocalParts| Service::open(&Settings::local(parts).unwrap(), Demo::new(), Box::new(|_| ())).map(|_| ());
    assert!(open(good(pki.dir.path().join("used-a"))).is_ok());
    // A catalogue with a pattern the engine refuses is a service that does not start.
    let mut broken = Demo::new();
    broken.tools[1].param_pattern = Some("(".into());
    let settings = Settings::local(good(pki.dir.path().join("used-e"))).unwrap();
    let error = Service::open(&settings, broken, Box::new(|_| ())).map(|_| ()).unwrap_err();
    assert!(error.contains("`look`") && error.contains("refused by the engine"), "{error}");
    let missing = pki.dir.path().join("no-such-key");
    for (what, parts) in [
        ("service key", LocalParts { service_key: missing.clone(), ..good(pki.dir.path().join("used-b")) }),
        ("confirmed key", LocalParts { confirmed_key: missing.clone(), ..good(pki.dir.path().join("used-c")) }),
        ("automatic key", LocalParts { automatic_key: missing.clone(), ..good(pki.dir.path().join("used-d")) }),
    ] {
        let error = open(parts).unwrap_err();
        assert!(error.starts_with(&missing.display().to_string()), "{what}: {error}");
    }
}

// ---- the listener: on a runtime the service has, or on one made for it -------------------------

/// A loopback listener on a port the system chose, which the caller **holds** (no gap between finding the port and having it);
/// `None`, with SKIPPED said, where no port can be bound (strict under `PACT_REQUIRE_TCP=1`).
#[cfg(feature = "service-http")]
fn hold_port() -> Option<std::net::TcpListener> {
    match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => Some(listener),
        Err(e) => {
            assert!(
                std::env::var_os("PACT_REQUIRE_TCP").is_none_or(|v| v.is_empty() || v == "0"),
                "PACT_REQUIRE_TCP is set and this environment does not allow binding a TCP port: {e}"
            );
            eprintln!("SKIPPED: this environment does not allow binding a TCP port: {e}");
            None
        }
    }
}

/// A loopback port for a test that has to give a **port number** to code that binds it itself (the settings refuse port
/// 0): held by the test for as long as the value lives, so nobody else gets it. `None`, with SKIPPED said, where no port
/// can be bound (strict under `PACT_REQUIRE_TCP=1`).
#[cfg(feature = "service-http")]
fn held_port() -> Option<HeldPort> {
    match HeldPort::new() {
        Ok(port) => Some(port),
        Err(e) => {
            assert!(
                std::env::var_os("PACT_REQUIRE_TCP").is_none_or(|v| v.is_empty() || v == "0"),
                "PACT_REQUIRE_TCP is set and this environment does not allow binding a TCP port: {e}"
            );
            eprintln!("SKIPPED: this environment does not allow binding a TCP port: {e}");
            None
        }
    }
}

#[cfg(feature = "service-http")]
#[test]
fn serve_async_runs_on_the_runtime_it_is_given_and_serves_the_mcp_layer() {
    use crate::service::http::{HttpSettings, serve_async};
    use std::io::{Read, Write};

    let Some(held) = held_port() else { return };
    let port = held.port();
    let rig = Rig::new(|_| Plan::Close);
    let service = Arc::new(rig.service);
    let settings = HttpSettings::new(&format!("127.0.0.1:{port}")).unwrap();
    // A runtime the service already has: a current-thread one. `serve_async` makes none of its own.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let (bound_tx, bound_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            serve_async(&settings, service, move |address| {
                let _ = bound_tx.send(address.to_owned());
            })
            .await
        });
        let Ok(announced) = bound_rx.await else { panic!("nothing was announced: {:?}", task.await) };
        assert_eq!(announced, format!("127.0.0.1:{port}"), "announced once it is bound");
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: x\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        // The client is plain blocking I/O on a thread of its own, so that the runtime under test only serves.
        let reply = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.set_read_timeout(Some(HANG_GUARD)).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        })
        .await
        .unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        // The service's name and words come from the actions, not from the transport.
        assert!(reply.contains(r#""name":"demo""#) && reply.contains("Each tool is one action of the demo service."), "{reply}");
        task.abort();
    });
}

#[cfg(feature = "service-http")]
#[test]
fn an_address_that_is_taken_is_cannot_listen_on_and_naming_it() {
    use crate::service::http::{HttpSettings, serve};

    // The port is held from the moment it is found: nothing can take it between, and the service finds it taken.
    let Some(taken) = hold_port() else { return };
    let port = taken.local_addr().unwrap().port();
    let rig = Rig::new(|_| Plan::Close);
    let settings = HttpSettings::new(&format!("127.0.0.1:{port}")).unwrap();
    let error = serve(&settings, Arc::new(rig.service), |_| panic!("not bound: not announced")).unwrap_err();
    assert!(error.starts_with(&format!("cannot listen on 127.0.0.1:{port}: ")), "{error}");
    drop(taken);
}

/// A service of the demo actions with every part real, for the tests of the layers that only need a `Service`.
#[cfg(feature = "service-http")]
pub(crate) fn demo_rig() -> Service<Demo> {
    Rig::new(|_| Plan::Close).service
}

/// What a streamed answer's body is, piece by piece, as it is written.
#[cfg(feature = "service-http")]
#[derive(Clone, Default)]
struct Pieces(Arc<Mutex<Vec<Vec<u8>>>>);

#[cfg(feature = "service-http")]
impl crate::service::mcp::ResponseWriter for Pieces {
    fn head(&mut self, _: u16, _: &[(String, String)]) -> std::io::Result<()> {
        Ok(())
    }

    fn body(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.0.lock().unwrap().push(bytes.to_vec());
        Ok(())
    }
}

#[cfg(feature = "service-http")]
#[test]
fn a_keepalive_comment_goes_out_once_in_each_interval_of_the_clock() {
    use crate::service::mcp::{HttpRequest, KEEPALIVE, Mcp};

    // The call waits at pledge until the test lets go: the stream is open for as long as the test looks.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let rig = Rig::new(|_| Plan::Hold(Arc::new(Mutex::new(held))));
    // The stream's clock: it stands until the test moves it, and counts how often it is looked at.
    let from = Instant::now();
    let (moved, looks) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let (at, looked) = (moved.clone(), looks.clone());
    let mcp = Mcp::new(&rig.service).with_monotonic(move || {
        looked.fetch_add(1, Ordering::SeqCst);
        from + Duration::from_secs(at.load(Ordering::SeqCst))
    });
    let (name, params, call, sig, _) = rig.call("look", &["x"], "demo");
    let meta = serde_json::json!({"procession/call": call, "procession/call_sig": sig, "progressToken": 1});
    let body = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": {"params": params}, "_meta": meta}});
    let headers = [("Content-Type", "application/json"), ("Accept", "application/json, text/event-stream")];
    let request = HttpRequest {
        method: "POST".into(),
        path: "/mcp".into(),
        headers: headers.map(|(k, v)| (k.to_owned(), v.to_owned())).to_vec(),
        body: body.to_string().into_bytes(),
    };
    let pieces = Pieces::default();
    let comments = || pieces.0.lock().unwrap().iter().filter(|p| p.starts_with(b": keepalive")).count();
    // Several more looks of the stream at its clock: what it was going to write at the time that stands, it has written.
    let looked_again = || {
        let seen = looks.load(Ordering::SeqCst);
        holds("the stream looks at its clock again", || looks.load(Ordering::SeqCst) >= seen + 5);
    };
    std::thread::scope(|scope| {
        let mut out = pieces.clone();
        let (mcp, request) = (&mcp, &request);
        scope.spawn(move || mcp.serve(request, &AtomicBool::new(false), &mut out));
        let interval = KEEPALIVE.as_secs();
        for (n, at) in [(0, 0), (0, interval - 1), (1, interval), (1, 2 * interval - 1), (2, 2 * interval)] {
            moved.store(at, Ordering::SeqCst);
            holds("the comments that are due", || comments() >= n);
            looked_again();
            assert_eq!(comments(), n, "at {at} s");
        }
        drop(release);
    });
}

#[test]
fn the_caller_is_read_from_the_agents_certificate_and_goes_to_rate_and_to_perform() {
    let rig = Rig::new(|pki| Plan::Approve(pki.automatic.clone()));
    let call = rig.call("do it", &[], "demo");
    let (outcome, _) = rig.handle(&call);
    assert_eq!(outcome, Outcome::Done { rc: 0, answer: "ok\n".into() });
    // At `rate` (before the person is asked, and again before it runs): the person and the delegation's groups (sorted, as
    // the certificate carries them), the same both times.
    assert_eq!(rig.service.actions.rated_for.lock().unwrap().clone(), ["jan:ops,rt", "jan:ops,rt"]);
    // At `perform`: the person, verified by the approval.
    assert!(rig.service.actions.performed.lock().unwrap()[0].ends_with(" for=jan"));
}

#[test]
fn a_call_whose_agent_certificate_cannot_be_read_ends_before_anyone_is_asked() {
    let rig = Rig::new(|pki| Plan::Approve(pki.automatic.clone()));
    // The call is signed with a plain key: no certificate in the signature to read the person from.
    let plain = key(rig.pki.dir.path(), "plain-agent");
    let id = format!("{:08x}-0000-4000-8000-{:012x}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst));
    let call = Call::compose(&CallContent {
        id: CallId::parse(&id).unwrap(),
        deadline: Timestamp::from_unix(rig.now + 30).unwrap(),
        service: ServiceId { host: HOST.into(), name: "demo".into() },
        action: "do it".into(),
        params: vec![],
        claim: None,
    })
    .unwrap();
    let sig = sign_call(&Signer::plain(plain), &call).unwrap();
    let tool = ToolCall {
        name: "do_it",
        params: &[],
        claim: None,
        call: &base64::engine::general_purpose::STANDARD.encode(call.as_bytes()),
        call_sig: &signature_to_base64(&sig),
    };
    let Handled::Outcome { outcome, .. } = rig.service.handle(&tool, &AtomicBool::new(false)) else { panic!() };
    assert_eq!(outcome, Outcome::Refused(Why::Invalid));
    let line = rig.log.lock().unwrap().last().cloned().unwrap();
    assert!(line.contains("outcome=refused/invalid exact='agent-certificate:"), "{line}");
    assert!(rig.pledge.submitted.lock().unwrap().is_empty(), "nobody was asked");
    assert!(rig.service.actions.rated_for.lock().unwrap().is_empty(), "nothing was rated");
}

#[test]
fn the_slot_is_taken_before_the_service_rates_so_a_service_stuck_in_rate_is_bounded_by_the_core() {
    let rig = Rig::with_slots(1, |_| Plan::Decline);
    let stuck = rig.call("look", &["stuck"], "demo");
    let denied = rig.call("look", &["denied"], "demo");
    let tool = |c: &(String, Vec<String>, String, String, String)| (c.0.clone(), c.1.clone(), c.2.clone(), c.3.clone());
    std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            let (name, params, call, sig) = tool(&stuck);
            let tool = ToolCall { name: &name, params: &params, claim: None, call: &call, call_sig: &sig };
            rig.service.handle(&tool, &AtomicBool::new(false))
        });
        // The first call is inside `rate`, holding the only slot.
        holds("the first call reaches rate", || !rig.service.actions.rated_for.lock().unwrap().is_empty());
        // A call that `rate` would have refused is **busy** now, and nothing was rated for it: before, it was refused.
        let (name, params, call, sig) = tool(&denied);
        let second = ToolCall { name: &name, params: &params, claim: None, call: &call, call_sig: &sig };
        assert!(matches!(rig.service.handle(&second, &AtomicBool::new(false)), Handled::Busy));
        assert_eq!(rig.service.actions.rated_for.lock().unwrap().len(), 1, "nothing was rated for the busy call");
        // The cheap checks are before the slot: a call that is plainly wrong is still refused, not busy.
        let (name, params, call, sig) = tool(&rig.call("look", &["BAD"], "demo"));
        let wrong = ToolCall { name: &name, params: &params, claim: None, call: &call, call_sig: &sig };
        assert!(matches!(rig.service.handle(&wrong, &AtomicBool::new(false)), Handled::Outcome { .. }));
        // Released, the first goes on, and the slot is free again.
        {
            let (open, changed) = &rig.service.actions.gate;
            *open.lock().unwrap() = true;
            changed.notify_all();
        }
        assert!(matches!(first.join().unwrap(), Handled::Outcome { outcome: Outcome::Declined, .. }));
    });
    let again = rig.call("look", &["denied"], "demo");
    let (outcome, line) = rig.handle(&again);
    assert!(matches!(outcome, Outcome::Refused(_)), "{outcome:?} {line}");
}

#[cfg(feature = "service-broker")]
mod broker;

// ---- parameters described by position (for the model only) ------------------------------------------------------------

fn positional() -> ToolSpec {
    ToolSpec {
        action: "rt procs".into(),
        title: "rt procs".into(),
        description: "Rated (worst case): exposure internal, damage none, disruption none. Lists processes.".into(),
        rating: Rating::HARMLESS,
        host_text: false,
        max_params: 2,
        param_max_len: 64,
        param_pattern: None,
        positions: vec![
            ParamSpec { name: "pid".into(), max_len: 10, pattern: Some("^[0-9]+$".into()), narrowable: false },
            ParamSpec { name: "user".into(), max_len: 32, pattern: None, narrowable: false },
        ],
        min_params: 1,
    }
}

#[test]
fn a_tool_without_positions_has_the_listing_it_always_had_and_one_with_has_prefix_items_with_the_names_as_titles() {
    let plain = Demo::new().catalogue()[1].listing_entry();
    assert_eq!(
        plain["inputSchema"]["properties"]["params"],
        serde_json::json!({"type": "array", "maxItems": 2, "items": {"type": "string", "maxLength": 64, "pattern": "^(?:^[a-z]+$)$"}})
    );
    assert_eq!(plain["inputSchema"]["properties"].as_object().unwrap().len(), 2, "params and claim, as before");
    let listed = positional().listing_entry();
    assert_eq!(
        listed["inputSchema"]["properties"]["params"],
        serde_json::json!({
            "type": "array",
            "prefixItems": [
                {"type": "string", "title": "pid", "maxLength": 10, "pattern": "^(?:^[0-9]+$)$"},
                {"type": "string", "title": "user", "maxLength": 32},
            ],
            "items": false,
            "minItems": 1,
            "maxItems": 2,
        })
    );
    // Nothing else about the tool changes: the description is the service's words, the claim and the rest are as before.
    assert_eq!(listed["description"], positional().description);
    assert_eq!(listed["inputSchema"]["required"], serde_json::json!(["params"]));
    assert!(positional().check().is_ok());
}

#[test]
fn every_rule_of_positions_is_checked_when_the_catalogue_is_checked() {
    let position = |name: &str| ParamSpec { name: name.into(), max_len: 8, pattern: None, narrowable: false };
    let with = |change: &dyn Fn(&mut ToolSpec)| {
        let mut tool = positional();
        change(&mut tool);
        tool.check().unwrap_err()
    };
    for (what, error) in [
        (
            "min_params without positions",
            with(&|t| {
                t.positions.clear();
                t.max_params = 2;
            }),
        ),
        ("positions and one pattern for all", with(&|t| t.param_pattern = Some("^a$".into()))),
        ("max_params is not their number", with(&|t| t.max_params = 3)),
        ("min_params above their number", with(&|t| t.min_params = 3)),
        ("a name with a capital", with(&|t| t.positions[0].name = "Pid".into())),
        ("a name that starts with a digit", with(&|t| t.positions[0].name = "1pid".into())),
        ("an empty name", with(&|t| t.positions[0].name = String::new())),
        ("a name of 33 characters", with(&|t| t.positions[0].name = "a".repeat(33))),
        ("a name with a hyphen", with(&|t| t.positions[0].name = "p-id".into())),
        ("a name twice", with(&|t| t.positions[1].name = "pid".into())),
        ("a length of 0", with(&|t| t.positions[0].max_len = 0)),
        ("a length over 512", with(&|t| t.positions[0].max_len = 513)),
        ("a pattern that is not ASCII", with(&|t| t.positions[0].pattern = Some("\u{e9}".into()))),
        ("a pattern over 506", with(&|t| t.positions[0].pattern = Some("a".repeat(507)))),
        ("a pattern the engine refuses", with(&|t| t.positions[0].pattern = Some("(".into()))),
        (
            "more positions than a call has parameters",
            with(&|t| {
                t.positions = (0..65).map(|i| position(&format!("p{i}"))).collect();
                t.max_params = 65;
                t.min_params = 0;
            }),
        ),
    ] {
        assert!(error.starts_with("the tool `rt procs`: "), "{what}: {error}");
    }
    let mut none = positional();
    none.positions.clear();
    none.max_params = 2;
    none.min_params = 0;
    assert!(none.check().is_ok(), "no positions and no minimum is a tool as before");
    // The longest pattern, a position's or the one for all, is listed anchored at the longest `pact` takes.
    let mut longest = positional();
    longest.positions[0].pattern = Some("a".repeat(506));
    assert!(longest.check().is_ok());
    let listed = longest.listing_entry()["inputSchema"]["properties"]["params"]["prefixItems"][0]["pattern"].clone();
    assert_eq!(listed.as_str().map(str::len), Some(512));
    let mut for_all = Demo::new().catalogue()[1].clone();
    for_all.param_pattern = Some("a".repeat(506));
    assert!(for_all.check().is_ok());
    let listed = for_all.listing_entry()["inputSchema"]["properties"]["params"]["items"]["pattern"].clone();
    assert_eq!(listed.as_str().map(str::len), Some(512));
    let mut name_32 = positional();
    name_32.positions[0].name = format!("a{}", "9".repeat(31));
    assert!(name_32.check().is_ok(), "32 characters is the longest");
}

/// A tool with positions passes `pact`'s own reading of the listing with nothing dropped, and its names are in what a client gets.
#[cfg(feature = "pact")]
#[test]
fn a_tool_with_positions_passes_pacts_catalogue_and_the_names_reach_what_the_client_gets() {
    use crate::pact::catalogue::{Catalogue, HOST_TEXT_SENTENCE};
    use crate::pact::transport::Memory;
    use crate::pact::{Service as PactService, Settings as PactSettings};

    let mut marked = positional();
    marked.action = "rt marked".into();
    marked.title = "rt marked".into();
    marked.host_text = true;
    let tools = vec![positional(), marked];
    crate::service::catalogue::check_catalogue(&tools).unwrap();
    let listing =
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {"tools": crate::service::catalogue::listing(&tools)}});
    let transport = Memory::new(move |_, _, _| Ok(listing.clone()));
    let service = PactService { host: "a.example".into(), name: "demo".into(), url: "http://127.0.0.1:1/mcp".into() };
    let (catalogue, log) = Catalogue::build(&[service], &PactSettings::new(120, None), &transport);
    assert!(log.is_empty(), "{log:?}");
    assert_eq!(catalogue.tools.len(), 2, "nothing dropped");
    let tool = catalogue.find("rt_procs").unwrap();
    // What the client gets (`tools/list`): the names as the titles of the positions, the rest as the service said.
    let offered = catalogue.to_mcp();
    let params = &offered.as_array().unwrap().iter().find(|t| t["name"] == "rt_procs").unwrap()["inputSchema"]["properties"]
        ["params"];
    assert_eq!(params["prefixItems"][0]["title"], "pid");
    assert_eq!(params["prefixItems"][1]["title"], "user");
    assert_eq!(
        (params["items"].clone(), params["minItems"].clone(), params["maxItems"].clone()),
        (false.into(), 1.into(), 2.into())
    );
    // pact enforces nothing new: the bounds are the number of positions and the longest of them.
    assert_eq!((tool.bounds.max_items, tool.bounds.item_max_len), (2, 32));
    // The description and pact's sentence are as ever.
    assert_eq!(tool.description, positional().description);
    assert!(!tool.shown_description().ends_with(HOST_TEXT_SENTENCE));
    assert!(catalogue.find("rt_marked").unwrap().shown_description().ends_with(HOST_TEXT_SENTENCE));
}

#[cfg(feature = "service-http")]
mod listener_tls;
