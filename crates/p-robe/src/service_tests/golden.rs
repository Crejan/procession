//! Golden tests of the service: every byte that another program, a script or a person depends on, on fixed inputs and a
//! fixed clock, against files in `tests/golden/` (see its README). They are written so that they pass **unchanged** after the
//! service core moves, with only their imports edited: they call the service and the MCP layer through their public shape
//! (`Service::handle`, `Mcp::handle`/`serve`) and look at the bytes that come out.
//!
//! `GOLDEN_UPDATE=1 cargo test ... golden` rewrites the files (and, once, the fixed calls in `tests/golden/fixtures/`): the
//! diff is then the review of a change to a form. Without it a difference fails the test, with both texts.
//!
//! Fixed: the clock (it stands at `FIXED_NOW`; the case of a deadline that passes moves it, once pledge has the request),
//! the calls and their signatures (committed fixtures: the service does not verify the agent's signature in stage 1, pledge
//! does; it composes the request around the bytes it is given), the identifiers, the answer a verb gives (a stand-in runner).
//! What cannot be fixed is said at the place.

use super::*;
use std::fmt::Write as _;

use crate::mcp::{HttpRequest, Mcp, ResponseWriter};
use crate::runner::{RunError, RunOutput};

/// 2026-11-10 (UTC), the second the clock of these tests stands at.
const FIXED_NOW: i64 = 1_794_400_000;

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn updating() -> bool {
    std::env::var("GOLDEN_UPDATE").is_ok_and(|v| v == "1")
}

/// Compares `actual` with `tests/golden/<name>`; with `GOLDEN_UPDATE=1` writes it instead.
fn check(name: &str, actual: &str) {
    let path = golden_dir().join(name);
    if updating() {
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (GOLDEN_UPDATE=1 writes it)", path.display()));
    assert!(
        expected == actual,
        "\n--- the golden file {name} says ---\n{expected}\n--- the code now gives ---\n{actual}\n--- (GOLDEN_UPDATE=1 rewrites the file, and the diff is the review) ---\n"
    );
}

// ---- the fixed calls ----------------------------------------------------------------------------------------

struct Spec {
    name: &'static str,
    action: &'static str,
    params: &'static [&'static str],
    host: &'static str,
    /// Seconds from `FIXED_NOW` to the call's deadline.
    secs: i64,
}

const SPECS: &[Spec] = &[
    Spec { name: "kit", action: "sys kit", params: &[], host: HOST, secs: 30 },
    Spec { name: "procs", action: "rt procs", params: &["max=5"], host: HOST, secs: 30 },
    Spec { name: "kit-short", action: "sys kit", params: &[], host: HOST, secs: 2 },
    Spec { name: "other-host", action: "sys kit", params: &[], host: "elsewhere", secs: 30 },
    Spec { name: "unknown-action", action: "rt jitter", params: &[], host: HOST, secs: 30 },
    Spec { name: "kit-params", action: "sys kit", params: &["x=1"], host: HOST, secs: 30 },
    Spec { name: "past", action: "sys kit", params: &[], host: HOST, secs: -5 },
    Spec { name: "far", action: "sys kit", params: &[], host: HOST, secs: 700 },
    Spec { name: "peak", action: "test peak", params: &[], host: HOST, secs: 30 },
    Spec { name: "echo", action: "test echo", params: &["hello"], host: HOST, secs: 30 },
];

struct Fixture {
    spec: &'static Spec,
    id: String,
    call: String,
    sig: String,
}

