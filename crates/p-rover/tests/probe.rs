//! The probe frame: refusal without `--arm`, limits, guards. Nothing here
//! runs cyclictest or writes outside its temp dirs.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use common::{Host, fixtures, golden};
use p_rover::Env;
use p_rover::config::JitterConfig;
use p_rover::probe::jitter::{self, Args};
use serde_json::Value;

/// Every file under `dir` with its content, to show that nothing changed.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                out.insert(p.clone(), Vec::new());
                stack.push(p);
            } else {
                out.insert(p.clone(), fs::read(&p).unwrap_or_default());
            }
        }
    }
    out
}

fn limits() -> JitterConfig {
    JitterConfig {
        max_duration: Some("5m".into()),
        priority: Some(80),
        interval_us: Some(1000),
        threshold_us: Some(100),
    }
}

/// host1 with the RT threads on the isolated CPUs removed, an empty PCI bus
/// and every probe key set: no guard but the lock has anything to find.
fn quiet_host() -> (Host, tempfile::TempDir) {
    let host = Host::new("host1");
    for pid in ["10", "11"] {
        fs::remove_dir_all(host.path("proc").join(pid)).unwrap();
    }
    fs::create_dir_all(host.path("sys/bus/pci/devices")).unwrap();
    (host, tempfile::tempdir().unwrap())
}

fn env(host: &Host, ledger: &Path) -> Env {
    let mut env = host.env(|_| {});
    env.config.probe.jitter = limits();
    env.config.probe.ledger_dir = ledger.to_path_buf();
    env.config.probe.guard_processes = vec!["^seat-holder$".into()];
    env.config.probe.guard_paths = vec![PathBuf::from("/nonexistent/p-rover-seat")];
    env
}

fn guard<'a>(report: &'a p_rover::Report, name: &str) -> &'a Value {
    report.values.iter().find(|v| v["type"] == "guard" && v["guard"] == name).unwrap_or_else(|| panic!("guard {name}"))
}

fn reasons(report: &p_rover::Report) -> Vec<String> {
    let r = report.values.iter().find(|v| v["type"] == "refusal").expect("refusal record");
    serde_json::from_value(r["reasons"].clone()).unwrap()
}

#[test]
fn a_probe_refuses_before_it_touches_anything_when_a_guard_matches() {
    let host = Host::new("host1");
    fs::create_dir_all(host.path("sys/bus/pci/devices")).unwrap();
    let ledger = tempfile::tempdir().unwrap();
    let env = env(&host, ledger.path());
    let before = snapshot(host.dir.path());
    let report = jitter::run(&env, &Args { arm: true, duration: Duration::from_secs(10) }).unwrap();
    assert_eq!(report.exit_code(), 4);
    let rt = guard(&report, "rt-threads");
    assert_eq!(rt["refuses"], true);
    assert!(rt["matched"].to_string().contains("tid 11 (pinned) rr 20"), "{rt}");
    assert!(reasons(&report).contains(&"guard rt-threads".to_string()));
    assert_eq!(snapshot(host.dir.path()), before);
    assert!(fs::read_dir(ledger.path()).unwrap().next().is_none(), "no ledger written");
}

#[test]
fn the_result_lists_what_each_guard_checked_also_when_nothing_matched() {
    let (host, ledger) = quiet_host();
    let report =
        jitter::run(&env(&host, ledger.path()), &Args { arm: true, duration: Duration::from_secs(10) }).unwrap();
    golden("probe-jitter", &report);
    for name in ["isolation", "rt-threads", "fieldbus-master", "site"] {
        let g = guard(&report, name);
        assert!(!g["checked"].as_array().unwrap().is_empty(), "{g}");
        assert_eq!(
            (&g["matched"], &g["unreadable"], &g["refuses"]),
            (&Value::Array(vec![]), &Value::Array(vec![]), &Value::Bool(false)),
            "{g}"
        );
    }
    // Until the ledger exists the lock cannot be taken, so an armed probe still refuses.
    assert_eq!(guard(&report, "lock")["refuses"], true);
    assert_eq!(reasons(&report), ["guard lock"]);
    assert_eq!(report.exit_code(), 4);
}

#[test]
fn a_probe_refuses_arguments_outside_the_configured_limits() {
    let (host, ledger) = quiet_host();
    let mut env = env(&host, ledger.path());
    let over = jitter::run(&env, &Args { arm: true, duration: Duration::from_secs(301) }).unwrap();
    assert!(reasons(&over).contains(&"--duration 5m 1s exceeds max_duration 5m".to_string()), "{:?}", reasons(&over));
    assert!(!over.values.iter().any(|v| v["type"] == "jitter_plan"));
    // Without explicit limits a probe refuses: the defaults of the observe subcommands do not apply.
    env.config.probe.jitter = JitterConfig { priority: Some(80), ..JitterConfig::default() };
    let unset = jitter::run(&env, &Args { arm: true, duration: Duration::from_secs(10) }).unwrap();
    let r = reasons(&unset);
    for key in ["max_duration", "interval_us", "threshold_us"] {
        assert!(r.contains(&format!("[probe.jitter] {key} is not set")), "{r:?}");
    }
    assert_eq!(unset.exit_code(), 4);
}

#[test]
fn without_arm_a_probe_changes_nothing() {
    let (host, ledger) = quiet_host();
    let cfg = ledger.path().join("p-rover.toml");
    fs::write(
        &cfg,
        format!(
            "[probe]\nledger_dir = {:?}\n[probe.jitter]\nmax_duration = \"5m\"\npriority = 80\ninterval_us = 1000\nthreshold_us = 100\n",
            ledger.path().join("ledgers")
        ),
    )
    .unwrap();
    fs::set_permissions(&cfg, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    let before = (snapshot(host.dir.path()), snapshot(ledger.path()));
    let out = Command::new(env!("CARGO_BIN_EXE_prover"))
        .args(["--proc-root", host.path("proc").to_str().unwrap()])
        .args(["--sys-root", host.path("sys").to_str().unwrap()])
        .args(["--etc-root", host.path("etc").to_str().unwrap()])
        .args(["--config", cfg.to_str().unwrap()])
        .args(["--format", "json", "probe", "jitter", "--duration", "10s"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4), "{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["mode"], "probe");
    let refusal = v["records"].as_array().unwrap().iter().find(|r| r["type"] == "refusal").unwrap();
    assert!(refusal["reasons"].as_array().unwrap().contains(&Value::from("missing --arm")), "{refusal}");
    assert_eq!((snapshot(host.dir.path()), snapshot(ledger.path())), before);
}

#[test]
fn cyclictest_histogram_summary_is_read_per_thread() {
    let text = fs::read_to_string(fixtures().join("cyclictest/histogram.txt")).unwrap();
    let t = jitter::parse_histogram(&text).unwrap();
    assert_eq!(t.len(), 2);
    assert_eq!((t[0].min_us, t[0].avg_us, t[0].max_us, t[0].at_or_over_threshold), (1, 2, 137, 4));
    assert_eq!((t[1].samples, t[1].max_us, t[1].at_or_over_threshold), (59_999, 6, 0));
    assert!(jitter::parse_histogram(&text.replace("# Max Latencies: 00137 00006", "# Max Latencies: 00137")).is_err());
}
