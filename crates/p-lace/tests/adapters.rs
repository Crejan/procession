//! The adapter contract (SPEC 7), against the dummy adapter and against fixture adapters written as shell scripts:
//! each verb's input, the exit codes, the time limit and the bounds of the output, `requires` and the parameter schema
//! before `act`, a `secret-url` kept nowhere, the reconciling of a resource with the register, and the pages made from a
//! `describe`.

mod guard;

use std::collections::BTreeMap;
use std::io::{BufRead, Read, Write};
use std::net::IpAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::Extension;
use axum::http::{Request, StatusCode};
use guard::{HANG_GUARD, awaited};
use http_body_util::BodyExt;
use jiff::{SignedDuration, Timestamp};
use p_lace::acts::Reconciled;
use p_lace::adapters::{Adapters, Known, Timer};
use p_lace::config::{AdapterConfig, ServerConfig};
use p_lace::identity::{LocalAccounts, ProxyTrust};
use p_lace::model::{Actor, EventKind, ResourceDef, Surface, SyncRow, SyncState};
use p_lace::server::{AppState, Entrance, router};
use p_lace::sqlite::SqliteStore;
use p_lace::{Code, Core, Error, Policy, Store};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::Notify;
use tower::ServiceExt;

const DUMMY: &str = env!("CARGO_BIN_EXE_place-dummy-adapter");

/// A directory only this account writes to, whatever the umask: the database wants that.
fn private_dir() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

fn t(offset: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + offset).unwrap()
}

fn who(login: &str, groups: &[&str]) -> Actor {
    Actor::new(login, groups, Surface::Web)
}

fn alice() -> Actor {
    who("alice", &["users"])
}

fn bob() -> Actor {
    who("bob", &["users"])
}

fn boss() -> Actor {
    who("boss", &["site-admins"])
}

fn code<T: std::fmt::Debug>(r: p_lace::Result<T>) -> Code {
    match r {
        Err(e) => e.code().unwrap_or_else(|| panic!("not a refusal: {e}")),
        Ok(v) => panic!("expected a refusal, got {v:?}"),
    }
}

fn def(id: &str, capabilities: Value) -> ResourceDef {
    serde_json::from_value(json!({"id": id, "kind": "workstation", "reserve_groups": ["users"],
                                  "capabilities": capabilities}))
    .unwrap()
}

fn adapter(command: &[&str], timeout: &str, extra: Value) -> AdapterConfig {
    let mut o = extra;
    o["command"] = json!(command);
    o["timeout"] = json!(timeout);
    serde_json::from_value(o).unwrap()
}

/// The time of the adapters' limits in these tests: it passes when the test says so (and at the hang guard, so that
/// an adapter that never ends is a failure).
fn held_timer() -> (Timer, Arc<Notify>) {
    let pass = Arc::new(Notify::new());
    let passed = Arc::clone(&pass);
    let timer = Timer::new(move |_| {
        let passed = Arc::clone(&passed);
        Box::pin(async move {
            tokio::select! {
                () = passed.notified() => {}
                () = tokio::time::sleep(HANG_GUARD) => {}
            }
        })
    });
    (timer, pass)
}

/// Named pipes in `w`'s directory, through which a test and the adapter's script wait for each other.
fn pipes(w: &World, names: &[&str]) {
    for name in names {
        assert!(std::process::Command::new("mkfifo").arg(w.path(name)).status().unwrap().success());
    }
}

/// An `act.sh` whose first run says it is running and then waits for the test to let it go.
const HELD_ONCE: &str = "if [ ! -e \"$d/went\" ]; then\ntouch \"$d/went\"\necho > \"$d/running\"\nread x < \"$d/go\"\n\
                         fi\necho '{\"schema_version\":1}'";

/// Waits until the script of [`HELD_ONCE`] runs.
fn running(w: &World) {
    let pipe = w.path("running");
    awaited("the adapter's script runs", move || std::fs::read_to_string(pipe).unwrap());
}

/// Lets the script of [`HELD_ONCE`] end.
fn go(w: &World) {
    let pipe = w.path("go");
    awaited("the adapter's script waits to be let go", move || std::fs::write(pipe, "go\n").unwrap());
}

struct World {
    dir: TempDir,
    core: Core<SqliteStore>,
}

impl World {
    /// A core with the adapters of `config` (described), persons alice, bob and boss seen, and `ws01` with
    /// `capabilities`.
    fn new(dir: TempDir, config: BTreeMap<String, AdapterConfig>, retries: u32, capabilities: Value) -> World {
        World::with_timer(dir, config, retries, capabilities, held_timer().0)
    }