/// The committed fixed calls, or (`GOLDEN_UPDATE=1` and none yet) new ones made with a throwaway agent key.
/// A call is `v`, `type`, `id`, `deadline`, `service`, `action`, `params`, signed by a certified agent key for `jan`.
fn fixtures() -> Vec<Fixture> {
    let path = golden_dir().join("fixtures/calls.json");
    if !path.exists() {
        assert!(updating(), "{} is missing (GOLDEN_UPDATE=1 makes it)", path.display());
        let pki = Pki::new();
        let made: Vec<serde_json::Value> = SPECS
            .iter()
            .enumerate()
            .map(|(index, spec)| {
                let id = format!("00000000-0000-4000-8000-{:012}", index + 1);
                let call = Call::compose(&CallContent {
                    id: CallId::parse(&id).unwrap(),
                    deadline: Timestamp::from_unix(FIXED_NOW + spec.secs).unwrap(),
                    service: ServiceId { host: spec.host.into(), name: SERVICE_NAME.into() },
                    action: spec.action.into(),
                    params: spec.params.iter().map(ToString::to_string).collect(),
                    claim: None,
                })
                .unwrap();
                let sig = sign_call(&pki.jan_agent, &call).unwrap();
                serde_json::json!({
                    "name": spec.name,
                    "id": id,
                    "call": base64::engine::general_purpose::STANDARD.encode(call.as_bytes()),
                    "sig": signature_to_base64(&sig),
                })
            })
            .collect();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&made).unwrap() + "\n").unwrap();
    }
    let all: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    SPECS
        .iter()
        .map(|spec| {
            let found =
                all.iter().find(|f| f["name"] == spec.name).unwrap_or_else(|| panic!("no fixture {}", spec.name));
            Fixture {
                spec,
                id: found["id"].as_str().unwrap().into(),
                call: found["call"].as_str().unwrap().into(),
                sig: found["sig"].as_str().unwrap().into(),
            }
        })
        .collect()
}

#[test]
fn the_fixed_calls_are_what_they_say_they_are() {
    // The calls are the agent's bytes: their content is pinned by parsing them, so a change of the call's form is seen here.
    for fixture in fixtures() {
        let bytes = base64::engine::general_purpose::STANDARD.decode(&fixture.call).unwrap();
        let call = Call::parse(bytes).unwrap();
        assert_eq!(call.id().as_str(), fixture.id);
        assert_eq!(call.action(), fixture.spec.action);
        assert_eq!(call.params(), fixture.spec.params);
        assert_eq!(call.deadline().unix(), FIXED_NOW + fixture.spec.secs, "{}", fixture.spec.name);
        assert_eq!((call.service().host.as_str(), call.service().name.as_str()), (fixture.spec.host, SERVICE_NAME));
    }
}

// ---- the stage-1 cases -----------------------------------------------------------------------------------------

/// What a verb prints: fixed, so that the MCP answer is.
const KIT_ANSWER: &str = "{\"type\":\"header\",\"schema_version\":1,\"noun\":\"sys\",\"verb\":\"kit\",\"host\":\"testhost\",\"ts\":\"2026-11-10T00:00:00Z\"}\n{\"type\":\"summary\",\"usable\":true,\"verbs_ready\":3}\n";

fn ok(rc: u8) -> Option<Result<RunOutput, RunError>> {
    Some(Ok(RunOutput { rc, timed_out: false, signal: None, stdout: KIT_ANSWER.into() }))
}

struct Case {
    name: &'static str,
    fixture: &'static str,
    /// The tool's name, if it is not the action's.
    tool: Option<&'static str>,
    /// The call's bytes, if they are not the fixture's.
    call: Option<&'static str>,
    plan: Plan,
    plan_label: &'static str,
    /// What the dispatcher gives, or `None`: nothing may run.
    runner: Option<Result<RunOutput, RunError>>,
    twice: bool,
}

fn case(name: &'static str, fixture: &'static str, plan: Plan, plan_label: &'static str) -> Case {
    Case { name, fixture, tool: None, call: None, plan, plan_label, runner: None, twice: false }
}

fn post(body: &str) -> HttpRequest {
    HttpRequest {
        method: "POST".into(),
        path: "/mcp".into(),
        headers: vec![
            ("Accept".into(), "application/json, text/event-stream".into()),
            ("Content-Type".into(), "application/json".into()),
        ],
        body: body.as_bytes().to_vec(),
    }
}

fn tool_call_body(tool: &str, params: &[&str], call: &str, sig: &str, token: Option<&str>) -> String {
    let mut meta = serde_json::json!({"procession/call": call, "procession/call_sig": sig});
    if let Some(token) = token {
        meta["progressToken"] = serde_json::json!(token);
    }
    serde_json::json!({
        "jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": {"name": tool, "arguments": {"params": params}, "_meta": meta}
    })
    .to_string()
}

fn show_response(response: &crate::mcp::HttpResponse) -> String {
    let mut text = format!("{}", response.status);
    for (name, value) in &response.headers {
        let _ = write!(text, " [{name}: {value}]");
    }
    let _ = write!(text, " {}", String::from_utf8_lossy(&response.body).trim_end());
    text
}

