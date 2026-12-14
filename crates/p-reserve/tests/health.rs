//! `preserve health` as a process: the ledger file in, the exit code and the
//! report out. Time is fixed with `--now`.
//!
//! The tests of a pair's health are Linux's: there a pair's target is a `[[target]]` of the configuration and the
//! limits are the configuration's. On a Mac the target is the site's, `preserve health` asks pledge for the site's
//! limits at the end of every run, and a process of this test would ask the person's own pledge; its form is tested
//! in `health.rs` (`on_a_mac_...`), with a stand-in for pledge. What does not get that far runs on both, and
//! names its configuration, so that it does not read the person's own.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const HOUR: u64 = 3600;
const START: u64 = 1_700_000_000;

/// Files and directories of a test get their modes explicitly, never from the umask.
fn put(path: impl AsRef<std::path::Path>, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    fs::write(path.as_ref(), bytes)?;
    fs::set_permissions(path.as_ref(), fs::Permissions::from_mode(0o644))
}

/// A configuration that says nothing, in `dir`: the run reads it and not the person's.
fn empty_config(dir: &Path) -> PathBuf {
    let path = dir.join("empty.toml");
    put(&path, "").unwrap();
    path
}

fn health(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_preserve")).arg("health").args(args).output().unwrap()
}

fn run_at(ledger: &Path, hours: u64, extra: &[&str]) -> Output {
    let now = (START + hours * HOUR).to_string();
    let mut args = vec!["--ledger", ledger.to_str().unwrap(), "--now", &now];
    args.extend_from_slice(extra);
    health(&args)
}