    fn with_timer(
        dir: TempDir,
        config: BTreeMap<String, AdapterConfig>,
        retries: u32,
        capabilities: Value,
        timer: Timer,
    ) -> World {
        let adapters = Adapters::new(&config, 4, retries, Duration::ZERO).with_waits(timer, HANG_GUARD);
        let adapters = Arc::new(adapters);
        adapters.describe_all(HANG_GUARD);
        let store = SqliteStore::open(&dir.path().join("place.db")).unwrap();
        let policy = Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() };
        let core = Core::new(store, policy).with_adapters(adapters);
        for a in [alice(), bob(), boss()] {
            let mail = format!("{}@example.org", a.login);
            core.see(&a.login, "", &mail, &a.groups, Surface::Web, t(0)).unwrap();
        }
        core.create_resource(&boss(), def("ws01", capabilities), t(0)).unwrap();
        World { dir, core }
    }

    fn dummy() -> World {
        World::dummy_with(json!({"label": "bench"}))
    }

    fn dummy_with(settings: Value) -> World {
        World::dummy_retrying(settings, 2)
    }

    fn dummy_retrying(settings: Value, retries: u32) -> World {
        let dir = private_dir();
        let config = adapter(&[DUMMY], "20s", json!({"state_dir": dir.path()}));
        World::new(dir, [("dummy".to_owned(), config)].into(), retries, json!({ "dummy": settings }))
    }

    /// The dummy with accounts and sessions to choose from.
    fn choosing() -> World {
        World::dummy_with(json!({"label": "bench", "accounts": ["shared01"], "sessions": ["main", "second"]}))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The calls the dummy got, as (verb, input).
    fn calls(&self) -> Vec<(String, Value)> {
        std::fs::read_to_string(self.path("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| {
                let (verb, input) = l.split_once(' ').unwrap();
                (verb.to_owned(), serde_json::from_str(input).unwrap())
            })
            .collect()
    }

    fn called(&self, verb: &str) -> Vec<Value> {
        self.calls().into_iter().filter(|(v, _)| v == verb).map(|(_, i)| i).collect()
    }

    /// One round of the rows that are due at `at`.
    fn round(&self, at: Timestamp) -> Vec<Reconciled> {
        self.core.reconciles_due(at).unwrap().iter().map(|r| self.core.reconcile(r, at).unwrap()).collect()
    }

    /// The one row of `ws01`.
    fn row(&self) -> SyncRow {
        let mut rows = self.core.store().transaction(|tx| tx.sync_rows(Some("ws01"))).unwrap();
        assert_eq!(rows.len(), 1);
        rows.remove(0)
    }

    /// The details of the events of `kind` of `ws01`.
    fn recorded(&self, kind: EventKind) -> Vec<String> {
        let history = self.core.history("ws01").unwrap();
        history.into_iter().filter(|e| e.kind == kind).map(|e| e.detail.unwrap_or_default()).collect()
    }

    /// What the dummy reads: `Some` writes the file, `None` removes it.
    fn set(&self, name: &str, value: Option<&str>) {
        match value {
            Some(v) => std::fs::write(self.path(name), v).unwrap(),
            None => std::fs::remove_file(self.path(name)).unwrap(),
        }
    }
}

#[test]
fn every_verb_gets_its_input_as_the_contract_says() {
    let w = World::dummy();
    let described = w.called("describe");
    assert_eq!(described[0]["schema_version"], 1);
    assert_eq!(described[0]["config"]["state_dir"], json!(w.dir.path()));
    // Settings are checked against the adapter's schema.
    let bad = def("ws02", json!({"dummy": {"label": ""}}));
    assert_eq!(code(w.core.create_resource(&boss(), bad, t(0))), Code::Invalid);

    let r = w.core.reserve(&alice(), "ws01", "latency", None, t(1)).unwrap();
    let panel = w.core.panels(&alice(), &[w.core.view("ws01", t(2)).unwrap()], HANG_GUARD).unwrap();
    let panel = &panel[0][0];
    let status = w.called("status").pop().unwrap();
    assert_eq!(status["resource"]["settings"], json!({"label": "bench"}));
    assert_eq!(status["reservations"][0]["holder"], "alice");
    assert_eq!(status["reservations"][0]["holder_mail"], "alice@example.org");
    let shown: Vec<(&str, Option<&str>)> = panel.fields.iter().map(|f| (f.name.as_str(), f.value.as_deref())).collect();
    assert_eq!(shown[1..3], [("message", Some("bench")), ("count", Some("1"))]);
    assert_eq!(panel.in_use, Some(false));

    let acted = w.core.act(&alice(), "ws01", "dummy", "ping", &json!({"note": "hi"}), t(3)).unwrap();
    assert_eq!(acted.result.as_deref(), Some("pong hi"));
    let act = w.called("act").pop().unwrap();
    assert_eq!((&act["action"], &act["params"]), (&json!("ping"), &json!({"note": "hi"})));
    assert_eq!((&act["caller"]["login"], &act["caller"]["groups"]), (&json!("alice"), &json!(["users"])));

    // An account an action names is recorded on the caller's reservation.
    w.core.act(&alice(), "ws01", "dummy", "share account", &json!({"as": "shared01"}), t(4)).unwrap();
    assert_eq!(w.core.reservations("ws01").unwrap()[0].logins, ["shared01"]);

    w.core.hand_over(&alice(), r.id, "bob", t(5)).unwrap();
    // Two changes wait in one row: one call, with the register as it is, and as applied what it held while they waited.
    assert_eq!(w.round(t(6)), [Reconciled::Closed]);
    let sent = w.called("reconcile");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["resource"]["settings"], json!({"label": "bench"}));
    assert_eq!(
        (&sent[0]["reservations"][0]["holder"], &sent[0]["applied"][0]["holder"]),
        (&json!("bob"), &json!("alice"))
    );
    w.core.release(&bob(), r.id, t(7)).unwrap();
    assert_eq!(w.round(t(8)), [Reconciled::Closed]);
    let sent = w.called("reconcile").pop().unwrap();
    assert_eq!((&sent["reservations"], &sent["applied"][0]["holder"]), (&json!([]), &json!("bob")));
    assert_eq!((w.row().state, w.row().applied), (SyncState::InStep, Some(Vec::new())));
}