/// One call of the stage-1 flow, end to end: what pledge was sent, what the service logged, what the agent was told.
fn run_case(pki: &Pki, pledge: &FakePledge, fixtures: &[Fixture], clock: &Arc<AtomicI64>, case: Case) -> String {
    let fixture = fixtures.iter().find(|f| f.spec.name == case.fixture).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let used = dir.path().join("used");
    std::fs::create_dir(&used).unwrap();
    let dummy = InProcess {
        audit_file: dir.path().join("audit.log"),
        lock_dir: dir.path().join("locks"),
        user: "probe".into(),
        before: None,
        time: None,
    };
    pledge.set(case.plan.clone());
    pledge.events.lock().unwrap().clear();
    clock.store(FIXED_NOW, Ordering::SeqCst);
    let (mut service, log) = make_service(pki, pledge.link(), &used, dummy, 16, clock);
    service.actions.runner = Box::new(Canned(Mutex::new(case.runner)));
    let mcp = Mcp::new(&service);
    let tool = case.tool.map_or_else(|| fixture.spec.action.replace(' ', "_"), String::from);
    let call = case.call.unwrap_or(&fixture.call);
    let body = tool_call_body(&tool, fixture.spec.params, call, &fixture.sig, None);
    let mut text = format!(
        "== {}\nfixture: {} ({} {:?}, id {})\nplan: {}\n",
        case.name, fixture.spec.name, fixture.spec.action, fixture.spec.params, fixture.id, case.plan_label
    );
    let first = mcp.handle(&post(&body), &AtomicBool::new(false));
    let second = case.twice.then(|| mcp.handle(&post(&body), &AtomicBool::new(false)));
    for bytes in pledge.request_bytes() {
        let _ = writeln!(text, "request: {bytes}");
    }
    text.push_str("log:\n");
    for line in log.lock().unwrap().iter() {
        let _ = writeln!(text, "  {line}");
    }
    let _ = writeln!(text, "mcp: {}", show_response(&first));
    if let Some(second) = second {
        let _ = writeln!(text, "mcp, the same call again: {}", show_response(&second));
    }
    text.push('\n');
    text
}