#[test]
fn an_unreadable_or_corrupt_ledger_exits_3_never_reads_as_healthy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.prom");
    put(&path, "preserve_backup_last_added_bytes{source=\"a\"} 1\n").unwrap();
    let config = empty_config(dir.path());
    let out = run_at(&path, 0, &["--config", config.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("line 1"));
    let out = health(&["--config", dir.path().join("absent.toml").to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(3));
}

#[test]
fn bad_usage_exits_4() {
    for args in [&["--format", "xml"][..], &["--bogus"], &["--now", "yesterday"], &["--ledger"]] {
        assert_eq!(health(args).status.code(), Some(4), "{args:?}");
    }
}

#[test]
fn the_catalog_marks_health_as_implemented_and_forget_is_not_a_verb() {
    let out = Command::new(env!("CARGO_BIN_EXE_preserve")).args(["catalog", "--format", "json"]).output().unwrap();
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let verbs = json["verbs"].as_array().unwrap();
    let find = |name: &str| verbs.iter().find(|v| v["name"] == name);
    assert_eq!(find("health").unwrap()["implemented"], true);
    assert_eq!(find("status").unwrap()["implemented"], false);
    assert!(find("prune").is_some() && find("check").is_some() && find("verify").is_some());
    assert!(find("run").is_some() && find("reprovision").is_some());
    for gone in ["forget", "unlock", "mount", "unmount"] {
        assert!(find(gone).is_none(), "{gone}");
    }
}

#[test]
fn a_ledger_with_a_control_character_or_bidi_mark_in_a_name_is_refused_with_the_line_and_never_printed() {
    let dir = tempfile::tempdir().unwrap();
    let config = empty_config(dir.path());
    for bad in ["a\u{85}b", "a\u{9b}b", "a\u{202e}b", "a\x1bb"] {
        let path = dir.path().join("ledger.prom");
        put(&path, format!("preserve_backup_last_added_bytes{{source=\"{bad}\",target=\"t\"}} 1\n")).unwrap();
        for format in ["text", "json"] {
            let out = run_at(&path, 0, &["--config", config.to_str().unwrap(), "--format", format]);
            assert_eq!(out.status.code(), Some(3), "{bad:?}");
            let all = [out.stdout.clone(), out.stderr.clone()].concat();
            let text = String::from_utf8_lossy(&all);
            assert!(text.contains("line 1"), "{text}");
            assert!(!text.chars().any(|c| (c.is_control() && c != '\n') || p_ermit::text::is_bidi_mark(c)), "{text:?}");
            assert!(!text.contains('b') || !text.contains("a\u{202e}"), "{text:?}");
        }
    }
}

/// A pair's health as Linux judges it.
#[cfg(not(target_os = "macos"))]
mod linux {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use p_reserve_core::textfile::{DEFAULT_PREFIX, Textfile};
    use p_reserve_core::{Ledger, Outcome, Pair, Run};

    use super::{HOUR, START, run_at};

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn write_ledger(dir: &Path, build: impl FnOnce(&mut Ledger)) -> std::path::PathBuf {
        let mut ledger = Ledger::default();
        build(&mut ledger);
        let path = dir.join("ledger.prom");
        Textfile::new(&path, DEFAULT_PREFIX).unwrap().save(&ledger).unwrap();
        path
    }

    /// A configuration file with an explicit mode: the umask of whoever runs the tests must not matter.
    fn write_config(path: &Path, text: &str) {
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn a_fresh_clean_pair_exits_0() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = write_ledger(dir.path(), |l| l.record(Pair::new("home", "offsite"), Run::stored(1, 0), at(START)));
        let out = run_at(&ledger, 1, &[]);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("ok\n"));
    }

    #[test]
    fn an_incomplete_snapshot_exits_1_and_says_how_many_files() {
        let dir = tempfile::tempdir().unwrap();
        let ledger =
            write_ledger(dir.path(), |l| l.record(Pair::new("home", "offsite"), Run::stored(1, 12), at(START)));
        let out = run_at(&ledger, 1, &[]);
        assert_eq!(out.status.code(), Some(1));
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.starts_with("warning\n") && text.contains("12 files could not be read"), "{text}");
    }

    #[test]
    fn a_stale_pair_exits_2_and_json_carries_the_schema_version_and_the_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = write_ledger(dir.path(), |l| {
            l.record(Pair::new("home", "offsite"), Run::stored(1, 0), at(START));
            l.record(Pair::new("home", "offsite"), Run::ended(Outcome::Failed), at(START + 10 * HOUR));
        });
        let out = run_at(&ledger, 100, &["--format", "json"]);
        assert_eq!(out.status.code(), Some(2));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["schema_version"], 1);
        assert_eq!(json["type"], "health");
        assert_eq!(json["level"], "critical");
        assert_eq!(json["exit_code"], 2);
        assert_eq!(json["pairs"][0]["freshness"], "stale");
        assert_eq!(json["pairs"][0]["last_outcome"], "failed");
    }

    #[test]
    fn a_declared_pair_without_a_record_is_critical_and_without_a_ledger_file_too() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("p-reserve.toml");
        write_config(&config, "[[pair]]\nsource = \"home\"\ntarget = \"offsite\"\n");
        let missing = dir.path().join("none.prom");
        let out = run_at(&missing, 0, &["--config", config.to_str().unwrap()]);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
    }

    #[test]
    fn a_pair_name_that_is_an_address_or_a_home_path_is_refused_before_it_could_reach_the_ledger() {
        let dir = tempfile::tempdir().unwrap();
        for source in ["alice@host", "/home/alice/docs", "sftp://u:pw@h/p"] {
            let config = dir.path().join("p-reserve.toml");
            write_config(&config, &format!("[[pair]]\nsource = \"{source}\"\ntarget = \"offsite\"\n"));
            let out = run_at(&dir.path().join("none.prom"), 0, &["--config", config.to_str().unwrap()]);
            assert_eq!(out.status.code(), Some(3), "{source}");
            assert!(String::from_utf8_lossy(&out.stderr).contains("[a-z0-9][a-z0-9._-]{0,63}"), "{source}");
        }
    }

    #[test]
    fn a_pair_judged_by_its_own_limits_through_the_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = write_ledger(dir.path(), |l| {
            l.record(Pair::new("daily", "x"), Run::stored(1, 0), at(START));
            l.record(Pair::new("weekly", "x"), Run::stored(1, 0), at(START));
        });
        let config = dir.path().join("p-reserve.toml");
        write_config(
            &config,
            "[[pair]]\nsource = \"daily\"\ntarget = \"x\"\n[[pair]]\nsource = \"weekly\"\ntarget = \"x\"\n\
             [pair.freshness]\nfresh_within = \"8days\"\nstale_after = \"14days\"\n",
        );
        let out = run_at(&ledger, 100, &["--config", config.to_str().unwrap(), "--format", "json"]);
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["pairs"][0]["level"], "critical");
        assert_eq!(json["pairs"][1]["level"], "ok");
        assert_eq!(out.status.code(), Some(2));
    }
}