#[test]
fn requires_and_the_parameter_schema_are_enforced_before_act() {
    let w = World::dummy();
    let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    let none = json!({});
    assert_eq!(code(w.core.act(&bob(), "ws01", "dummy", "ping", &none, t(2))), Code::NotAllowed);
    assert_eq!(code(w.core.act(&alice(), "ws01", "dummy", "reset", &none, t(2))), Code::NotAllowed);
    assert_eq!(code(w.core.act(&alice(), "ws01", "dummy", "ping", &json!({"note": 7}), t(2))), Code::Invalid);
    assert_eq!(code(w.core.act(&alice(), "ws01", "dummy", "ping", &json!({"more": "x"}), t(2))), Code::Invalid);
    assert_eq!(code(w.core.act(&alice(), "ws01", "dummy", "fly", &none, t(2))), Code::UnknownResource);
    assert!(w.called("act").is_empty(), "a refused call reached the adapter");
    // A sharee may what a holder or sharee may, and not what only the holder may.
    w.core.share(&alice(), r.id, &["bob".to_owned()], t(3)).unwrap();
    w.core.act(&bob(), "ws01", "dummy", "ping", &none, t(4)).unwrap();
    assert_eq!(code(w.core.act(&bob(), "ws01", "dummy", "open", &none, t(4))), Code::NotAllowed);
    w.core.act(&boss(), "ws01", "dummy", "reset", &none, t(5)).unwrap();
}

#[test]
fn a_hand_over_clears_the_sharees() {
    let w = World::choosing();
    let carol = || who("carol", &["users"]);
    w.core.see("carol", "", "carol@example.org", &carol().groups, Surface::Web, t(0)).unwrap();
    let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    let share = ["carol".to_owned()];
    w.core.share(&alice(), r.id, &share, t(2)).unwrap();
    let start = |at| w.core.act(&carol(), "ws01", "dummy", "start", &json!({"as": "shared01"}), t(at));
    start(3).unwrap();
    w.core.hand_over(&alice(), r.id, "bob", t(4)).unwrap();
    assert_eq!(code(start(5)), Code::NotAllowed, "the former sharee may nothing of a sharee");
    w.core.share(&bob(), r.id, &share, t(6)).unwrap();
    start(7).unwrap();
}

#[test]
fn a_value_outside_the_registers_choices_is_refused_before_the_adapter_runs() {
    let w = World::choosing();
    let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    w.core.share(&alice(), r.id, &["bob".to_owned()], t(2)).unwrap();
    let start = |who: Actor, params: Value| w.core.act(&who, "ws01", "dummy", "start", &params, t(3));
    for (who, params) in [
        (alice(), json!({"as": "mallory"})),
        // A sharee is not the holder.
        (bob(), json!({"as": "bob"})),
        (alice(), json!({"as": "alice", "session": "third"})),
        (bob(), json!({"as": "alice", "by": "alice"})),
    ] {
        assert_eq!(code(start(who, params.clone())), Code::Invalid, "{params}");
    }
    assert!(w.called("act").is_empty(), "a value that is no choice reached the adapter");
    start(alice(), json!({"as": "alice", "session": "second", "by": "alice"})).unwrap();
    start(bob(), json!({"as": "alice", "by": "bob"})).unwrap();
    // An administrator's action concerns the one reservation there is; with none, there is no holder to choose.
    start(boss(), json!({"as": "alice"})).unwrap();
    w.core.release(&alice(), r.id, t(4)).unwrap();
    assert_eq!(code(w.core.act(&boss(), "ws01", "dummy", "start", &json!({"as": "alice"}), t(5))), Code::Invalid);
    w.core.act(&boss(), "ws01", "dummy", "start", &json!({"as": "shared01"}), t(5)).unwrap();
    assert_eq!(w.called("act").len(), 4);
}

