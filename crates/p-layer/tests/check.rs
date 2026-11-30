//! `player check`: what `serve` would refuse before it binds, with nothing bound or made. Run through the built
//! binary; `serve` is run only on settings it refuses before it binds anything.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

fn dir(path: &Path, mode: u32) {
    fs::create_dir(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A base directory (0700) holding `p-layer.toml` (0644) with `text`; the base and the file's path.
fn settings(text: &str) -> (tempfile::TempDir, PathBuf) {
    let base = tempfile::tempdir().unwrap();
    fs::set_permissions(base.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = base.path().join("p-layer.toml");
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    (base, path)
}

/// Every path under `root` with its mode, size and modification time.
fn listing(root: &Path) -> BTreeMap<PathBuf, (u32, u64, i64, i64)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(p) = todo.pop() {
        let m = fs::symlink_metadata(&p).unwrap();
        out.insert(p.clone(), (m.mode(), m.len(), m.mtime(), m.mtime_nsec()));
        if m.is_dir() {
            todo.extend(fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
        }
    }
    out
}

fn player(verb: &str, config: &Path) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_player")).args([verb, "--config"]).arg(config).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// `check` refuses with `serve`'s code and its last line, and changes nothing under `base`; that line.
fn refused_as_serve_refuses(base: &Path, config: &Path) -> String {
    let before = listing(base);
    let (code, out, err) = player("check", config);
    assert_eq!((code, out.as_str()), (Some(3), ""), "{err}");
    assert_eq!(listing(base), before, "player check changed something");
    let (serve_code, _, serve_err) = player("serve", config);
    assert_eq!((serve_code, serve_err.lines().last()), (code, err.lines().last()));
    err
}

#[test]
fn player_check_accepts_what_serve_would_start_and_creates_nothing() {
    for (made, mode) in [(true, 0o755), (true, 0o700), (false, 0)] {
        let (base, _) = settings("");
        let run = base.path().join("run");
        if made {
            dir(&run, mode);
        }
        let socket = run.join("p-layer.sock");
        let config = base.path().join("p-layer.toml");
        fs::write(&config, format!("socket = {:?}\nsample_interval = \"100ms\"\n", socket.display().to_string()))
            .unwrap();
        let before = listing(base.path());
        let (code, out, err) = player("check", &config);
        assert_eq!(code, Some(0), "{out}{err}");
        assert!(out.contains("not checked: binding"), "{out}");
        assert_eq!(out.contains("RuntimeDirectory"), !made, "{out}");
        assert_eq!(listing(base.path()), before, "player check changed something");
        assert!(!socket.exists() && run.exists() == made);
    }
}

#[test]
fn player_check_refuses_what_serve_refuses_with_its_message_and_code() {
    let (base, config) = settings("colour = \"red\"\n");
    assert!(refused_as_serve_refuses(base.path(), &config).contains("colour"));

    let (base, config) = settings("sample_interval = \"50ms\"\n");
    assert!(refused_as_serve_refuses(base.path(), &config).contains("sample_interval: 50ms is under the floor"));

    let (base, config) = settings("");
    let run = base.path().join("run");
    dir(&run, 0o775);
    fs::write(&config, format!("socket = {:?}\n", run.join("p-layer.sock").display().to_string())).unwrap();
    assert!(refused_as_serve_refuses(base.path(), &config).contains("writable by group or others"));

    for made in [true, false] {
        let (base, config) = settings("");
        let (above, run) = (base.path().join("above"), base.path().join("above/run"));
        dir(&above, 0o777);
        if made {
            dir(&run, 0o755);
        }
        fs::write(&config, format!("socket = {:?}\n", run.join("p-layer.sock").display().to_string())).unwrap();
        let err = refused_as_serve_refuses(base.path(), &config);
        assert!(err.contains("above: an ancestor of the socket's directory is writable by group or others"), "{err}");
        assert_eq!(run.exists(), made, "player serve made the directory it refuses");
    }
}

#[test]
fn player_check_says_who_may_change_and_starts_without_the_group() {
    let group = existing(&["daemon", "nogroup", "nobody"], |n| p_ermit::peer::group_id(n).ok().flatten());
    let gid = p_ermit::peer::group_id(group).unwrap().unwrap();
    for (key, said) in [
        (String::new(), "user_group is not set: no person may change anything".to_owned()),
        ("user_group = \"\"\n".to_owned(), "user_group is not set: no person may change anything".to_owned()),
        (
            "user_group = \"no-such-group-p-layer\"\n".to_owned(),
            "user_group: there is no group \"no-such-group-p-layer\": no person may change anything".to_owned(),
        ),
        (format!("user_group = {group:?}\n"), format!("user_group {group:?} is gid {gid}: its members may")),
    ] {
        let (base, config) = settings("");
        let run = base.path().join("run");
        dir(&run, 0o755);
        fs::write(&config, format!("socket = {:?}\n{key}", run.join("p-layer.sock").display().to_string())).unwrap();
        let (code, out, err) = player("check", &config);
        assert_eq!(code, Some(0), "{key}: {out}{err}");
        assert_eq!(out.lines().filter(|l| l.contains("user_group")).count(), 1, "{out}");
        assert!(out.contains(&said), "{key}: {out}");
    }
    let (base, config) = settings("user_group = \"rt users\"\n");
    assert!(refused_as_serve_refuses(base.path(), &config).contains("user_group: not a group name"));
}

/// The first of `names` that resolves to a nonzero id.
fn existing(names: &[&'static str], id: fn(&str) -> Option<u32>) -> &'static str {
    names.iter().copied().find(|n| id(n).is_some_and(|i| i != 0)).expect("a system account or group")
}

#[test]
fn player_check_refuses_a_change_socket_whose_account_or_group_does_not_resolve() {
    let account = existing(&["daemon", "nobody"], |n| p_ermit::peer::account_id(n).ok().flatten());
    let group = existing(&["daemon", "nogroup", "nobody"], |n| p_ermit::peer::group_id(n).ok().flatten());
    let root_group = if cfg!(target_os = "macos") { "wheel" } else { "root" };
    let keys = |a: &str, g: &str| format!("change_socket_account = {a:?}\nchange_socket_group = {g:?}\n");
    for (text, said) in [
        (format!("change_socket_account = {account:?}\n"), "both or neither".to_owned()),
        (format!("change_socket_group = {group:?}\n"), "both or neither".to_owned()),
        (keys("no-such-account-p-layer", group), "there is no account \"no-such-account-p-layer\"".to_owned()),
        (keys(account, "no-such-group-p-layer"), "there is no group \"no-such-group-p-layer\"".to_owned()),
        (keys("root", group), "change_socket_account: \"root\" is id 0".to_owned()),
        (keys(account, root_group), format!("change_socket_group: {root_group:?} is id 0")),
        (format!("socket = \"/run/p-layer/change.sock\"\n{}", keys(account, group)), "change socket's name".to_owned()),
    ] {
        let (base, config) = settings(&text);
        let err = refused_as_serve_refuses(base.path(), &config);
        assert!(err.contains(&said), "{text}: {err}");
    }

    let (base, config) = settings("");
    let run = base.path().join("run");
    dir(&run, 0o755);
    let sock = run.join("p-layer.sock").display().to_string();
    fs::write(&config, format!("socket = {sock:?}\n{}", keys(account, group))).unwrap();
    let (code, out, err) = player("check", &config);
    assert_eq!(code, Some(0), "{out}{err}");
    let uid = p_ermit::peer::account_id(account).unwrap().unwrap();
    assert!(out.contains(&format!("change.sock would admit uid {uid} only")), "{out}");
}