fn the_cases(pki: &Pki, clock: &Arc<AtomicI64>) -> Vec<Case> {
    // The deadline of `kit-short`, which comes once pledge has the request.
    let hand = clock.clone();
    let comes = Plan::SilentAfterDoing(Arc::new(move || hand.store(FIXED_NOW + 2, Ordering::SeqCst)));
    let automatic = Plan::Approve(pki.automatic.clone());
    let sys = |name, plan: &Plan, label, runner| Case { runner, ..case(name, "kit", plan.clone(), label) };
    let mut cases = vec![
        Case { runner: ok(0), ..case("done-automatic", "kit", automatic.clone(), "approve (automatic key)") },
        Case { runner: ok(0), ..case("done-internal-rating", "procs", automatic.clone(), "approve (automatic key)") },
        case("declined", "kit", Plan::Decline, "decline"),
        case("expired-by-pledge", "kit", Plan::Expire, "expired by pledge"),
        case("expired-at-the-deadline", "kit-short", comes, "no answer, the call has 2 s"),
        case("refused-not-allowed", "kit", Plan::Refuse(PledgeReason::Ceiling), "refuse: ceiling"),
        case("refused-invalid", "kit", Plan::Refuse(PledgeReason::Malformed), "refuse: malformed"),
        case("refused-try-later", "kit", Plan::Refuse(PledgeReason::Limit), "refuse: limit"),
        case(
            "unavailable-service-mismatch",
            "kit",
            Plan::Refuse(PledgeReason::ServiceMismatch),
            "refuse: service-mismatch",
        ),
        case("unavailable-no-route", "kit", Plan::CloseAfterSubmit, "pledge closes the connection"),
        sys("dispatcher-0-with-an-answer", &automatic, "approve (automatic key), dispatcher exit 0", ok(0)),
        sys("failed-dispatcher-70", &automatic, "approve, dispatcher exit 70", ok(70)),
        sys("refused-dispatcher-64", &automatic, "approve, dispatcher exit 64", ok(64)),
        sys("refused-dispatcher-75-busy", &automatic, "approve, dispatcher exit 75", ok(75)),
        sys("expired-dispatcher-76", &automatic, "approve, dispatcher exit 76", ok(76)),
        sys("unavailable-dispatcher-3", &automatic, "approve, dispatcher exit 3", ok(3)),
        sys("unavailable-sudo-refused-1", &automatic, "approve, exit 1 (sudo)", ok(1)),
        sys("failed-unknown-dispatcher-code", &automatic, "approve, exit 2", ok(2)),
        sys(
            "failed-signal",
            &automatic,
            "approve, killed by signal 9",
            Some(Ok(RunOutput { rc: 255, timed_out: false, signal: Some(9), stdout: String::new() })),
        ),
        sys(
            "failed-run-limit",
            &automatic,
            "approve, killed at the run limit",
            Some(Ok(RunOutput { rc: 255, timed_out: true, signal: Some(9), stdout: String::new() })),
        ),
        sys(
            "failed-answer-lost",
            &automatic,
            "approve, the answer is lost",
            Some(Err(RunError::Lost("answer over the limit".into()))),
        ),
        sys(
            "unavailable-not-started",
            &automatic,
            "approve, sudo cannot be started",
            Some(Err(RunError::NotStarted("cannot start sudo: no".into()))),
        ),
        Case { runner: ok(0), twice: true, ..case("call-used-the-second-time", "kit", automatic.clone(), "approve") },
        case("refused-wrong-service", "other-host", Plan::Silent, "(not asked)"),
        case("refused-unknown-action", "unknown-action", Plan::Silent, "(not asked)"),
        case("refused-params-not-accepted", "kit-params", Plan::Silent, "(not asked)"),
        case("refused-deadline-past", "past", Plan::Silent, "(not asked)"),
        case("refused-deadline-too-far", "far", Plan::Silent, "(not asked)"),
        Case {
            tool: Some("rt_procs"),
            ..case("refused-mismatch-of-the-tool-name", "kit", Plan::Silent, "(not asked)")
        },
        Case { call: Some("e30="), ..case("refused-malformed-call", "kit", Plan::Silent, "(not asked)") },
    ];
    if cfg!(feature = "test-verbs") {
        let confirmed = Plan::Approve(pki.confirmed.clone());
        cases.extend([
            Case { runner: ok(0), ..case("done-confirmed", "peak", confirmed.clone(), "approve (confirmed key)") },
            Case {
                runner: ok(0),
                ..case("done-harmless-test-verb", "echo", automatic.clone(), "approve (automatic key)")
            },
            case("refused-automatic-key-at-the-top-of-a-scale", "peak", automatic, "approve with the automatic key"),
            case("declined-at-the-top", "peak", Plan::Decline, "decline"),
        ]);
    }
    cases
}

#[test]
fn golden_the_stage_1_cases_request_log_and_mcp_answer() {
    let pki = Pki::new();
    let pledge = FakePledge::start(&pki.host_pub, Plan::Silent);
    let fixtures = fixtures();
    let mut text = String::new();
    let clock = clock_at(FIXED_NOW);
    for case in the_cases(&pki, &clock) {
        text.push_str(&run_case(&pki, &pledge, &fixtures, &clock, case));
    }
    let name = if cfg!(feature = "test-verbs") { "service-cases.test-verbs.txt" } else { "service-cases.txt" };
    check(name, &text);
}

// ---- the MCP protocol around the calls ---------------------------------------------------------------------------