/// The exit code of the dummy handed `input` as an `act`, with no core in front of it.
fn dummy_acts(input: &Value) -> (Option<i32>, String) {
    let mut child = std::process::Command::new(DUMMY)
        .arg("act")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn the_dummy_adapter_resolves_the_choices_the_core_does() {
    let w = World::choosing();
    let carol = || who("carol", &["site-admins"]);
    // Two places, so that whose reservation an action concerns differs by caller.
    let mut two = def("ws02", json!({"dummy": w.core.resource("ws01").unwrap().def.capabilities["dummy"]}));
    two.capacity = 2;
    w.core.create_resource(&boss(), two, t(0)).unwrap();
    let r = w.core.reserve(&alice(), "ws02", "", None, t(1)).unwrap();
    w.core.reserve(&boss(), "ws02", "", None, t(1)).unwrap();
    w.core.share(&alice(), r.id, &["bob".to_owned()], t(2)).unwrap();
    for (caller, holder) in [(alice(), Some("alice")), (bob(), Some("alice")), (boss(), Some("boss")), (carol(), None)]
    {
        let view = w.core.view("ws02", t(3)).unwrap();
        let panels = w.core.panels(&caller, &[view], HANG_GUARD).unwrap();
        let offered = &panels[0][0].actions.iter().find(|a| a.name == "start").unwrap().choices;
        let accounts: Vec<&str> = holder.into_iter().chain(["shared01"]).collect();
        assert_eq!(offered["as"], accounts, "{}", caller.login);
        assert_eq!(
            (&offered["session"], &offered["by"]),
            (&vec!["main".into(), "second".into()], &vec![caller.login.clone()])
        );
        w.core.act(&caller, "ws02", "dummy", "start", &json!({"as": "shared01"}), t(3)).unwrap();
        let sent = w.called("act").pop().unwrap();
        for (name, values) in offered {
            for value in ["alice", "bob", "boss", "carol", "shared01", "main", "second", "third"] {
                let mut input = sent.clone();
                input["params"] = json!({"as": "shared01"});
                input["params"][name] = json!(value);
                let (exit, out) = dummy_acts(&input);
                let offers = values.iter().any(|v| v == value);
                assert_eq!(exit, Some(i32::from(!offers)), "{} {name}={value}: {out}", caller.login);
                assert!(offers || out.contains("(choices)"), "{out}");
            }
        }
    }
}

#[test]
fn a_describe_whose_choices_cannot_be_resolved_is_refused() {
    let read = |name: &str, source: Value| {
        let describe = json!({"schema_version": 1, "capability": "x", "settings": {"type": "object"}, "actions": [
            {"name": "go", "title": "Go", "requires": "holder", "result": "none",
             "params": {"type": "object", "properties": {"as": {"type": "string"}, "n": {"type": "integer"}}},
             "choices": {name: [source]},
             "rating": {"exposure": "internal", "damage": "none", "disruption": "none"}}]});
        p_lace_adapter::read_describe(describe.to_string().as_bytes(), "x").map(drop)
    };
    read("as", json!({"from": "settings", "pointer": "/a~1b/0"})).unwrap();
    for (name, source) in [
        ("n", json!({"from": "holder"})),
        ("who", json!({"from": "holder"})),
        ("as", json!({"from": "anyone"})),
        ("as", json!({"from": "holder", "pointer": "/accounts"})),
        ("as", json!({"from": "settings"})),
        ("as", json!({"from": "settings", "pointer": "accounts"})),
        ("as", json!({"from": "settings", "pointer": "/a~2"})),
    ] {
        assert!(read(name, source.clone()).is_err(), "{name}: {source}");
    }
}

#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl Write for Lines {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A fixture adapter `fixture`: `describe` prints a file, every other verb runs `act.sh`, which a test writes. Every
/// run is under kernel limits of CPU time and file size.
fn fixture(dir: &Path, timeout: &str) -> AdapterConfig {
    let action = |name: &str, result: &str| {
        json!({"name": name, "title": name, "requires": "holder", "params": {"type": "object"}, "result": result,
               "rating": {"exposure": "open", "damage": "none", "disruption": "none"}})
    };
    let describe = json!({"schema_version": 1, "capability": "fixture", "settings": {"type": "object"},
                          "actions": [action("go", "none"), action("link", "secret-url")], "events": ["released"]});
    std::fs::write(dir.join("describe.json"), describe.to_string()).unwrap();
    std::fs::write(
        dir.join("adapter.sh"),
        "ulimit -t 20\nulimit -f 4096\nd=$(dirname \"$0\")\n\
         if [ \"$1\" = describe ]; then cat \"$d/describe.json\"; else . \"$d/act.sh\"; fi\n",
    )
    .unwrap();
    adapter(&["/bin/sh", dir.join("adapter.sh").to_str().unwrap()], timeout, json!({}))
}

#[test]
fn exit_codes_the_time_limit_and_bad_output_end_as_the_contract_says() {
    let dir = private_dir();
    let broken = adapter(&["/bin/sh", "-c", "echo not-json; echo why >&2", "broken"], "20s", json!({}));
    let config = [("fixture".to_owned(), fixture(dir.path(), "60s")), ("broken".to_owned(), broken)].into();
    let (timer, limit) = held_timer();
    let w = World::with_timer(dir, config, 2, json!({"fixture": {}}), timer);
    // A broken `describe`: its actions are gone, the rest runs.
    assert!(matches!(w.core.adapters().known("broken"), Some(Known::Broken { .. })));
    assert!(w.core.adapters().described("fixture").is_some());
    w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    let run = |script: &str| {
        std::fs::write(w.path("act.sh"), script).unwrap();
        match w.core.act(&alice(), "ws01", "fixture", "go", &json!({}), t(2)) {
            Ok(_) => (None, String::new()),
            Err(Error::Adapter { refused, message }) => (Some(refused), message),
            Err(e) => panic!("{e}"),
        }
    };
    let message = r#"{"schema_version":1,"message":"the desk is locked"}"#;
    assert_eq!(run(r#"echo '{"schema_version":1}'"#), (None, String::new()));
    assert_eq!(run(&format!("echo '{message}'; exit 1")), (Some(true), "the desk is locked".to_owned()));
    let (refused, why) = run(&format!("echo '{message}'; exit 2"));
    assert!(refused == Some(false) && why.contains("try again"), "{why}");
    let (refused, why) = run("exit 7");
    assert!(refused == Some(false) && why.contains("exit code 7"), "{why}");
    let (_, why) = run("echo hello");
    assert!(why.contains("answer"), "{why}");
    let (_, why) = run("head -c 3000000 /dev/zero");
    assert!(why.contains("1 MiB"), "{why}");
    // At the time limit the whole process group is killed, a child the script left too. The script and its child hold
    // the pipe `alive` open: it ends when both are gone.
    pipes(&w, &["alive"]);
    let alive = w.path("alive");
    let (refused, why) = std::thread::scope(|s| {
        let act = s.spawn(|| run("exec 3>\"$d/alive\"\nsleep 600 &\necho ready >&3\nsleep 600"));
        let alive = awaited("the script says it runs", move || {
            let mut alive = std::io::BufReader::new(std::fs::File::open(alive).unwrap());
            let mut said = String::new();
            alive.read_line(&mut said).unwrap();
            assert_eq!(said, "ready\n");
            alive
        });
        limit.notify_one();
        let ended = act.join().unwrap();
        awaited("the script's child ends with the script", move || {
            let mut alive = alive;
            alive.read_to_end(&mut Vec::new()).unwrap()
        });
        ended
    });
    assert!(refused == Some(false) && why.contains("time limit"), "{why}");
}

#[test]
fn exit_1_is_a_refusal_only_with_a_message_and_else_a_failure_that_is_retried() {
    let dir = private_dir();
    let config = [("fixture".to_owned(), fixture(dir.path(), "20s"))].into();
    let w = World::new(dir, config, 2, json!({"fixture": {}}));
    let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    let refusal = r#"echo '{"schema_version":1,"message":"the desk is locked"}'; exit 1"#;
    let act = |script: &str| {
        std::fs::write(w.path("act.sh"), script).unwrap();
        let end = match w.core.act(&alice(), "ws01", "fixture", "go", &json!({}), t(2)) {
            Err(e @ Error::Adapter { .. }) => (e.code().unwrap(), e.to_string()),
            other => panic!("{other:?}"),
        };
        let history = w.core.history("ws01").unwrap();
        let recorded = history.iter().rfind(|e| e.kind == EventKind::Acted).unwrap().detail.clone().unwrap();
        (end.0, end.1, recorded)
    };
    // Nothing on standard output (a shell's `set -e`), text that is no answer, an answer without a message.
    for script in ["set -e\nfalse", "echo boom; exit 1", r#"echo '{"schema_version":1}'; exit 1"#] {
        let (code, why, recorded) = act(script);
        assert_eq!(code, Code::AdapterFailed, "{script}: {why}");
        assert!(why.contains("exit code 1 without a message"), "{script}: {why}");
        assert_eq!(recorded, "fixture go: failed", "{script}");
    }
    let (code, why, recorded) = act(refusal);
    assert_eq!((code, recorded.as_str()), (Code::AdapterRefused, "fixture go: refused"), "{why}");
    assert!(why.contains("the desk is locked"), "{why}");

    // A reconcile: tried again as any failure is; with the tries run out `status` is asked, and one that gives no
    // answer leaves the resource differing.
    std::fs::write(w.path("act.sh"), "exit 1").unwrap();
    w.core.release(&alice(), r.id, t(3)).unwrap();
    assert_eq!(w.round(t(4)), [Reconciled::Later]);
    assert_eq!(w.row().error, "failed: exit code 1 without a message");
    let later = t(4) + SignedDuration::from_hours(1);
    assert_eq!(w.round(later), [Reconciled::Differs]);
    assert_eq!(w.row().reason, "status failed: exit code 1 without a message");
    // With a message it is a refusal: `status` is asked from the first try.
    std::fs::write(w.path("act.sh"), refusal).unwrap();
    let r = w.core.reserve(&alice(), "ws01", "", None, later).unwrap();
    w.core.release(&alice(), r.id, later).unwrap();
    assert_eq!(w.round(later), [Reconciled::Differs]);
    assert_eq!((w.row().tries, w.row().error.as_str()), (1, "refused: the desk is locked"));
}

#[test]
fn a_secret_url_goes_to_the_caller_and_nowhere_else() {
    let dir = private_dir();
    let config = [("fixture".to_owned(), fixture(dir.path(), "20s"))].into();
    let w = World::new(dir, config, 2, json!({"fixture": {}}));
    w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    // For the whole test binary: a subscriber of this thread alone misses lines when other tests run beside it.
    let lines = Lines::default();
    let to = lines.clone();
    let subscriber = tracing_subscriber::fmt().with_writer(move || to.clone()).finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    std::fs::write(
        w.path("act.sh"),
        r#"echo 'token-s3cret' >&2; echo '{"schema_version":1,"result":"https://x.invalid/token-s3cret"}'"#,
    )
    .unwrap();
    let acted = w.core.act(&alice(), "ws01", "fixture", "link", &json!({}), t(2)).unwrap();
    assert_eq!(acted.result.as_deref(), Some("https://x.invalid/token-s3cret"));
    assert!(!format!("{acted:?}").contains("s3cret"));
    // A failure of such an action: what the adapter wrote to standard error is not logged either.
    std::fs::write(w.path("act.sh"), "echo 'token-s3cret' >&2; exit 7").unwrap();
    assert!(w.core.act(&alice(), "ws01", "fixture", "link", &json!({}), t(3)).is_err());
    let logged = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
    assert!(logged.contains("exit code 7"), "the log was not captured: {logged}");
    assert!(!logged.contains("s3cret"), "{logged}");
    let history = w.core.history("ws01").unwrap();
    assert_eq!(history.iter().filter(|e| e.kind == EventKind::Acted).count(), 2);
    let rows = w.core.store().transaction(|tx| tx.sync_rows(None)).unwrap();
    assert!(!format!("{history:?}{rows:?}").contains("s3cret"));
}

#[test]
fn a_later_state_replaces_an_earlier_one_that_has_not_gone_through() {
    let w = World::dummy();
    let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(w.round(t(1)), [Reconciled::Closed]);
    w.set("reconcile.exit", Some("2"));
    w.core.release(&alice(), r.id, t(2)).unwrap();
    assert_eq!(w.round(t(2)), [Reconciled::Later]);
    assert_eq!(w.round(t(3)), [], "tried again before its time");
    // Bob takes over while alice's release waits: due at once, with all its tries, and one call makes the register true.
    w.core.reserve(&bob(), "ws01", "", None, t(3)).unwrap();
    w.set("reconcile.exit", None);
    assert_eq!(w.round(t(3)), [Reconciled::Closed]);
    let sent = w.called("reconcile").pop().unwrap();
    assert_eq!((&sent["reservations"][0]["holder"], &sent["applied"][0]["holder"]), (&json!("bob"), &json!("alice")));
    assert_eq!(w.round(t(3) + SignedDuration::from_hours(1)), [], "the release is still waiting");
    assert_eq!(w.called("reconcile").len(), 3);
}

#[test]
fn a_refused_try_whose_target_matches_closes_by_itself() {
    let w = World::dummy();
    w.set("reconcile.exit", Some("1"));
    let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(w.round(t(1)), [Reconciled::Closed]);
    assert_eq!(w.row().state, SyncState::InStep);
    // `status` is asked about the same two states.
    let (call, asked) = (w.called("reconcile").pop().unwrap(), w.called("status").pop().unwrap());
    assert_eq!((&asked["reservations"], &asked["applied"]), (&call["reservations"], &call["applied"]));
    assert_eq!(w.recorded(EventKind::Matches), ["dummy: found by status; refused: the dummy refuses"]);
    // The same when the tries run out, and not before.
    w.set("reconcile.exit", Some("2"));
    w.core.release(&alice(), r.id, t(2)).unwrap();
    assert_eq!(w.round(t(2)), [Reconciled::Later]);
    assert_eq!(w.called("status").len(), 1);
    assert_eq!(w.round(t(2) + SignedDuration::from_hours(1)), [Reconciled::Closed]);
    assert_eq!(w.recorded(EventKind::Matches).len(), 2);
    assert!(w.recorded(EventKind::Differs).is_empty());
}

#[test]
fn a_mismatch_neither_holds_back_nor_is_closed_by_hand() {
    let w = World::dummy_retrying(json!({"label": "bench"}), 5);
    w.set("reconcile.exit", Some("1"));
    w.set("ws01.differs", Some("seat still held by mallory"));
    let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(w.round(t(1)), [Reconciled::Differs]);
    let row = w.row();
    assert_eq!((row.state, row.reason.as_str()), (SyncState::Differs, "seat still held by mallory"));
    assert_eq!(row.next_at, t(301));
    // Nobody closes it by hand: an administrator has it tried, and it stays while the target differs.
    assert_eq!(code(w.core.try_now(&alice(), "ws01", "dummy", t(2))), Code::NotAllowed);
    w.core.try_now(&boss(), "ws01", "dummy", t(2)).unwrap();
    assert_eq!(w.round(t(2)), [Reconciled::Differs]);
    // Every later try asks `status` again and waits the longest delay, whatever tries a refusal had left.
    w.set("reconcile.exit", Some("2"));
    assert_eq!(w.round(t(302)), [Reconciled::Differs]);
    assert_eq!(w.row().next_at, t(602));
    assert_eq!(
        w.recorded(EventKind::Differs),
        ["dummy: seat still held by mallory; refused: the dummy refuses"],
        "once per mismatch"
    );
    // It holds nothing back: a change is made, tried at once with the delays from the first, and the adapter ends it.
    w.core.release(&alice(), r.id, t(303)).unwrap();
    assert_eq!(w.round(t(303)), [Reconciled::Later]);
    assert_eq!((w.row().state, w.row().next_at), (SyncState::Differs, t(308)));
    w.core.reserve(&bob(), "ws01", "", None, t(304)).unwrap();
    w.set("reconcile.exit", None);
    assert_eq!(w.round(t(304)), [Reconciled::Closed]);
    assert_eq!(w.called("reconcile").pop().unwrap()["reservations"][0]["holder"], "bob");
    assert_eq!(w.row().state, SyncState::InStep);
    assert_eq!(w.recorded(EventKind::Matches), ["dummy: by the adapter"]);
    assert_eq!(code(w.core.try_now(&boss(), "ws01", "dummy", t(305))), Code::Invalid);
}

#[test]
fn a_change_the_adapter_did_not_ask_for_moves_applied_without_a_call() {
    let dir = private_dir();
    // The fixture asks for `released` only.
    let config = [("fixture".to_owned(), fixture(dir.path(), "20s"))].into();
    let w = World::new(dir, config, 2, json!({"fixture": {}}));
    std::fs::write(w.path("act.sh"), r#"echo '{"schema_version":1,"result":null,"reservation_logins":["shared01"]}'"#)
        .unwrap();
    let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    w.core.share(&alice(), r.id, &["bob".to_owned()], t(2)).unwrap();
    // An account an action records is part of what a later call must know of.
    w.core.act(&alice(), "ws01", "fixture", "go", &json!({}), t(3)).unwrap();
    assert!(w.core.reconciles_due(t(4)).unwrap().is_empty());
    let applied = w.row().applied.unwrap();
    assert_eq!(
        (applied[0].shared_with[0].login.as_str(), applied[0].logins.as_slice()),
        ("bob", &["shared01".to_owned()][..])
    );
    // One made while a call runs is in `applied` when the call has ended well.
    pipes(&w, &["running", "go"]);
    std::fs::write(w.path("act.sh"), HELD_ONCE).unwrap();
    w.core.release(&alice(), r.id, t(5)).unwrap();
    std::thread::scope(|s| {
        let round = s.spawn(|| w.round(t(5)));
        running(&w);
        let reserved = w.core.reserve(&bob(), "ws01", "", None, t(6));
        go(&w);
        reserved.unwrap();
        assert_eq!(round.join().unwrap(), [Reconciled::Closed]);
    });
    assert_eq!(w.row().state, SyncState::InStep);
    assert_eq!(w.row().applied.unwrap()[0].holder, "bob");
}

/// Whom the row's `applied` names as holder.
fn applied_holders(w: &World) -> Vec<String> {
    w.row().applied.unwrap().into_iter().map(|r| r.holder).collect()
}

#[test]
fn applied_names_whatever_the_register_held_open_since_the_adapter_was_in_step() {
    let dir = private_dir();
    // The fixture asks for `released` only: no change that opens a reservation or moves it is one it asks for.
    let config = [("fixture".to_owned(), fixture(dir.path(), "20s"))].into();
    let w = World::new(dir, config, 5, json!({"fixture": {}}));
    std::fs::write(w.path("act.sh"), "exit 2").unwrap();
    let a = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    w.core.release(&alice(), a.id, t(2)).unwrap();
    assert_eq!(w.round(t(2)), [Reconciled::Later]);
    // One comes, is handed over and goes while that release waits. A hand-over keeps the identifier.
    let b = w.core.reserve(&bob(), "ws01", "", None, t(3)).unwrap();
    w.core.hand_over(&bob(), b.id, "alice", t(4)).unwrap();
    w.core.release(&alice(), b.id, t(5)).unwrap();
    assert_eq!(applied_holders(&w), ["alice", "bob", "alice"]);
    // A try that ends well leaves what it sent and what came while it ran, made and ended included.
    pipes(&w, &["running", "go"]);
    std::fs::write(w.path("act.sh"), HELD_ONCE).unwrap();
    std::thread::scope(|s| {
        let round = s.spawn(|| w.round(t(5)));
        running(&w);
        let came = w.core.reserve(&bob(), "ws01", "", None, t(6)).and_then(|r| w.core.release(&bob(), r.id, t(7)));
        go(&w);
        came.unwrap();
        assert_eq!(round.join().unwrap(), [Reconciled::Closed]);
    });
    assert_eq!((w.row().state, applied_holders(&w)), (SyncState::Pending, vec!["bob".to_owned()]));
    assert_eq!(w.round(t(7)), [Reconciled::Closed]);
    assert_eq!((w.row().state, applied_holders(&w)), (SyncState::InStep, Vec::new()));
}

#[test]
fn a_new_row_starts_in_step_with_the_register_before_its_change() {
    let dir = private_dir();
    let config = [("dummy".to_owned(), adapter(&[DUMMY], "20s", json!({"state_dir": dir.path()})))].into();
    let w = World::new(dir, config, 2, json!({}));
    let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    // The capability is added to a resource that is held: the first change it sees ends that holder.
    w.core.edit_resource(&boss(), def("ws01", json!({"dummy": {"label": "bench"}})), t(2)).unwrap();
    w.core.release(&alice(), r.id, t(3)).unwrap();
    assert_eq!(w.round(t(3)), [Reconciled::Closed]);
    let sent = w.called("reconcile").pop().unwrap();
    assert_eq!((&sent["reservations"], &sent["applied"][0]["holder"]), (&json!([]), &json!("alice")));
}

struct Nobody;
impl LocalAccounts for Nobody {
    fn login(&self, _uid: u32) -> Option<String> {
        None
    }
    fn groups(&self, _l: &str, _g: u32) -> Result<Vec<String>, std::io::Error> {
        Ok(Vec::new())
    }
}

async fn send(
    state: &Arc<AppState<SqliteStore>>,
    login: &str,
    groups: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, String) {
    let mut b =
        Request::builder().method(method).uri(path).header("Remote-User", login).header("Remote-Groups", groups);
    if body.is_some() {
        b = b.header("Content-Type", "application/json");
    }
    let request = b.body(Body::from(body.map(|v| v.to_string()).unwrap_or_default())).unwrap();
    let peer = Extension(Entrance::Tcp("127.0.0.1".parse::<IpAddr>().unwrap()));
    let response = router(Arc::clone(state)).layer(peer).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pages_and_the_api_offer_what_a_describe_declares() {
    let w = tokio::task::spawn_blocking(World::dummy).await.unwrap();
    std::fs::write(w.path("ws01.foreign"), "mallory").unwrap();
    let World { dir: _dir, core } = w;
    let state = Arc::new(AppState::new(
        core,
        ProxyTrust::new(&ServerConfig::default()).unwrap(),
        Box::new(Nobody),
        Box::new(|| t(10)),
    ));
    let api = "/api/v1/resources/ws01";
    // Nobody holds it and its settings name no account: a required parameter has no choice, and the action no button.
    let (_, free) = send(&state, "boss", "site-admins", "GET", "/resources/ws01", None).await;
    assert!(free.contains("Start: there is nothing to choose for as."), "{free}");
    assert!(!free.contains("actions/dummy/start"), "{free}");
    let (status, body) = send(&state, "alice", "users", "POST", &format!("{api}/reservations"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (_, page) = send(&state, "alice", "users", "GET", "/resources/ws01", None).await;
    for expected in [
        "<dt>Reservations</dt><dd>1</dd>",
        "Drift: mallory holds it",
        &format!("hx-post=\"{api}/actions/dummy/share%20account\""),
        "<option value=\"&#34;shared01&#34;\">shared01</option>",
        "<select name=\"as\" data-type=\"json\" required><option value=\"&#34;alice&#34;\">alice</option></select>",
        "hx-confirm=\"Make a new link?\"",
        "Not yet in step since",
        "<pre id=\"secret\">",
    ] {
        assert!(page.contains(expected), "{expected} is not on the page:\n{page}");
    }
    assert!(!page.contains("actions/dummy/reset"), "an action of administrators is offered to a holder");
    assert!(!page.contains("name=\"session\""), "a parameter without a choice has an input:\n{page}");

    // The form's address and body are what the API takes.
    let path = format!("{api}/actions/dummy/share%20account");
    let (status, body) = send(&state, "alice", "users", "POST", &path, Some(json!({"as": "shared02"}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = send(&state, "alice", "users", "GET", "/api/v1/resources?state=drift", None).await;
    assert!(body.contains("\"foreign_holder\":\"mallory\""), "{body}");
    let (_, admin) = send(&state, "boss", "site-admins", "GET", "/admin", None).await;
    assert!(admin.contains("drift: mallory holds it"), "{admin}");

    // A resource that differs: on its page, in the list's filter, among what an administrator looks at.
    std::fs::write(_dir.path().join("reconcile.exit"), "1").unwrap();
    std::fs::write(_dir.path().join("ws01.differs"), "<seat> held").unwrap();
    let st = Arc::clone(&state);
    tokio::task::spawn_blocking(move || {
        for row in st.core.reconciles_due(t(10)).unwrap() {
            st.core.reconcile(&row, t(10)).unwrap();
        }
    })
    .await
    .unwrap();
    let retry = format!("{api}/adapters/dummy/retry");
    let (_, page) = send(&state, "boss", "site-admins", "GET", "/resources/ws01", None).await;
    for expected in
        ["Differs from the register since", "&#60;seat&#62; held", "Try now", &format!("hx-post=\"{retry}\"")]
    {
        assert!(page.contains(expected), "{expected} is not on the page:\n{page}");
    }
    let (_, page) = send(&state, "alice", "users", "GET", "/resources/ws01", None).await;
    assert!(page.contains("Differs from the register since") && !page.contains("Try now"), "{page}");
    let (_, body) = send(&state, "alice", "users", "GET", "/api/v1/resources?state=differs", None).await;
    assert!(body.contains("\"state\":\"differs\""), "{body}");
    let (_, admin) = send(&state, "boss", "site-admins", "GET", "/admin", None).await;
    assert!(admin.contains("differs from the register: &#60;seat&#62; held"), "{admin}");
    let (status, body) = send(&state, "alice", "users", "POST", &retry, Some(json!({}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = send(&state, "boss", "site-admins", "POST", &retry, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retired_resource_that_differs_is_listed() {
    let w = tokio::task::spawn_blocking(|| {
        let w = World::dummy();
        w.set("reconcile.exit", Some("1"));
        w.set("ws01.differs", Some("seat still held"));
        let r = w.core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
        w.core.set_retired(&boss(), "ws01", true, t(2)).unwrap();
        // Its last holder goes: nobody holds it any more.
        w.core.release(&alice(), r.id, t(3)).unwrap();
        assert_eq!(w.round(t(3)), [Reconciled::Differs]);
        w
    })
    .await
    .unwrap();
    let World { dir: _dir, core } = w;
    let state = Arc::new(AppState::new(
        core,
        ProxyTrust::new(&ServerConfig::default()).unwrap(),
        Box::new(Nobody),
        Box::new(|| t(10)),
    ));
    let (_, body) = send(&state, "bob", "users", "GET", "/api/v1/resources?state=differs", None).await;
    assert!(body.contains("\"id\":\"ws01\""), "{body}");
    let (_, body) = send(&state, "bob", "users", "GET", "/api/v1/resources", None).await;
    assert!(!body.contains("\"id\":\"ws01\""), "retired ones stay hidden otherwise: {body}");
    let (_, admin) = send(&state, "boss", "site-admins", "GET", "/admin", None).await;
    assert!(admin.contains("differs from the register: seat still held"), "{admin}");
}
