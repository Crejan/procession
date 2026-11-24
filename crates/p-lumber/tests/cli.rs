//! The `plumber` binary: exit codes and refusals of a build without a transport, and the rule on strings from
//! outside.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use p_ermit::probe::{PROBE_ALL, assert_clean};
use p_lumber::pattern::{Pattern, Value, hex_dump};

fn file(dir: &Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    // The settings reader refuses a file others can write; do not lean on the umask.
    std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    p
}

fn plumber_with(system: &str, args: &[&str]) -> Output {
    let d = tempfile::tempdir().unwrap();
    let sys = file(d.path(), "p-lumber.toml", system);
    let types = file(d.path(), "types.toml", "");
    Command::new(env!("CARGO_BIN_EXE_plumber"))
        .arg("--config")
        .arg(&sys)
        .arg("--types")
        .arg(&types)
        .args(args)
        .output()
        .unwrap()
}

fn plumber(args: &[&str]) -> Output {
    plumber_with("", args)
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn subcommands_that_need_the_middleware_refuse_naming_the_missing_transport() {
    for args in [
        &["list"][..],
        &["list", "robot/*"],
        &["nodes"],
        &["inspect", "a"],
        &["echo", "a", "--pattern", "<seq:Q", "--count", "3"],
        &["stat", "a", "--duration", "2s", "--period", "1000", "--format", "json"],
        &["stat", "a", "--pattern", "<seq:Q ts_ns:Q 6d"],
    ] {
        let o = plumber(args);
        assert_eq!(o.status.code(), Some(4), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("no iceoryx2 transport"), "{args:?}: {}", stderr(&o));
        assert!(o.stdout.is_empty());
    }
    for args in [&["bench", "pair", "a", "--rate", "1000"][..], &["tui"]] {
        let o = plumber(args);
        assert_eq!(o.status.code(), Some(4));
        assert!(stderr(&o).contains("not built in this version"), "{}", stderr(&o));
    }
    assert_eq!(plumber(&["nosuch"]).status.code(), Some(4));
    assert_eq!(plumber(&["stat", "a", "--priority", "0"]).status.code(), Some(4));
    assert_eq!(plumber(&["--help"]).status.code(), Some(0));
}

#[test]
fn bad_settings_fail_with_3_and_a_bad_pattern_argument_is_refused_with_4() {
    let o = plumber_with("[[type]]\nservice = \"a\"\npattern = \"<Z\"\n", &["nodes"]);
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    assert!(stderr(&o).contains("[[type]] 1: pattern"), "{}", stderr(&o));
    let o = plumber(&["echo", "a", "--pattern", "<seq:d"]);
    assert_eq!(o.status.code(), Some(4));
    assert!(stderr(&o).contains("--pattern: the field seq must be a single integer"), "{}", stderr(&o));
}

#[test]
fn stat_refuses_a_bad_pattern_argument_as_echo_does() {
    let o = plumber(&["stat", "a", "--pattern", "<seq:d"]);
    assert_eq!(o.status.code(), Some(4));
    assert!(stderr(&o).contains("--pattern: the field seq must be a single integer"), "{}", stderr(&o));
    assert!(!stderr(&o).contains("no iceoryx2 transport"), "{}", stderr(&o));
}

#[cfg(not(target_os = "linux"))]
#[test]
fn rt_options_are_refused_off_linux_from_the_command_line_and_from_the_settings() {
    for o in [
        plumber(&["stat", "a", "--cpu", "3"]),
        plumber(&["stat", "a", "--priority", "80"]),
        plumber_with("[stat]\npriority = 80\n", &["stat", "a"]),
    ] {
        assert_eq!(o.status.code(), Some(4));
        assert!(stderr(&o).contains("Linux only"), "{}", stderr(&o));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn rt_priority_on_linux_is_refused_exactly_outside_the_host_s_p_usher_set() {
    // The host's set, read as plumber reads it: whatever its source and mode.
    let root = p_roc::Root::system();
    let a = p_roc::usher::allowed_set(
        &root,
        || p_ermit::settings::read_toml_optional(Path::new(p_roc::usher::CONFIG_PATH)).map_err(|e| e.to_string()),
        |e| e.to_string(),
    )
    .unwrap();
    let outside = (0..).find(|c| !a.cpus.contains(*c)).unwrap().to_string();
    let o = plumber(&["stat", "a", "--cpu", &outside, "--priority", "80"]);
    if a.cpus.is_empty() {
        assert!(stderr(&o).contains("no iceoryx2 transport"), "{}", stderr(&o));
    } else {
        assert_eq!(o.status.code(), Some(4));
        assert!(stderr(&o).contains(&format!("p-usher's allowed set is {} (from ", a.cpus)), "{}", stderr(&o));
        let inside = a.cpus.first().unwrap().to_string();
        let o = plumber(&["stat", "a", "--cpu", &inside, "--priority", "80"]);
        assert!(stderr(&o).contains("no iceoryx2 transport"), "{}", stderr(&o));
    }
}

#[test]
fn no_output_carries_a_control_character_or_a_bidi_mark() {
    let hostile_pattern = format!("<seq:Q {PROBE_ALL}");
    let hostile_settings = format!("[[type]]\nservice = \"{PROBE_ALL}[\"\npattern = \"<Q\"\n");
    for o in [
        plumber(&["inspect", PROBE_ALL]),
        plumber(&["list", &format!("{PROBE_ALL}[")]),
        plumber(&["echo", PROBE_ALL, "--pattern", &hostile_pattern]),
        plumber(&["stat", PROBE_ALL, "--format", "json"]),
        plumber_with(&hostile_settings, &["nodes"]),
        plumber_with(&format!("[[type]]\nservice = \"a\"\npattern = \"{PROBE_ALL}\"\n"), &["nodes"]),
    ] {
        assert!(matches!(o.status.code(), Some(3 | 4)), "{}", stderr(&o));
        stderr(&o).lines().for_each(assert_clean);
        String::from_utf8_lossy(&o.stdout).lines().for_each(assert_clean);
    }
    // What echo will print for a payload: decoded bytes as text and JSON, and the hex dump.
    let payload = PROBE_ALL.as_bytes();
    let p = Pattern::parse(&format!("<{}s", payload.len())).unwrap();
    for d in p.decode(payload).unwrap() {
        assert_clean(&d.value.to_string());
        assert_clean(&serde_json::to_string(&d).unwrap());
    }
    assert_clean(&Value::Bytes(b"\x1b[2J".to_vec()).to_string());
    hex_dump(payload).lines().for_each(assert_clean);
}
