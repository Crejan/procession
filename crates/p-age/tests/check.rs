//! `page check`: what `serve` would read and refuse before it binds, with nothing bound, made or written. Run
//! through the built binary; `serve` is run only on files it refuses before it binds anything.

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use p_age::site::Site;
use p_age::testing::{PersonSpec, SiteBuilder, TestPki};

const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

fn write(path: &Path, text: &str, mode: u32) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn dir(path: &Path, mode: u32) {
    std::fs::create_dir_all(path).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A complete set of files under `root`; the settings file's path. `state` is the state directory's name.
fn files(root: &Path, state: &str, extra: &str) -> PathBuf {
    let etc = root.join("etc");
    dir(&etc, 0o755);
    let site = SiteBuilder::new().person(PersonSpec::new("jan"));
    site.write(&etc.join("site.json")).unwrap();
    site.write_directory(&Site::directory_path(&etc.join("site.json"))).unwrap();
    let pki = TestPki::new(&["broker.example"]);
    write(&etc.join("tls.pem"), &pki.server_cert_pem, 0o644);
    write(&etc.join("tls.key"), &pki.server_key_pem, 0o600);
    write(&etc.join("site-ca.pub"), KEY, 0o644);
    dir(&root.join("state"), 0o700);
    p_age::core::Core::init_state(&root.join("state/register.json")).unwrap();
    dir(&root.join("log"), 0o700);
    let (e, r) = (etc.display(), root.display());
    let text = format!(
        r#"{{"site":"{e}/site.json","listen":["127.0.0.1:0"],"tls_cert":"{e}/tls.pem","tls_key":"{e}/tls.key",
            "broker_key":"{e}/broker","state_dir":"{r}/{state}","site_ca":"{e}/site-ca.pub",
            "log":"{r}/log/page.jsonl"{extra}}}"#
    );
    let path = etc.join("page.json");
    write(&path, &text, 0o644);
    path
}

/// Every path under `root` with its kind, mode, size and modification time.
fn listing(root: &Path) -> BTreeMap<PathBuf, (u32, u64, i64, i64)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(p) = todo.pop() {
        let m = std::fs::symlink_metadata(&p).unwrap();
        out.insert(p.clone(), (m.mode(), m.len(), m.mtime(), m.mtime_nsec()));
        if m.is_dir() {
            todo.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
        }
    }
    out
}

fn page(verb: &str, config: &Path) -> (Option<i32>, String, String) {
    let out = common::output(Command::new(env!("CARGO_BIN_EXE_page")).args([verb, "--config"]).arg(config));
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn root() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    root
}

#[test]
fn page_check_accepts_what_serve_would_start_and_changes_nothing() {
    let root = root();
    let config = files(root.path(), "state", "");
    let before = listing(root.path());
    let (code, out, err) = page("check", &config);
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(out.contains("not checked: binding"), "{out}");
    assert_eq!(listing(root.path()), before, "page check changed the directories");
    assert!(!root.path().join("log/page.jsonl").exists() && !root.path().join("state/admin.sock").exists());
}

#[test]
fn page_check_refuses_what_serve_refuses_with_its_message_and_code() {
    // an unknown settings member
    let root = root();
    let config = files(root.path(), "state", r#","colour":"blue""#);
    let before = listing(root.path());
    let (code, _, err) = page("check", &config);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.starts_with("page check: ") && err.contains("colour"), "{err}");
    assert_eq!(listing(root.path()), before);
    let (serve_code, _, serve_err) = page("serve", &config);
    assert_eq!((serve_code, serve_err.replacen("page serve: ", "page check: ", 1)), (code, err));

    // no register: the state directory is not there, and check does not make it (serve does)
    let root = self::root();
    let config = files(root.path(), "none", "");
    let before = listing(root.path());
    let (code, _, err) = page("check", &config);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("there is no register"), "{err}");
    assert_eq!(listing(root.path()), before);
    let (serve_code, _, serve_err) = page("serve", &config);
    assert_eq!((serve_code, serve_err.replacen("page serve: ", "page check: ", 1)), (code, err));
}

