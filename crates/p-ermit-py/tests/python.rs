//! The Python package, loaded by a Python 3.12 or later from the module cargo built: the core of place runs the Python
//! dummy adapter (`dummy_adapter.py`) through every verb, and `traps.py` asks for what must be refused.
//!
//! The interpreter is `python3`, or what `P_ERMIT_PYTHON` names. Without a fitting one the tests print SKIPPED and
//! pass, unless `P_ERMIT_REQUIRE_PYTHON` is set (empty and `0` are not).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use p_lace::adapters::{Adapters, Outcome, Ran};
use p_lace::config::AdapterConfig;
use p_lace::model::{Actor, ResourceDef, Surface};
use p_lace::{Core, MemStore, Policy};
use p_lace_adapter::{Call, read_act, read_reconcile, read_status};
use serde_json::{Value, json};
use tempfile::TempDir;

/// The hang guard of these tests: the ceiling of a wait for an event, and the adapter's time limit, which is not the
/// subject here. No test passes or fails by how long it is.
const HANG_GUARD: Duration = Duration::from_secs(120);

struct Python {
    interpreter: String,
    /// Holds the built module as `p_ermit.abi3.so`, and what a test writes.
    dir: TempDir,
}

impl Python {
    fn new() -> Option<Python> {
        let interpreter = std::env::var("P_ERMIT_PYTHON").unwrap_or_else(|_| "python3".to_owned());
        let fits = Command::new(&interpreter)
            .args(["-c", "import sys; sys.exit(sys.version_info < (3, 12))"])
            .status()
            .is_ok_and(|s| s.success());
        if !fits {
            let required = std::env::var("P_ERMIT_REQUIRE_PYTHON").is_ok_and(|v| !v.is_empty() && v != "0");
            assert!(!required, "{interpreter} is no Python 3.12 or later");
            eprintln!("SKIPPED: {interpreter} is no Python 3.12 or later");
            return None;
        }
        // cargo builds the library before its tests, into the directory this test program lies in; the copy one level up
        // is refreshed by `cargo build` only.
        let deps = std::env::current_exe().unwrap().parent().unwrap().to_owned();
        let built = deps.join(format!("{}p_ermit_py{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX));
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(&built, dir.path().join("p_ermit.abi3.so"))
            .unwrap_or_else(|e| panic!("{}: {e}", built.display()));
        Some(Python { interpreter, dir })
    }

    /// The command that runs a script of this directory with the module on the path.
    fn command(&self, script: &str) -> Vec<String> {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(script);
        vec![
            "/usr/bin/env".to_owned(),
            format!("PYTHONPATH={}", self.dir.path().display()),
            self.interpreter.clone(),
            "-B".to_owned(),
            script.to_str().unwrap().to_owned(),
        ]
    }

    fn state(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The core's runner with the Python dummy adapter, described.
    fn adapters(&self) -> Adapters {
        let config: AdapterConfig = serde_json::from_value(json!({
            "command": self.command("dummy_adapter.py"), "timeout": format!("{}s", HANG_GUARD.as_secs()),
            "state_dir": self.dir.path(),
        }))
        .unwrap();
        let adapters = Adapters::new(&BTreeMap::from([("dummy".to_owned(), config)]), 2, 1, Duration::ZERO);
        adapters.describe_all(HANG_GUARD);
        adapters
    }
}

fn done(ran: Ran) -> Vec<u8> {
    match ran.outcome {
        Outcome::Done(stdout) => stdout,
        other => panic!("{other:?}: {}", ran.stderr),
    }
}

#[test]
fn the_core_runs_the_python_dummy_adapter_through_the_contract() {
    let Some(python) = Python::new() else { return };
    let adapters = python.adapters();
    let described = adapters.described("dummy").unwrap_or_else(|| panic!("{:?}", adapters.known("dummy")));
    let describe = &described.describe;

    let resource: p_lace_adapter::Resource = serde_json::from_value(json!({
        "id": "ws01", "kind": "workstation", "name": "ws01", "labels": {}, "attributes": {},
        "settings": {"label": "bench\u{202e}"},
    }))
    .unwrap();
    let reservation: p_lace_adapter::Reservation = serde_json::from_value(json!({
        "id": "r1", "holder": "alice", "holder_name": "", "holder_mail": "", "purpose": "", "until": null,
        "since": "2027-01-15T08:00:00Z", "shared_with": [], "logins": [],
    }))
    .unwrap();

    std::fs::write(python.state("ws01.in_use"), "").unwrap();
    std::fs::write(python.state("ws01.foreign"), "mallory\u{1b}").unwrap();
    std::fs::write(python.state("ws01.differs"), "seat held by mallory\u{1b}").unwrap();
    let ran = adapters.call(
        "dummy",
        |config| Call::Status {
            config,
            resource: resource.clone(),
            reservations: vec![reservation.clone()],
            applied: None,
        },
        true,
    );
    let status = read_status(&done(ran), describe).unwrap();
    assert!(status.in_use);
    assert_eq!(status.foreign_holder.as_deref(), Some("mallory\\u{1b}"));
    assert_eq!(status.differs.as_deref(), Some("seat held by mallory\\u{1b}"));
    let shown = |name: &str| status.fields.get(name).map(String::as_str);
    assert_eq!(shown("message"), Some("bench\\u{202e}"));
    assert_eq!((shown("count"), shown("since")), (Some("1"), Some("2027-01-15T08:00:00Z")));

    let act = |action: &str, params: Value| {
        adapters.call(
            "dummy",
            |config| Call::Act {
                config,
                resource: resource.clone(),
                reservations: vec![reservation.clone()],
                action: action.to_owned(),
                params,
                caller: serde_json::from_value(json!({"login": "alice", "name": "", "mail": "", "groups": []}))
                    .unwrap(),
            },
            true,
        )
    };
    for (action, params, result, logins) in [
        ("ping", json!({"note": "hi"}), Some("pong hi"), vec![]),
        ("open", json!({}), Some("https://dummy.invalid/open/ws01"), vec![]),
        ("link", json!({}), Some("https://dummy.invalid/link/ws01#not-a-real-token"), vec![]),
        ("reset", json!({}), None, vec![]),
        ("share account", json!({"as": "shared01"}), None, vec!["shared01"]),
    ] {
        let reply = read_act(&done(act(action, params)), describe.action(action).unwrap()).unwrap();
        assert_eq!(reply.result.as_deref(), result, "{action}");
        assert_eq!(reply.reservation_logins, logins, "{action}");
    }
    // The adapter's own second check, behind the core's.
    let Outcome::Refused(why) = act("ping", json!({"note": 7})).outcome else { panic!("not refused") };
    assert!(why.contains("params/note"), "{why}");

    let reconcile = || {
        adapters.call(
            "dummy",
            |config| Call::Reconcile {
                config,
                resource: resource.clone(),
                reservations: Vec::new(),
                applied: Some(vec![reservation.clone()]),
            },
            true,
        )
    };
    read_reconcile(&done(reconcile())).unwrap();
    for (ending, expected) in [
        ("1", Outcome::Refused("the dummy refuses".to_owned())),
        ("2", Outcome::Unreachable("the dummy is away".to_owned())),
    ] {
        std::fs::write(python.state("reconcile.exit"), ending).unwrap();
        assert_eq!(reconcile().outcome, expected);
    }
    // An exception nobody catches: Python's code 1 without a message is a failure.
    std::fs::write(python.state("reconcile.exit"), "3").unwrap();
    let ran = reconcile();
    assert_eq!(ran.outcome, Outcome::Failed("exit code 1 without a message".to_owned()), "{ran:?}");
    assert!(ran.stderr.contains("the dummy fails"), "{ran:?}");
}

#[test]
fn the_binding_resolves_the_choices_the_core_does() {
    let Some(python) = Python::new() else { return };
    let adapters = Arc::new(python.adapters());
    let policy = Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() };
    let core = Core::new(MemStore::default(), policy).with_adapters(adapters.clone());
    let now = Timestamp::from_second(1_800_000_000).unwrap();
    let actor = |login: &str, group: &str| Actor::new(login, &[group], Surface::Web);
    let (alice, boss) = (actor("alice", "users"), actor("boss", "site-admins"));
    let settings = json!({"label": "bench", "accounts": ["shared01"], "sessions": ["main", "second"]});
    // Two places, so that whose reservation an action concerns differs by caller.
    let def: ResourceDef = serde_json::from_value(json!({
        "id": "ws01", "kind": "workstation", "capacity": 2, "reserve_groups": ["users"],
        "capabilities": {"dummy": settings},
    }))
    .unwrap();
    for a in [&alice, &actor("bob", "users"), &boss] {
        core.see(&a.login, "", "", &a.groups, Surface::Web, now).unwrap();
    }
    core.create_resource(&boss, def, now).unwrap();
    let shared = core.reserve(&alice, "ws01", "", None, now).unwrap();
    core.reserve(&boss, "ws01", "", None, now).unwrap();
    core.share(&alice, shared.id, &["bob".to_owned()], now).unwrap();

    // The same register as a call carries it.
    let resource: p_lace_adapter::Resource = serde_json::from_value(json!({
        "id": "ws01", "kind": "workstation", "name": "ws01", "labels": {}, "attributes": {}, "settings": settings,
    }))
    .unwrap();
    let reservations: Vec<p_lace_adapter::Reservation> = [("alice", vec!["bob"]), ("boss", vec![])]
        .map(|(holder, sharees)| {
            let sharees: Vec<Value> = sharees.iter().map(|l| json!({"login": l, "mail": ""})).collect();
            serde_json::from_value(json!({
                "id": holder, "holder": holder, "holder_name": "", "holder_mail": "", "purpose": "", "until": null,
                "since": now, "shared_with": sharees, "logins": [],
            }))
            .unwrap()
        })
        .into();
    for caller in [alice.clone(), actor("bob", "users"), boss.clone(), actor("carol", "site-admins")] {
        let panels = core.panels(&caller, &[core.view("ws01", now).unwrap()], HANG_GUARD).unwrap();
        let offered = &panels[0][0].actions.iter().find(|a| a.name == "start").unwrap().choices;
        assert_eq!(offered.len(), 3);
        for (name, values) in offered {
            for value in ["alice", "bob", "boss", "carol", "shared01", "main", "second", "third"] {
                let mut params = json!({"as": "shared01"});
                params[name] = json!(value);
                // No core in front: what is refused, the binding refused.
                let ran = adapters.call(
                    "dummy",
                    |config| Call::Act {
                        config,
                        resource: resource.clone(),
                        reservations: reservations.clone(),
                        action: "start".to_owned(),
                        params,
                        caller: serde_json::from_value(
                            json!({"login": caller.login, "name": "", "mail": "", "groups": []}),
                        )
                        .unwrap(),
                    },
                    true,
                );
                if values.iter().any(|v| v == value) {
                    done(ran);
                } else {
                    let Outcome::Refused(why) = ran.outcome else { panic!("{} {name}={value} is taken", caller.login) };
                    assert!(why.contains("(choices)"), "{why}");
                }
            }
        }
    }
}

#[test]
fn what_breaks_a_rule_is_refused_and_a_refused_answer_writes_nothing() {
    let Some(python) = Python::new() else { return };
    let command = python.command("traps.py");
    let out = Command::new(&command[0]).args(&command[1..]).arg(python.dir.path()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
}