fn request(method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> HttpRequest {
    HttpRequest {
        method: method.into(),
        path: path.into(),
        headers: headers.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
        body: body.as_bytes().to_vec(),
    }
}

#[test]
fn golden_the_mcp_protocol_answers_and_refusals() {
    let pki = Pki::new();
    let pledge = FakePledge::start(&pki.host_pub, Plan::Silent);
    let dir = tempfile::tempdir().unwrap();
    let dummy = InProcess {
        audit_file: dir.path().join("a"),
        lock_dir: dir.path().join("l"),
        user: "probe".into(),
        before: None,
        time: None,
    };
    let (service, _) = make_service(&pki, pledge.link(), dir.path(), dummy, 16, &clock_at(frozen()));
    let mcp = Mcp::new(&service);
    let json_headers = [("Accept", "application/json, text/event-stream"), ("Content-Type", "application/json")];
    let big = "x".repeat(crate::mcp::BODY_MAX + 1);
    let cases: Vec<(&str, HttpRequest)> = vec![
        (
            "initialize",
            request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#),
        ),
        ("ping", request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#)),
        (
            "unknown method",
            request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#),
        ),
        (
            "a notification",
            request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
        ),
        (
            "a response from the client",
            request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","id":4,"result":{}}"#),
        ),
        ("a string id", request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","id":"a","method":"ping"}"#)),
        (
            "an id that is an object",
            request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#),
        ),
        ("not JSON", request("POST", "/mcp", &json_headers, "not json")),
        ("not an object", request("POST", "/mcp", &json_headers, "[1]")),
        (
            "a repeated key",
            request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","id":1,"id":2,"method":"ping"}"#),
        ),
        (
            "a repeated key in _meta",
            request(
                "POST",
                "/mcp",
                &json_headers,
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"sys_kit","arguments":{"params":[]},"_meta":{"procession/call":"a","procession/call":"b"}}}"#,
            ),
        ),
        ("a body over the limit", request("POST", "/mcp", &json_headers, &big)),
        ("another path", request("POST", "/other", &json_headers, "{}")),
        ("GET", request("GET", "/mcp", &json_headers, "")),
        (
            "an Origin header",
            request(
                "POST",
                "/mcp",
                &[
                    ("Origin", "http://x"),
                    ("Accept", "application/json, text/event-stream"),
                    ("Content-Type", "application/json"),
                ],
                "{}",
            ),
        ),
        (
            "another protocol version",
            request(
                "POST",
                "/mcp",
                &[
                    ("MCP-Protocol-Version", "2024-01-01"),
                    ("Accept", "application/json, text/event-stream"),
                    ("Content-Type", "application/json"),
                ],
                "{}",
            ),
        ),
        (
            "no Accept for the stream",
            request("POST", "/mcp", &[("Accept", "application/json"), ("Content-Type", "application/json")], "{}"),
        ),
        (
            "another content type",
            request(
                "POST",
                "/mcp",
                &[("Accept", "application/json, text/event-stream"), ("Content-Type", "text/plain")],
                "{}",
            ),
        ),
        (
            "tools/call without params",
            request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","id":5,"method":"tools/call"}"#),
        ),
        (
            "tools/call without a name",
            request("POST", "/mcp", &json_headers, r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{}}"#),
        ),
        (
            "tools/call of a tool that is not there",
            request(
                "POST",
                "/mcp",
                &json_headers,
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nothing","arguments":{"params":[]},"_meta":{"procession/call":"a","procession/call_sig":"b"}}}"#,
            ),
        ),
        (
            "tools/call with arguments that are not an object",
            request(
                "POST",
                "/mcp",
                &json_headers,
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"sys_kit","arguments":[]}}"#,
            ),
        ),
        (
            "tools/call with an argument the tool does not have (wait_seconds)",
            request(
                "POST",
                "/mcp",
                &json_headers,
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"sys_kit","arguments":{"params":[],"wait_seconds":30},"_meta":{"procession/call":"a","procession/call_sig":"b"}}}"#,
            ),
        ),
        (
            "tools/call without the call in _meta",
            request(
                "POST",
                "/mcp",
                &json_headers,
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"sys_kit","arguments":{"params":[]}}}"#,
            ),
        ),
        (
            "tools/call with a procession/ key that does not exist",
            request(
                "POST",
                "/mcp",
                &json_headers,
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"sys_kit","arguments":{"params":[]},"_meta":{"procession/call":"a","procession/call_sig":"b","procession/x":"c"}}}"#,
            ),
        ),
        (
            "tools/call with a call that is not base64",
            request(
                "POST",
                "/mcp",
                &json_headers,
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"sys_kit","arguments":{"params":[]},"_meta":{"procession/call":"!!","procession/call_sig":"b"}}}"#,
            ),
        ),
        (
            "tools/call with a signature that is not armoured",
            request(
                "POST",
                "/mcp",
                &json_headers,
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"sys_kit","arguments":{"params":[]},"_meta":{"procession/call":"e30=","procession/call_sig":"b"}}}"#,
            ),
        ),
    ];
    let mut text = String::new();
    for (label, req) in &cases {
        let response = mcp.handle(req, &AtomicBool::new(false));
        let shown = show_response(&response);
        // The size of the oversized body is the limit's; the answer is a status alone.
        let _ = writeln!(text, "{label}: {}", shown.replace(env!("CARGO_PKG_VERSION"), "{{VERSION}}"));
    }
    check("mcp-protocol.txt", &text);
}