#[test]
fn the_log_goes_to_standard_error_when_the_settings_say_so_and_no_file_is_made() {
    let root = root();
    let config = files(root.path(), "state", "");
    let log = format!("{}/log/page.jsonl", root.path().display());
    // An address nobody can bind: `serve` stops after the broker is built and has written its first entry.
    let text = std::fs::read_to_string(&config).unwrap().replace(&log, "stderr").replace("127.0.0.1:0", "256.0.0.1:1");
    write(&config, &text, 0o644);
    // A name of `directory.json` that the site file does not have: one entry at start.
    let directory = r#"{"v":1,"source":"model","as_of":"2026-11-19T10:00:00Z","active":["jan","zed"],"members":{}}"#;
    write(&root.path().join("etc/directory.json"), directory, 0o644);
    let run = |verb: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_page"));
        let out = common::output(command.args([verb, "--config"]).arg(&config).current_dir(root.path()));
        (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
    };

    let before = listing(root.path());
    let (code, err) = run("check");
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(listing(root.path()), before, "page check changed the directories");

    let (code, err) = run("serve");
    assert_eq!(code, Some(1), "{err}");
    let (entries, said): (Vec<&str>, Vec<&str>) = err.lines().partition(|l| l.starts_with('{'));
    assert!(said.iter().all(|l| l.starts_with("page")), "{err}");
    let [entry] = entries.as_slice() else { panic!("one entry wanted: {err}") };
    let entry: serde_json::Value = serde_json::from_str(entry).unwrap();
    assert_eq!(entry["result"], "directory-sets:names=1,groups=0,empty=0", "{err}");
    assert!(!root.path().join("stderr").exists(), "a file named stderr was made");
    assert_eq!(std::fs::read_dir(root.path().join("log")).unwrap().count(), 0, "a log file was made");
}

/// `page check` exits 1 with `serve`'s message, and changes nothing.
fn refused_alike(root: &Path, config: &Path, why: &str) {
    let before = listing(root);
    let (code, _, err) = page("check", config);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains(why), "{err}");
    assert_eq!(listing(root), before);
    let (serve_code, _, serve_err) = page("serve", config);
    assert_eq!((serve_code, serve_err.replacen("page serve: ", "page check: ", 1)), (code, err));
}

#[test]
fn page_check_knows_client_release() {
    let sha = format!("sha256:{}", "ab".repeat(32));
    let root = root();
    let config =
        files(root.path(), "state", &format!(r#","client_release":{{"tag":"release-1.2.0","sha256":"{sha}"}}"#));
    let (code, out, err) = page("check", &config);
    assert_eq!(code, Some(0), "{out}{err}");
    for bad in [
        r#"{"tag":"release-1.2.0"}"#.to_owned(),
        r#"{"tag":"release-1.2.0","sha256":"ab"}"#.to_owned(),
        format!(r#"{{"tag":"-x","sha256":"{sha}"}}"#),
        format!(r#"{{"tag":"release-1.2.0","sha256":"{sha}","url":"x"}}"#),
    ] {
        let root = self::root();
        let config = files(root.path(), "state", &format!(r#","client_release":{bad}"#));
        refused_alike(root.path(), &config, "");
        // The verbs that read the settings and build no broker refuse it too.
        assert!(p_age::config::Config::read(&config).is_err(), "{bad}");
    }
}

#[test]
fn page_check_reads_the_list_of_services_and_writes_nothing_of_it() {
    let root = root();
    let config = files(root.path(), "state", "");
    let list = root.path().join("state").join(p_age::services::FILE_NAME);
    // An entry of a host the site file does not have: `serve` drops it and writes the file again.
    let entry = include_str!("../../p-ledge/contrib/service-entry.json").trim();
    write(&list, &format!(r#"{{"v":1,"entries":[{entry}]}}"#), 0o600);
    let before = listing(root.path());
    let (code, out, err) = page("check", &config);
    assert_eq!(code, Some(0), "{out}{err}");
    assert_eq!(listing(root.path()), before);
    write(&list, r#"{"v":1}"#, 0o600);
    refused_alike(root.path(), &config, "is not the broker's list of services");
}

#[test]
fn the_brokers_tls_key_is_read_under_the_secret_rule() {
    // A key its group can read is refused, and the refusal names `tls_key`; `serve` says the same as `check`.
    let root = root();
    let config = files(root.path(), "state", "");
    let key = root.path().join("etc/tls.key");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o640)).unwrap();
    refused_alike(root.path(), &config, "tls_key: ");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    // A certificate its group can write is refused and the refusal names `tls_cert`.
    let cert = root.path().join("etc/tls.pem");
    std::fs::set_permissions(&cert, std::fs::Permissions::from_mode(0o664)).unwrap();
    refused_alike(root.path(), &config, "tls_cert: ");
}
