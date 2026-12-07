//! The server on a real Unix socket, and the command line through it. (TCP cannot be bound in every place these run; a Unix
//! socket can, in a short directory of /tmp/claude, /tmp or the system's temporary directory, whichever exists and is
//! writable. Where none can be made, a test says SKIPPED, and fails when PLACE_TESTS_STRICT is set.)

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use p_lace::cli::{Env, Outcome, run};
use p_lace::config::ServerConfig;
use p_lace::identity::{LocalAccounts, ProxyTrust};
use p_lace::model::{Actor, Surface};
use p_lace::server::{AppState, bind_unix, serve_unix};
use p_lace::{Core, Policy, SqliteStore};
use tokio::sync::watch;

/// Who the "kernel" says is calling, changed by the test between commands (the real uid is always the test's own).
#[derive(Clone)]
struct Persona(Arc<Mutex<(String, Vec<String>, bool)>>);

impl LocalAccounts for Persona {
    fn login(&self, _uid: u32) -> Option<String> {
        Some(self.0.lock().unwrap().0.clone())
    }
    fn groups(&self, _login: &str, _gid: u32) -> Result<Vec<String>, std::io::Error> {
        let p = self.0.lock().unwrap();
        if p.2 { Err(std::io::Error::other("directory down")) } else { Ok(p.1.clone()) }
    }
}