#[test]
fn golden_the_tools_listing_with_the_mark_in_meta() {
    let pki = Pki::new();
    let pledge = FakePledge::start(&pki.host_pub, Plan::Silent);
    let dir = tempfile::tempdir().unwrap();
    let dummy = InProcess {
        audit_file: dir.path().join("a"),
        lock_dir: dir.path().join("l"),
        user: "probe".into(),
        before: None,
        time: None,
    };
    let (service, _) = make_service(&pki, pledge.link(), dir.path(), dummy, 16, &clock_at(frozen()));
    let response =
        Mcp::new(&service).handle(&post(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#), &AtomicBool::new(false));
    let value: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let mut text = String::new();
    for tool in value["result"]["tools"].as_array().unwrap() {
        let _ = writeln!(text, "{tool}");
    }
    check(if cfg!(feature = "test-verbs") { "tools-list.test-verbs.txt" } else { "tools-list.txt" }, &text);
}

// ---- the stream: head at acceptance, comments while waiting, the answer last ----------------------------------------

struct Stream {
    parts: Vec<String>,
    /// The keepalive comments written so far: pledge approves once there are enough of them.
    seen: Seen,
}

impl ResponseWriter for Stream {
    fn head(&mut self, status: u16, headers: &[(String, String)]) -> std::io::Result<()> {
        let mut text = format!("head {status}");
        for (name, value) in headers {
            let _ = write!(text, " [{name}: {value}]");
        }
        self.parts.push(text);
        Ok(())
    }

    fn body(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if String::from_utf8_lossy(bytes).contains(": keepalive") {
            self.seen.one_more();
        }
        self.parts.push(format!("body {:?}", String::from_utf8_lossy(bytes)));
        Ok(())
    }
}

#[test]
fn golden_the_stream_of_a_call_that_waits() {
    let pki = Pki::new();
    let seen = Seen::default();
    let pledge = FakePledge::start(&pki.host_pub, Plan::ApproveWhen(seen.clone(), 3, pki.automatic.clone()));
    let fixtures = fixtures();
    let fixture = fixtures.iter().find(|f| f.spec.name == "kit").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let used = dir.path().join("used");
    std::fs::create_dir(&used).unwrap();
    let dummy = InProcess {
        audit_file: dir.path().join("a"),
        lock_dir: dir.path().join("l"),
        user: "probe".into(),
        before: None,
        time: None,
    };
    let (mut service, _) = make_service(&pki, pledge.link(), &used, dummy, 16, &clock_at(FIXED_NOW));
    service.actions.runner = Box::new(Canned(Mutex::new(ok(0))));
    // A comment at every tick of the stream, until pledge has been shown three.
    let mcp = Mcp::new(&service).with_keepalive(Duration::ZERO);
    let mut out = Stream { parts: Vec::new(), seen };
    mcp.serve(
        &post(&tool_call_body("sys_kit", &[], &fixture.call, &fixture.sig, Some("tok"))),
        &AtomicBool::new(false),
        &mut out,
    );
    // **Masked:** how many comments there are depends on how fast the machine is; a run of them is shown as one line
    // with the least number the test may rely on (pledge answers once it has been written).
    let mut text = String::new();
    let mut comments = 0;
    let flush = |text: &mut String, comments: &mut usize| {
        if *comments > 0 {
            let _ = writeln!(
                text,
                "body \": keepalive\\n\\n\" x N (masked: N depends on the speed of the machine; the test requires N >= 3 and prints FEWER THAN 3 otherwise: N is {})",
                if *comments >= 3 { ">= 3" } else { "FEWER THAN 3" }
            );
            *comments = 0;
        }
    };
    for part in &out.parts {
        if part.contains(": keepalive") {
            comments += 1;
            continue;
        }
        flush(&mut text, &mut comments);
        let _ = writeln!(text, "{part}");
    }
    flush(&mut text, &mut comments);
    check("mcp-stream.txt", &text);
}