/// A `place serve` that is killed and reaped when dropped, so that a test that panics leaves none running.
struct Reaped(std::process::Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct World {
    base: tempfile::TempDir,
    sock: PathBuf,
    persona: Persona,
    stop: watch::Sender<bool>,
}

/// A new directory with a path short enough for a Unix socket (at most 104 bytes on macOS): in `/tmp/claude` if that exists and is
/// writable, else in `/tmp`, else in the system's temporary directory. Removed when dropped.
fn socket_dir() -> Option<tempfile::TempDir> {
    for d in [PathBuf::from("/tmp/claude"), PathBuf::from("/tmp"), std::env::temp_dir()] {
        if !d.is_dir() {
            continue;
        }
        if let Ok(t) = tempfile::Builder::new().prefix("pl").tempdir_in(&d)
            && t.path().join("run").join("place.sock").as_os_str().len() <= 100
        {
            return Some(t);
        }
    }
    None
}

fn skipped(why: &str) -> Option<World> {
    eprintln!("SKIPPED: {why}");
    assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
    None
}

impl World {
    async fn start() -> Option<World> {
        let Some(base) = socket_dir() else { return skipped("cannot make a directory short enough for a Unix socket") };
        std::fs::set_permissions(base.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let cfg = base.path().join("p-lace.toml");
        std::fs::write(&cfg, "[server]\nadmin_groups = [\"site-admins\"]\n").unwrap();
        std::fs::set_permissions(&cfg, std::fs::Permissions::from_mode(0o644)).unwrap();
        let sock = base.path().join("s");
        let Ok(listener) = bind_unix(&sock) else { return skipped("cannot bind a Unix socket here") };
        let persona = Persona(Arc::new(Mutex::new(("boss".into(), vec!["site-admins".into()], false))));
        let store = SqliteStore::open(&base.path().join("db").join("place.db")).unwrap();
        let state = AppState::new(
            Core::new(store, Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() }),
            ProxyTrust::new(&ServerConfig::default()).unwrap(),
            Box::new(persona.clone()),
            Box::new(Timestamp::now),
        );
        let (stop, rx) = watch::channel(false);
        tokio::spawn(serve_unix(Arc::new(state), listener, rx));
        Some(World { base, sock, persona, stop })
    }

    fn db(&self) -> PathBuf {
        self.base.path().join("db").join("place.db")
    }

    /// The command line as `login` in `groups`, through the socket.
    async fn cli(&self, login: &str, groups: &[&str], args: &[&str]) -> Outcome {
        *self.persona.0.lock().unwrap() = (login.to_owned(), groups.iter().map(|g| (*g).to_owned()).collect(), false);
        self.run_cli(args).await
    }

    async fn run_cli(&self, args: &[&str]) -> Outcome {
        let mut all = vec![
            "place".to_owned(),
            "--config".into(),
            self.base.path().join("p-lace.toml").display().to_string(),
            "--socket".into(),
            self.sock.display().to_string(),
        ];
        all.extend(args.iter().map(|a| (*a).to_owned()));
        // the client has a runtime of its own: run it on a thread of its own
        tokio::task::spawn_blocking(move || {
            std::thread::spawn(move || {
                run(all, &Env { now: Timestamp::now(), tz: TimeZone::UTC, actor: None, ..Env::process() })
            })
            .join()
            .unwrap()
        })
        .await
        .unwrap()
    }

    async fn boss(&self, args: &[&str]) -> Outcome {
        self.cli("boss", &["site-admins"], args).await
    }

    fn shutdown(&self) {
        let _ = self.stop.send(true);
    }
}

fn ok(o: &Outcome) -> &str {
    assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{o:?}");
    &o.stdout
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_command_line_through_the_socket() {
    let Some(w) = World::start().await else { return };
    ok(&w
        .boss(&[
            "resource",
            "add",
            "ws01",
            "--kind",
            "workstation",
            "--name",
            "Workstation 01",
            "--reserve-group",
            "users",
            "--label",
            "room=r101",
        ])
        .await);
    let a = w.cli("alice", &["users"], &["reserve", "ws01", "--purpose", "latency tests", "--for", "3h"]).await;
    assert!(ok(&a).starts_with("alice holds ws01: alice (alice) since "), "{a:?}");
    w.cli("bob", &["users"], &["me"]).await;
    let who = w.cli("bob", &["users"], &["who", "ws01"]).await;
    assert!(
        ok(&who).starts_with("reserved by alice (alice) since ") && ok(&who).ends_with(": latency tests\n"),
        "{who:?}"
    );
    let busy = w.cli("bob", &["users"], &["busy", "ws01"]).await;
    assert_eq!((busy.code, busy.stderr.as_str()), (3, ""));
    let held = w.cli("bob", &["users"], &["reserve", "ws01"]).await;
    assert_eq!((held.code, held.stdout.as_str()), (1, ""));
    assert!(held.stderr.starts_with("place: held:"), "{held:?}");
    let list = w.cli("bob", &["users"], &["list", "--held", "--kind", "workstation", "--label", "room=r101"]).await;
    assert!(ok(&list).contains("ws01  workstation  held"), "{list:?}");
    assert_eq!(ok(&w.cli("bob", &["users"], &["list", "--mine"]).await), "");
    // by holder, as the person and as an administrator
    assert!(ok(&w.cli("alice", &["users"], &["extend", "ws01", "--open-ended"]).await).contains("open-ended"));
    assert!(ok(&w.cli("alice", &["users"], &["share", "ws01", "bob"]).await).contains("[shared with bob]"));
    assert!(ok(&w.cli("alice", &["users"], &["unshare", "ws01", "bob"]).await).starts_with("alice holds ws01"));
    let denied = w.cli("bob", &["users"], &["release", "ws01", "--holder", "alice"]).await;
    assert!(denied.stderr.starts_with("place: not-allowed:"), "{denied:?}");
    assert_eq!(ok(&w.boss(&["release", "ws01", "--holder", "alice"]).await), "released ws01 (admin)\n");
    // hand over and adopt
    ok(&w.cli("alice", &["users"], &["reserve", "ws01"]).await);
    assert!(ok(&w.cli("alice", &["users"], &["hand-over", "ws01", "bob"]).await).starts_with("bob holds ws01"));
    assert_eq!(ok(&w.boss(&["release", "ws01", "--holder", "bob"]).await), "released ws01 (admin)\n");
    assert!(ok(&w.boss(&["adopt", "ws01", "seatuser", "--purpose", "found"]).await).starts_with("seatuser holds ws01"));
    assert_eq!(ok(&w.cli("alice", &["users"], &["note", "ws01", "new driver"]).await), "note changed\n");
    // json
    let j = w.cli("bob", &["users"], &["--format", "json", "show", "ws01", "--history", "3"]).await;
    let v: serde_json::Value = serde_json::from_str(&j.stdout).unwrap();
    assert_eq!(
        (
            v["type"].clone(),
            v["schema_version"].clone(),
            v["resource"]["note"].clone(),
            v["history"].as_array().unwrap().len()
        ),
        (serde_json::json!("show"), serde_json::json!(1), serde_json::json!("new driver"), 3)
    );
    let e = w.cli("dave", &["other"], &["--format", "json", "reserve", "ws01"]).await;
    let ev: serde_json::Value = serde_json::from_str(&e.stdout).unwrap();
    assert_eq!((e.code, ev["error"]["code"].clone()), (1, serde_json::json!("not-allowed")));
    // tokens
    let t = w.boss(&["token", "create", "--read"]).await;
    assert!(ok(&t).contains("(read)\nplace_") && ok(&t).contains("only time the secret is shown"), "{t:?}");
    let tl = w.boss(&["token", "list"]).await;
    let id = ok(&tl).lines().nth(1).unwrap().split_whitespace().next().unwrap().to_owned();
    assert!(ok(&w.cli("alice", &["users"], &["token", "create", "--person"]).await).contains("(person:alice)"));
    assert!(w.cli("alice", &["users"], &["token", "create", "--read"]).await.stderr.contains("not-allowed"));
    assert_eq!(ok(&w.boss(&["token", "revoke", &id]).await), "token revoked\n");
    // import
    let file = w.base.path().join("import.json");
    std::fs::write(&file, serde_json::json!({"schema_version": 1, "source": "provisioning", "resources": [{"id": "a", "kind": "k", "links": [{"title": "bad", "url": "ftp://x"}]}]}).to_string()).unwrap();
    let f = file.display().to_string();
    let c = w.boss(&["import", &f, "--check"]).await;
    assert!(
        ok(&c).starts_with("check only, nothing was applied\ncreated: a\n")
            && c.stdout.contains("dropped link: a bad:"),
        "{c:?}"
    );
    assert!(ok(&w.boss(&["import", &f]).await).starts_with("created: a\n"));
    let r = w.boss(&["resource", "edit", "ws01", "--capacity", "3", "--unlabel", "room"]).await;
    assert!(ok(&r).contains("capacity        3") && !r.stdout.contains("room="), "{r:?}");
    assert!(ok(&w.boss(&["resource", "retire", "ws01"]).await).contains("retired"));
    assert!(ok(&w.boss(&["resource", "retire", "ws01", "--undo"]).await).contains("state           held"));
    let def = w.base.path().join("def.json");
    std::fs::write(
        &def,
        serde_json::json!({"id": "inst1", "kind": "instrument", "attributes": {"serial": "X1"}}).to_string(),
    )
    .unwrap();
    assert!(
        ok(&w.boss(&["resource", "add", "inst1", "--json", &def.display().to_string()]).await).contains("instrument")
    );
    std::fs::write(&def, serde_json::json!({"id": "inst1", "kind": "tool"}).to_string()).unwrap();
    assert!(ok(&w.boss(&["resource", "edit", "inst1", "--json", &def.display().to_string()]).await).contains("tool"));
    // usage, me, history
    assert_eq!(w.cli("alice", &["users"], &["reserve"]).await.code, 2);
    let me = w.cli("alice", &["users", "b"], &["me"]).await;
    let me = ok(&me);
    assert!(
        me.starts_with("alice (groups: users, b)\n")
            && me.contains("your reservation of ws01 was ended by an administrator (boss)"),
        "{me}"
    );
    w.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn through_the_socket_and_direct_say_the_same() {
    let Some(w) = World::start().await else { return };
    ok(&w.boss(&["resource", "add", "ws01", "--kind", "workstation", "--reserve-group", "users"]).await);
    ok(&w.cli("alice", &["users"], &["reserve", "ws01", "--purpose", "p", "--for", "1h"]).await);
    // the same database, opened directly as the same person (bob), through a thread of its own
    for args in [
        vec!["list"],
        vec!["who", "ws01"],
        vec!["show", "ws01", "--history", "5"],
        vec!["busy", "ws01"],
        vec!["--format", "json", "list"],
    ] {
        let via = w.cli("bob", &["users"], &args).await;
        let dir = tokio::task::spawn_blocking({
            let a: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
            let w2 = (w.base.path().to_owned(), w.db());
            move || {
                let mut all = vec![
                    "place".to_owned(),
                    "--config".into(),
                    w2.0.join("p-lace.toml").display().to_string(),
                    "--direct".into(),
                    "--database".into(),
                    w2.1.display().to_string(),
                ];
                all.extend(a);
                run(
                    all,
                    &Env {
                        now: Timestamp::now(),
                        tz: TimeZone::UTC,
                        actor: Some(Actor::new("bob", &["users"], Surface::Cli)),
                        ..Env::process()
                    },
                )
            }
        })
        .await
        .unwrap();
        assert_eq!((via.code, &via.stdout, &via.stderr), (dir.code, &dir.stdout, &dir.stderr), "{args:?}");
    }
    w.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_lookup_that_fails_is_unavailable_not_no_groups() {
    let Some(w) = World::start().await else { return };
    ok(&w.boss(&["resource", "add", "ws01", "--kind", "workstation", "--reserve-group", "users"]).await);
    *w.persona.0.lock().unwrap() = ("alice".into(), vec!["users".into()], true);
    let o = w.run_cli(&["reserve", "ws01"]).await;
    assert_eq!(o.code, 1);
    assert!(o.stderr.starts_with("place: unavailable:") && o.stderr.contains("groups"), "{o:?}");
    w.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_person_pressing_reserve_on_many_connections_at_once_gets_one() {
    let Some(w) = World::start().await else { return };
    ok(&w.boss(&["resource", "add", "ws01", "--kind", "workstation", "--reserve-group", "users"]).await);
    // the persona is one shared cell, so it is one person pressing the button on ten connections at once
    *w.persona.0.lock().unwrap() = ("alice".into(), vec!["users".into()], false);
    let handles: Vec<_> = (0..10)
        .map(|_| {
            let w = &w;
            async move { w.run_cli(&["reserve", "ws01"]).await }
        })
        .collect();
    let results = futures_util::future::join_all(handles).await;
    let done = results.iter().filter(|o| o.code == 0).count();
    assert_eq!(done, 1, "{results:?}");
    assert!(results.iter().filter(|o| o.code != 0).all(|o| o.stderr.starts_with("place: held:")), "{results:?}");
    w.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_socket_is_mode_0666_in_a_directory_that_is_made_and_a_stale_one_is_replaced() {
    let Some(base) = socket_dir() else {
        skipped("cannot make a directory short enough for a Unix socket");
        return;
    };
    let sub = base.path().join("run");
    let sock = sub.join("place.sock");
    let Ok(l) = bind_unix(&sock) else {
        skipped("cannot bind a Unix socket here");
        return;
    };
    assert_eq!(std::fs::metadata(&sock).unwrap().permissions().mode() & 0o7777, 0o666);
    assert_eq!(std::fs::metadata(&sub).unwrap().permissions().mode() & 0o7777, 0o755);
    drop(l); // the file stays: a stale socket
    assert!(sock.exists());
    drop(bind_unix(&sock).unwrap());
    // anything else at that path is not ours to remove
    let other = sub.join("file");
    std::fs::write(&other, "x").unwrap();
    assert!(bind_unix(&other).is_err());
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "x");
}

#[test]
fn an_unreachable_server_is_exit_1_with_the_way_out() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(
        [
            "place",
            "--config",
            &dir.path().join("none.toml").display().to_string(),
            "--socket",
            &dir.path().join("nothing").display().to_string(),
            "list",
        ],
        &Env { now: Timestamp::now(), tz: TimeZone::UTC, actor: None, ..Env::process() },
    );
    assert_eq!(out.code, 1);
    assert!(
        out.stderr.contains("cannot reach the server")
            && out.stderr.contains("nothing")
            && out.stderr.contains("--direct"),
        "{out:?}"
    );
    assert_eq!(out.stdout, "");
    // `--database` without `--direct` is a usage error
    let out = run(
        ["place", "--database", "/x", "list"],
        &Env { now: Timestamp::now(), tz: TimeZone::UTC, actor: None, ..Env::process() },
    );
    assert_eq!(out.code, 2);
}

#[test]
fn place_busy_is_unknown_when_the_server_cannot_be_reached() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(
        [
            "place",
            "--config",
            &dir.path().join("none.toml").display().to_string(),
            "--socket",
            &dir.path().join("nothing").display().to_string(),
            "busy",
            "ws01",
        ],
        &Env { now: Timestamp::now(), tz: TimeZone::UTC, actor: None, ..Env::process() },
    );
    assert_eq!(out.code, 4, "{out:?}");
    assert!(out.stderr.contains("cannot reach the server"), "{out:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn place_serve_as_a_process_and_the_real_peer_credentials() {
    let uid = p_ermit::peer::own_uid();
    let (Some(login), gid) = (p_ermit::peer::account_of(uid), p_ermit::peer::own_gid()) else {
        skipped("this uid has no account");
        return;
    };
    let Ok(groups) = p_ermit::peer::account_groups(&login, gid) else {
        skipped("the groups of this account cannot be read");
        return;
    };
    let Some(group) = groups.iter().find(|g| !g.contains(char::is_whitespace)).cloned() else {
        skipped("no usable group name");
        return;
    };
    let Some(base) = socket_dir() else {
        skipped("cannot make a directory short enough for a Unix socket");
        return;
    };
    std::fs::set_permissions(base.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let sock = base.path().join("s");
    let cfg = base.path().join("p-lace.toml");
    std::fs::write(
        &cfg,
        format!(
            "[server]\nlisten = \"\"\nsocket = \"{}\"\ndatabase = \"{}\"\nadmin_groups = [\"{group}\"]\n",
            sock.display(),
            base.path().join("state").join("place.db").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cfg, std::fs::Permissions::from_mode(0o644)).unwrap();
    let child = std::process::Command::new(env!("CARGO_BIN_EXE_place"))
        .args(["--config", &cfg.display().to_string(), "serve"])
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = Reaped(child);
    // wait for the socket itself, not for a time
    let deadline = Instant::now() + Duration::from_secs(60);
    while std::os::unix::net::UnixStream::connect(&sock).is_err() {
        assert!(Instant::now() < deadline, "the server did not come up");
        assert!(child.0.try_wait().unwrap().is_none(), "the server exited");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let place = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_place"))
            .args(["--config", &cfg.display().to_string()])
            .args(args)
            .output()
            .unwrap()
    };
    let me = place(&["--format", "json", "me"]);
    assert_eq!(me.status.code(), Some(0), "{}", String::from_utf8_lossy(&me.stderr));
    let v: serde_json::Value = serde_json::from_slice(&me.stdout).unwrap();
    assert_eq!(
        (v["login"].clone(), v["admin"].clone()),
        (serde_json::json!(login), serde_json::json!(true)),
        "the kernel's credentials, read from the socket"
    );
    assert_eq!(place(&["resource", "add", "p1", "--kind", "tool", "--reserve-group", &group]).status.code(), Some(0));
    assert_eq!(place(&["reserve", "p1", "--for", "1h"]).status.code(), Some(0));
    assert_eq!(place(&["busy", "p1"]).status.code(), Some(3));
    assert_eq!(place(&["release", "p1"]).status.code(), Some(0));
    // SIGTERM stops it cleanly and removes the socket
    assert!(std::process::Command::new("kill").args(["-TERM", &child.0.id().to_string()]).status().unwrap().success());
    let status = tokio::task::spawn_blocking(move || child.0.wait().unwrap()).await.unwrap();
    assert_eq!(status.code(), Some(0));
    assert!(!sock.exists(), "the socket is removed");
}
