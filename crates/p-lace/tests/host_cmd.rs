//! `place host ...` (SPEC 8): sync, claim, notice, gate, busy, install. The host talks to the real router in process
//! (`RouterApi` stands for the TCP and TLS connection, which cannot be made where these run), so the server's side of every
//! exchange is the real one.

use std::collections::{BTreeMap, VecDeque};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::Extension;
use axum::http::Request;
use http_body_util::BodyExt;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use p_lace::cli::{Env, run};
use p_lace::config::{HostConfig, ServerConfig};
use p_lace::host::{Mode, NoticeFile, NoticeHolder, read_notice_file, write_notice_file};
use p_lace::hostcmd::{
    self, HostAccounts, HostApi, HostEnv, HttpAnswer, SyncError, SyncState, Unreachable, caller_from_sudo,
};
use p_lace::identity::{LocalAccounts, ProxyTrust};
use p_lace::model::{Actor, Surface};
use p_lace::server::{AppState, Entrance, router};
use p_lace::token::Scope;
use p_lace::{Core, MemStore, Policy};
use serde_json::{Value, json};
use tower::ServiceExt;

const NOW: i64 = 1_800_000_000;

fn now() -> Timestamp {
    Timestamp::from_second(NOW).unwrap()
}
fn at(offset: i64) -> Timestamp {
    Timestamp::from_second(NOW + offset).unwrap()
}

struct NoAccounts;
impl LocalAccounts for NoAccounts {
    fn login(&self, _: u32) -> Option<String> {
        None
    }
    fn groups(&self, _: &str, _: u32) -> Result<Vec<String>, std::io::Error> {
        Ok(vec![])
    }
}

/// The server in process, and a host token for ws01.
struct Server {
    state: Arc<AppState<MemStore>>,
}

impl Server {
    fn new() -> Server {
        let state = AppState::new(
            Core::new(MemStore::new(), Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() }),
            ProxyTrust::new(&ServerConfig::default()).unwrap(),
            Box::new(NoAccounts),
            Box::new(now),
        );
        let boss = Actor::new("boss", &["site-admins"], Surface::Cli);
        let core = &state.core;
        for (id, caps) in [
            ("ws01", json!({"notice": {"mode": "enforce", "exempt_groups": ["rt-admins"]}})),
            ("ws02", json!({"notice": {}})),
        ] {
            core.create_resource(
                &boss,
                serde_json::from_value(
                    json!({"id": id, "kind": "workstation", "reserve_groups": ["users"], "capabilities": caps}),
                )
                .unwrap(),
                at(0),
            )
            .unwrap();
        }
        Server { state: Arc::new(state) }
    }

    fn token(&self, resource: &str) -> String {
        let boss = Actor::new("boss", &["site-admins"], Surface::Cli);
        self.state.core.token_create(&boss, Scope::Host { resource: resource.into() }, None, now()).unwrap().0
    }

    fn api(&self, token: String) -> RouterApi {
        RouterApi {
            rt: tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap(),
            state: Arc::clone(&self.state),
            token,
            down: AtomicBool::new(false),
        }
    }

    /// Someone reserves through the web.
    fn reserve(&self, who: &str, resource: &str, purpose: &str) -> uuid::Uuid {
        let a = Actor::new(who, &["users"], Surface::Web);
        self.state.core.see(who, who, "", &["users".to_owned()], Surface::Web, now()).unwrap();
        self.state.core.reserve(&a, resource, purpose, None, now()).unwrap().id
    }

    fn release(&self, who: &str, id: uuid::Uuid) {
        let a = Actor::new(who, &["users"], Surface::Web);
        self.state.core.release(&a, id, now()).unwrap();
    }
}

struct RouterApi {
    rt: tokio::runtime::Runtime,
    state: Arc<AppState<MemStore>>,
    token: String,
    down: AtomicBool,
}

impl HostApi for RouterApi {
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        inm: Option<&str>,
    ) -> Result<HttpAnswer, Unreachable> {
        if self.down.load(Ordering::SeqCst) {
            return Err(Unreachable("the connection failed".into()));
        }
        let mut b =
            Request::builder().method(method).uri(path).header("Authorization", format!("Bearer {}", self.token));
        if let Some(e) = inm {
            b = b.header("If-None-Match", e);
        }
        if body.is_some() {
            b = b.header("Content-Type", "application/json");
        }
        let req = b.body(Body::from(body.map(Value::to_string).unwrap_or_default())).unwrap();
        let app = router(Arc::clone(&self.state)).layer(Extension(Entrance::Tcp("10.0.0.5".parse().unwrap())));
        let resp = self.rt.block_on(async { app.oneshot(req).await.unwrap() });
        let (parts, body) = resp.into_parts();
        let bytes = self.rt.block_on(async { body.collect().await.unwrap().to_bytes() });
        Ok(HttpAnswer {
            status: parts.status.as_u16(),
            body: String::from_utf8_lossy(&bytes).into_owned(),
            etag: parts.headers.get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned),
        })
    }
}

/// An API that answers from a script.
struct Script(Mutex<VecDeque<Result<HttpAnswer, Unreachable>>>);
impl Script {
    fn new(items: Vec<Result<HttpAnswer, Unreachable>>) -> Script {
        Script(Mutex::new(items.into()))
    }
}
impl HostApi for Script {
    fn request(&self, _: &str, _: &str, _: Option<&Value>, _: Option<&str>) -> Result<HttpAnswer, Unreachable> {
        self.0.lock().unwrap().pop_front().unwrap_or(Err(Unreachable("the script is over".into())))
    }
}

fn answer(status: u16, body: &str, etag: Option<&str>) -> Result<HttpAnswer, Unreachable> {
    Ok(HttpAnswer { status, body: body.to_owned(), etag: etag.map(str::to_owned) })
}

fn dir() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    d
}

fn read(dir: &Path) -> Option<NoticeFile> {
    read_notice_file(&dir.join("reservation.json")).unwrap()
}

// --- sync -----------------------------------------------------------------------------------------------------------

#[test]
fn sync_writes_the_copy_asks_again_with_the_tag_and_renews_the_time() {
    let s = Server::new();
    let api = s.api(s.token("ws01"));
    let d = dir();
    let mut st = SyncState::default();
    assert_eq!(hostcmd::sync_once(&api, d.path(), "ws01", now(), &mut st), Ok(hostcmd::SyncResult::Updated));
    let f = read(d.path()).unwrap();
    assert_eq!((f.resource.as_str(), f.mode, f.fetched_at, f.holders.len()), ("ws01", Mode::Enforce, now(), 0));
    assert_eq!(f.exempt_groups, vec!["rt-admins", "site-admins"]);
    assert_eq!(std::fs::metadata(d.path().join("reservation.json")).unwrap().permissions().mode() & 0o7777, 0o644);
    assert!(st.etag.is_some());
    // nothing changed: not modified, the time moves on
    assert_eq!(hostcmd::sync_once(&api, d.path(), "ws01", at(30), &mut st), Ok(hostcmd::SyncResult::Unchanged));
    let g = read(d.path()).unwrap();
    assert_eq!((g.fetched_at, g.holders.clone()), (at(30), f.holders));
    // something changed
    s.reserve("alice", "ws01", "latency tests");
    assert_eq!(hostcmd::sync_once(&api, d.path(), "ws01", at(60), &mut st), Ok(hostcmd::SyncResult::Updated));
    let h = read(d.path()).unwrap();
    assert_eq!(
        (h.fetched_at, h.holders[0].login.as_str(), h.holders[0].purpose.as_str(), h.allowed_logins.clone()),
        (at(60), "alice", "latency tests", vec!["alice".to_owned()])
    );
    // the copy was wiped (a reboot clears /run) while the tag is remembered: it asks for the whole thing
    std::fs::remove_file(d.path().join("reservation.json")).unwrap();
    assert_eq!(hostcmd::sync_once(&api, d.path(), "ws01", at(90), &mut st), Ok(hostcmd::SyncResult::Updated));
    assert_eq!(read(d.path()).unwrap().holders.len(), 1);
    // a damaged copy is replaced, not trusted
    std::fs::write(d.path().join("reservation.json"), "garbage").unwrap();
    assert_eq!(hostcmd::sync_once(&api, d.path(), "ws01", at(120), &mut st), Ok(hostcmd::SyncResult::Updated));
    assert_eq!(read(d.path()).unwrap().fetched_at, at(120));
}

#[test]
fn a_failing_poll_leaves_the_copy_as_it_was() {
    let s = Server::new();
    let api = s.api(s.token("ws01"));
    let d = dir();
    let mut st = SyncState::default();
    hostcmd::sync_once(&api, d.path(), "ws01", now(), &mut st).unwrap();
    let before = std::fs::read(d.path().join("reservation.json")).unwrap();
    api.down.store(true, Ordering::SeqCst);
    assert!(matches!(hostcmd::sync_once(&api, d.path(), "ws01", at(60), &mut st), Err(SyncError::Unreachable(_))));
    assert_eq!(std::fs::read(d.path().join("reservation.json")).unwrap(), before);
    api.down.store(false, Ordering::SeqCst);
    // a token for another resource, a revoked one, a server error
    let other = s.api(s.token("ws02"));
    assert_eq!(
        hostcmd::sync_once(&other, d.path(), "ws01", at(60), &mut SyncState::default()),
        Err(SyncError::Refused(403, "not-allowed".into()))
    );
    let bad = s.api("place_".to_owned() + &"0".repeat(64));
    assert_eq!(
        hostcmd::sync_once(&bad, d.path(), "ws01", at(60), &mut SyncState::default()),
        Err(SyncError::Refused(401, "unauthenticated".into()))
    );
    let scripted = Script::new(vec![answer(503, "<html>", None), answer(404, "", None)]);
    assert!(
        matches!(hostcmd::sync_once(&scripted, d.path(), "ws01", at(60), &mut SyncState::default()), Err(SyncError::Unreachable(m)) if m.contains("503"))
    );
    assert_eq!(
        hostcmd::sync_once(&scripted, d.path(), "ws01", at(60), &mut SyncState::default()),
        Err(SyncError::Refused(404, "unknown".into()))
    );
    assert_eq!(std::fs::read(d.path().join("reservation.json")).unwrap(), before);
}

#[test]
fn an_answer_that_is_not_this_hosts_notice_is_not_written() {
    let d = dir();
    let good = |res: &str| {
        json!({"type": "notice", "schema_version": 1, "resource": res, "mode": "warn", "exempt_groups": [], "holders": [], "allowed_logins": []}).to_string()
    };
    for (what, body) in [
        ("another resource", good("ws02")),
        ("not a notice", json!({"type": "busy"}).to_string()),
        ("not JSON", "nope".to_owned()),
        ("a repeated key", r#"{"type":"notice","type":"notice","schema_version":1,"resource":"ws01","mode":"warn","exempt_groups":[],"holders":[],"allowed_logins":[]}"#.to_owned()),
        ("unknown member", good("ws01").replace("\"mode\"", "\"extra\":1,\"mode\"")),
        ("hostile text", json!({"type": "notice", "schema_version": 1, "resource": "ws01", "mode": "warn", "exempt_groups": [], "holders": [{"login": "a", "name": "x\u{202e}y", "purpose": "", "since": "2027-01-01T00:00:00Z", "until": null}], "allowed_logins": []}).to_string()),
    ] {
        let api = Script::new(vec![answer(200, &body, Some("\"t\""))]);
        let e = hostcmd::sync_once(&api, d.path(), "ws01", now(), &mut SyncState::default()).unwrap_err();
        assert!(matches!(e, SyncError::Invalid(_)), "{what}: {e:?}");
        assert!(!d.path().join("reservation.json").exists(), "{what}");
    }
    // not modified, but nothing to renew
    let api = Script::new(vec![answer(304, "", None)]);
    let mut st = SyncState { etag: Some("\"x\"".into()), failing: false };
    assert!(matches!(hostcmd::sync_once(&api, d.path(), "ws01", now(), &mut st), Err(SyncError::Invalid(_))));
}

// The service writes the copy every poll, and `claim` and `unclaim` on the host write it too; nothing locks them out of
// each other.
#[test]
fn writers_of_the_copy_at_the_same_time_publish_whole_files_only() {
    let d = dir();
    std::thread::scope(|s| {
        for (i, holders) in [0usize, 1, 40, 200].into_iter().enumerate() {
            let d = d.path();
            s.spawn(move || {
                let names: Vec<String> = (0..holders).map(|n| format!("u{n}")).collect();
                let held: Vec<(&str, Option<Timestamp>)> = names.iter().map(|n| (n.as_str(), None)).collect();
                for round in 0..200 {
                    fixture(d, Mode::Warn, &held, &[], now());
                    let seen = read_notice_file(&d.join("reservation.json"));
                    assert!(matches!(seen, Ok(Some(_))), "writer {i}, round {round}: {seen:?}");
                }
            });
        }
    });
    let left: Vec<_> = std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["reservation.json"], "no temporary file is left");
}

#[test]
fn a_tag_never_renews_a_copy_that_another_writer_put_there() {
    let s = Server::new();
    let api = s.api(s.token("ws01"));
    let d = dir();
    let mut service = SyncState::default();
    hostcmd::sync_once(&api, d.path(), "ws01", now(), &mut service).unwrap();
    // a claim on the host writes the copy beside the service; the release comes from elsewhere before the next poll
    let id = s.reserve("alice", "ws01", "latency tests");
    hostcmd::sync_once(&api, d.path(), "ws01", at(1), &mut SyncState::default()).unwrap();
    s.release("alice", id);
    assert_eq!(hostcmd::sync_once(&api, d.path(), "ws01", at(30), &mut service), Ok(hostcmd::SyncResult::Updated));
    assert_eq!(read(d.path()).unwrap().holders, vec![], "the release reaches the host");
}

#[test]
fn a_copy_that_cannot_be_written_is_an_error() {
    let s = Server::new();
    let api = s.api(s.token("ws01"));
    let d = dir();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let r = hostcmd::sync_once(&api, d.path(), "ws01", now(), &mut SyncState::default());
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    if std::fs::write(d.path().join("probe"), "x").is_ok()
        && std::fs::remove_file(d.path().join("probe")).is_ok()
        && r.is_ok()
    {
        // running as root: a read-only directory does not stop root
        eprintln!("SKIPPED: the directory's mode does not stop this account");
        assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none());
        return;
    }
    assert!(matches!(r, Err(SyncError::Write(_))), "{r:?}");
}

#[test]
fn the_sync_loop_says_when_it_starts_failing_and_when_it_recovers_once_each() {
    let d = dir();
    let ok = || {
        answer(200, &json!({"type": "notice", "schema_version": 1, "resource": "ws01", "mode": "warn", "exempt_groups": [], "holders": [], "allowed_logins": []}).to_string(), Some("\"t\""))
    };
    let down = || Err(Unreachable("the connection failed".into()));
    let api = Script::new(vec![ok(), down(), down(), down(), answer(304, "", None), answer(304, "", None)]);
    let mut lines = Vec::new();
    let mut pauses = Vec::new();
    hostcmd::run_sync(
        &api,
        d.path(),
        "ws01",
        Duration::from_secs(30),
        &|| now(),
        &mut |l| lines.push(l.to_owned()),
        &mut |p| {
            pauses.push(p);
            pauses.len() < 6
        },
    );
    assert_eq!(pauses, vec![Duration::from_secs(30); 6], "the poll interval, and no real waiting");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("cannot reach the server") && lines[0].contains("ages"), "{lines:?}");
    assert!(lines[1].contains("answers again"), "{lines:?}");
}

// --- claim and unclaim ---------------------------------------------------------------------------------------------

struct Accounts {
    groups_fail: bool,
}
impl HostAccounts for Accounts {
    fn user(&self, uid: u32) -> Option<(String, u32)> {
        match uid {
            0 => Some(("root".into(), 0)),
            1000 => Some(("alice".into(), 100)),
            1001 => Some(("dave".into(), 100)),
            1002 => Some(("admin1".into(), 100)),
            _ => None,
        }
    }
    fn groups(&self, login: &str, _gid: u32) -> Result<Vec<String>, std::io::Error> {
        if self.groups_fail {
            return Err(std::io::Error::other("down"));
        }
        Ok(match login {
            "alice" => vec!["users".into()],
            "dave" => vec!["other".into()],
            "admin1" => vec!["rt-admins".into()],
            _ => vec![],
        })
    }
    fn primary_gid(&self, login: &str) -> Option<u32> {
        self.user_of(login)
    }
}
impl Accounts {
    fn user_of(&self, login: &str) -> Option<u32> {
        ["root", "alice", "dave", "admin1"].contains(&login).then_some(100)
    }
}

#[test]
fn the_caller_is_the_sudo_uid_and_sudo_user_must_match() {
    let a = Accounts { groups_fail: false };
    let ok = caller_from_sudo(Some("1000"), Some("alice"), &a).unwrap();
    assert_eq!((ok.login.as_str(), ok.groups), ("alice", vec!["users".to_owned()]));
    assert_eq!(caller_from_sudo(Some("0"), Some("root"), &a).unwrap().login, "root");
    for (uid, user, why) in [
        (None, Some("alice"), "SUDO_UID is not set"),
        (Some("alice"), Some("alice"), "not a number"),
        (Some("-1"), Some("alice"), "not a number"),
        (Some("4242"), Some("alice"), "not known"),
        (Some("1000"), None, "does not match"),
        (Some("1000"), Some("dave"), "does not match"),
        (Some("1000"), Some("Alice"), "does not match"),
    ] {
        let e = caller_from_sudo(uid, user, &a).unwrap_err();
        assert!(e.contains(why), "{uid:?} {user:?}: {e}");
        assert!(!e.contains("dave") && !e.contains("4242"), "no value echoed: {e}");
    }
    let e = caller_from_sudo(Some("1000"), Some("alice"), &Accounts { groups_fail: true }).unwrap_err();
    assert!(e.contains("groups") && e.contains("try again"), "a failing lookup is not 'no groups': {e}");
}

#[test]
fn claim_and_unclaim_go_through_the_server_by_the_rules_of_the_register() {
    let s = Server::new();
    s.state.core.see("dave", "dave", "", &["other".to_owned()], Surface::Web, now()).unwrap();
    let api = s.api(s.token("ws01"));
    let alice = hostcmd::Caller { login: "alice".into(), groups: vec!["users".into()] };
    let r = hostcmd::claim(&api, "https://place.example.org", "ws01", &alice, "from the host", Some(at(3600))).unwrap();
    assert_eq!((r.holder.as_str(), r.purpose.as_str(), r.until), ("alice", "from the host", Some(at(3600))));
    let hist = s.state.core.history("ws01").unwrap();
    let e = hist.iter().find(|e| e.kind == p_lace::model::EventKind::Reserved).unwrap();
    assert_eq!((e.surface, e.by.as_str()), (Surface::Host, "alice"), "recorded with the surface host");
    // the rules apply to that person as to any other
    let dave = hostcmd::Caller { login: "dave".into(), groups: vec!["other".into()] };
    let e = hostcmd::claim(&api, "https://place.example.org", "ws01", &dave, "", None).unwrap_err();
    assert!(matches!(&e, hostcmd::ClaimError::Refused(m) if m.starts_with("not-allowed:")), "{e:?}");
    let bob = hostcmd::Caller { login: "bob".into(), groups: vec!["users".into()] };
    let e = hostcmd::claim(&api, "https://place.example.org", "ws01", &bob, "", None).unwrap_err();
    assert!(matches!(&e, hostcmd::ClaimError::Refused(m) if m.starts_with("held:")), "{e:?}");
    // naming administrator groups does not let a host release another person's place
    let mallory = hostcmd::Caller { login: "mallory".into(), groups: vec!["site-admins".into(), "users".into()] };
    let e = hostcmd::unclaim(&api, "https://place.example.org", "ws01", &mallory).unwrap_err();
    assert!(matches!(&e, hostcmd::ClaimError::Refused(m) if m.starts_with("unknown-reservation:")), "{e:?}");
    assert_eq!(s.state.core.reservations("ws01").unwrap().len(), 1);
    hostcmd::unclaim(&api, "https://place.example.org", "ws01", &alice).unwrap();
    assert!(s.state.core.reservations("ws01").unwrap().is_empty());
    assert!(matches!(
        hostcmd::unclaim(&api, "https://place.example.org", "ws01", &alice),
        Err(hostcmd::ClaimError::Refused(_))
    ));
    // another resource is out of the token's reach
    let e = hostcmd::claim(&api, "https://x", "ws02", &alice, "", None).unwrap_err();
    assert!(matches!(&e, hostcmd::ClaimError::Refused(m) if m.starts_with("not-allowed:")), "{e:?}");
}

#[test]
fn a_server_that_cannot_be_reached_refuses_the_claim_and_says_which() {
    let s = Server::new();
    let api = s.api(s.token("ws01"));
    api.down.store(true, Ordering::SeqCst);
    let alice = hostcmd::Caller { login: "alice".into(), groups: vec!["users".into()] };
    let e = hostcmd::claim(&api, "https://place.example.org", "ws01", &alice, "", None).unwrap_err();
    let hostcmd::ClaimError::Unreachable(m) = e else { panic!("{e:?}") };
    assert!(m.contains("https://place.example.org") && m.contains("refused"), "{m}");
    assert!(s.state.core.reservations("ws01").unwrap().is_empty(), "nothing was claimed locally either");
}

// --- the commands --------------------------------------------------------------------------------------------------

struct Host {
    s: Server,
    state: tempfile::TempDir,
    cfg: tempfile::TempDir,
    env: HostEnv,
    /// What went to the system log.
    journal: Arc<Mutex<Vec<String>>>,
}

impl Host {
    fn new(vars: &[(&str, &str)]) -> Host {
        let s = Server::new();
        let cfg = dir();
        let path = cfg.path().join("p-lace.toml");
        std::fs::write(&path, "[host]\nserver = \"https://place.example.org\"\ntls_root = \"/etc/p-lace/root.pem\"\nresource = \"ws01\"\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let state = dir();
        let api: Arc<dyn HostApi> = Arc::new(s.api(s.token("ws01")));
        let journal = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&journal);
        let env = HostEnv {
            journal: Some(Arc::new(move |l: &str| sink.lock().unwrap().push(l.to_owned()))),
            vars: Some(vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<_, _>>()),
            api: Some(api),
            accounts: Some(Arc::new(Accounts { groups_fail: false })),
            hostname: Some("ws01.example.org".into()),
            state_dir: Some(state.path().to_owned()),
            sudo: None,
        };
        Host { s, state, cfg, env, journal }
    }

    fn run(&self, args: &[&str]) -> p_lace::cli::Outcome {
        let mut all = vec![
            "place".to_owned(),
            "--config".into(),
            self.cfg.path().join("p-lace.toml").display().to_string(),
            "host".into(),
        ];
        all.extend(args.iter().map(|a| (*a).to_owned()));
        run(all, &Env { now: now(), tz: TimeZone::UTC, actor: None, host: self.env.clone() })
    }
}

#[test]
fn place_host_claim_reserves_for_the_sudo_caller_and_syncs_at_once() {
    let h = Host::new(&[("SUDO_UID", "1000"), ("SUDO_USER", "alice")]);
    let o = h.run(&["claim", "--purpose", "latency tests", "--for", "2h"]);
    assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{o:?}");
    assert!(o.stdout.starts_with("alice holds ws01: alice (alice) since "), "{o:?}");
    assert!(o.stdout.contains(&format!("until {}", at(7200))) && o.stdout.contains(": latency tests"), "{o:?}");
    let copy = read(h.state.path()).expect("the copy was refreshed before the command returned");
    assert_eq!((copy.holders[0].login.as_str(), copy.fetched_at), ("alice", now()));
    let again = h.run(&["claim"]);
    assert_eq!(again.code, 1);
    assert!(again.stderr.starts_with("place: held:"), "{again:?}");
    let un = h.run(&["unclaim"]);
    assert_eq!((un.code, un.stdout.as_str()), (0, "released ws01\n"), "{un:?}");
    assert!(read(h.state.path()).unwrap().holders.is_empty());
    assert_eq!(h.run(&["unclaim"]).code, 1);
}

#[test]
fn claim_without_a_proper_sudo_caller_is_refused() {
    for vars in [
        vec![],
        vec![("SUDO_UID", "1000")],
        vec![("SUDO_UID", "1000"), ("SUDO_USER", "dave")],
        vec![("SUDO_USER", "alice")],
        vec![("SUDO_UID", "4242"), ("SUDO_USER", "alice")],
    ] {
        let h = Host::new(&vars);
        let o = h.run(&["claim"]);
        assert_eq!((o.code, o.stdout.as_str()), (1, ""), "{vars:?}: {o:?}");
        assert!(h.s.state.core.reservations("ws01").unwrap().is_empty());
    }
}

#[test]
fn claim_with_the_server_down_is_refused_naming_the_server() {
    let mut h = Host::new(&[("SUDO_UID", "1000"), ("SUDO_USER", "alice")]);
    h.env.api = Some(Arc::new(Script::new(vec![Err(Unreachable("the connection failed".into()))])));
    let o = h.run(&["claim"]);
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("https://place.example.org") && o.stderr.contains("refused"), "{o:?}");
}

fn fixture(d: &Path, mode: Mode, holders: &[(&str, Option<Timestamp>)], allowed: &[&str], fetched: Timestamp) {
    let f = NoticeFile {
        schema_version: 1,
        resource: "ws01".into(),
        fetched_at: fetched,
        mode,
        exempt_groups: vec!["rt-admins".into()],
        holders: holders
            .iter()
            .map(|(l, u)| NoticeHolder {
                login: (*l).into(),
                name: format!("Name {l}"),
                purpose: "work".into(),
                since: at(-100),
                until: *u,
            })
            .collect(),
        allowed_logins: allowed.iter().map(|s| (*s).to_owned()).collect(),
    };
    write_notice_file(d, &f).unwrap();
}

#[test]
fn place_host_notice_prints_for_logins_that_are_not_allowed() {
    let mut h = Host::new(&[("PAM_USER", "dave"), ("PAM_TYPE", "open_session")]);
    // no copy: nothing
    assert_eq!(h.run(&["notice"]).stdout, "");
    fixture(h.state.path(), Mode::Warn, &[("alice", None)], &["alice", "sharee"], now());
    let o = h.run(&["notice"]);
    assert_eq!(o.code, 0);
    assert!(o.stdout.starts_with("reserved by Name alice (alice) since ") && o.stdout.ends_with(": work\n"), "{o:?}");
    for (user, want_empty) in [("alice", true), ("sharee", true), ("dave", false), ("admin1", false)] {
        h.env.vars.as_mut().unwrap().insert("PAM_USER".into(), user.into());
        assert_eq!(h.run(&["notice"]).stdout.is_empty(), want_empty, "{user}");
    }
    // only when a session opens
    h.env.vars.as_mut().unwrap().insert("PAM_USER".into(), "dave".into());
    h.env.vars.as_mut().unwrap().insert("PAM_TYPE".into(), "close_session".into());
    assert_eq!(h.run(&["notice"]).stdout, "");
    // a copy that cannot be read warns nobody, and the command still succeeds
    h.env.vars.as_mut().unwrap().insert("PAM_TYPE".into(), "open_session".into());
    std::fs::set_permissions(h.state.path().join("reservation.json"), std::fs::Permissions::from_mode(0o666)).unwrap();
    let o = h.run(&["notice"]);
    assert_eq!((o.code, o.stdout.as_str()), (0, ""));
}

#[test]
fn place_host_gate_denies_only_when_sure() {
    let mut h = Host::new(&[("PAM_USER", "dave")]);
    let gate = |h: &Host| h.run(&["gate"]);
    assert_eq!(gate(&h).code, 0, "no copy: free");
    fixture(h.state.path(), Mode::Enforce, &[("alice", None)], &["alice", "sharee"], now());
    let o = gate(&h);
    assert_eq!(o.code, 1, "{o:?}");
    assert!(o.stdout.contains("Name alice") && o.stdout.contains("work"), "{o:?}");
    // the text a greeter shows through `pam_nologin`: what the gate printed, without the line end, written before it exits
    assert_eq!(std::fs::read_to_string(h.state.path().join("refused")).unwrap(), o.stdout.trim_end());
    for (user, code) in [("alice", 0), ("sharee", 0), ("root", 0), ("admin1", 0), ("dave", 1)] {
        h.env.vars.as_mut().unwrap().insert("PAM_USER".into(), user.into());
        assert_eq!(gate(&h).code, code, "{user}");
    }
    // not enforced, stale, free, a copy that cannot be read, no PAM_USER: all let the login go on
    h.env.vars.as_mut().unwrap().insert("PAM_USER".into(), "dave".into());
    fixture(h.state.path(), Mode::Warn, &[("alice", None)], &["alice"], now());
    assert_eq!(gate(&h).code, 0);
    fixture(h.state.path(), Mode::Enforce, &[("alice", None)], &["alice"], at(-901 - 100));
    assert_eq!(gate(&h).code, 0, "stale");
    fixture(h.state.path(), Mode::Enforce, &[], &[], now());
    assert_eq!(gate(&h).code, 0, "free");
    fixture(h.state.path(), Mode::Enforce, &[("alice", None)], &["alice"], now());
    std::fs::set_permissions(h.state.path().join("reservation.json"), std::fs::Permissions::from_mode(0o666)).unwrap();
    assert_eq!(gate(&h).code, 0, "unreadable");
    std::fs::set_permissions(h.state.path().join("reservation.json"), std::fs::Permissions::from_mode(0o644)).unwrap();
    h.env.vars.as_mut().unwrap().remove("PAM_USER");
    assert_eq!(gate(&h).code, 0, "no PAM_USER");
    // groups that cannot be read: an exempt group might apply, so nobody is locked out
    h.env.vars.as_mut().unwrap().insert("PAM_USER".into(), "dave".into());
    h.env.accounts = Some(Arc::new(Accounts { groups_fail: true }));
    assert_eq!(gate(&h).code, 0);
    // a PAM line with something the program does not take
    h.env.accounts = Some(Arc::new(Accounts { groups_fail: false }));
    for sub in ["gate", "notice"] {
        let o = h.run(&["--state-dir", "/run/place", sub, "--no-such-option"]);
        assert_eq!((o.code, o.stdout.as_str(), o.stderr.as_str()), (0, "", ""), "{sub}");
    }
    assert_eq!(h.journal.lock().unwrap().len(), 2);
}

#[test]
fn the_gate_refuses_only_on_a_copy_it_can_trust_to_be_current() {
    let h = Host::new(&[("PAM_USER", "dave")]);
    // The copy's date against the host's clock, with the default stale_after of 15 minutes; a date ahead of it is
    // what a clock that was stepped back leaves.
    for (ahead, current) in [(-901, false), (-900, true), (900, true), (901, false), (86_400, false)] {
        fixture(h.state.path(), Mode::Enforce, &[("alice", None)], &["alice"], at(ahead));
        let gate = h.run(&["gate"]);
        assert_eq!(gate.code, u8::from(current), "gate, {ahead}: {gate:?}");
        let notice = h.run(&["notice"]);
        assert_eq!(notice.stdout.starts_with("reserved by "), current, "notice, {ahead}: {notice:?}");
        let busy = h.run(&["busy"]);
        assert_eq!(busy.code, if current { 3 } else { 4 }, "busy, {ahead}: {busy:?}");
    }
}

#[test]
fn place_host_busy_with_settings_it_cannot_use_answers_unknown() {
    let h = Host::new(&[]);
    fixture(h.state.path(), Mode::Warn, &[], &[], now());
    std::fs::write(h.cfg.path().join("p-lace.toml"), "[host\n").unwrap();
    let o = h.run(&["busy"]);
    assert_eq!((o.code, o.stderr.as_str()), (4, ""), "{o:?}");
    assert!(o.stdout.contains("unknown") && o.stdout.contains("p-lace.toml"), "{o:?}");
    let o = h.run(&["busy", "--fail-open"]);
    assert_eq!((o.code, o.stdout.as_str()), (0, ""), "{o:?}");
    assert!(o.stderr.contains("unknown") && o.stderr.contains("p-lace.toml"), "{o:?}");
}

#[test]
fn a_gate_that_cannot_read_its_settings_lets_everyone_in_and_tells_the_admin() {
    let mut h = Host::new(&[("PAM_USER", "dave"), ("PAM_TYPE", "open_session")]);
    fixture(h.state.path(), Mode::Enforce, &[("alice", None)], &["alice"], now());
    let path = h.cfg.path().join("p-lace.toml");
    let whole = std::fs::read_to_string(&path).unwrap();
    let put = |text: &str, mode: u32| {
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let states: [(&str, &dyn Fn()); 5] = [
        ("not TOML", &|| put("[host\n", 0o644)),
        ("a value it cannot take", &|| put("[host]\nstale_after = \"soon\"\n", 0o644)),
        ("group-writable", &|| put(&whole, 0o664)),
        ("missing", &|| std::fs::remove_file(&path).unwrap()),
        ("cannot be read as a file", &|| {
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(&path).unwrap();
        }),
    ];
    for (what, set_up) in states {
        put(&whole, 0o644);
        set_up();
        for user in ["root", "dave"] {
            h.env.vars.as_mut().unwrap().insert("PAM_USER".into(), user.into());
            h.journal.lock().unwrap().clear();
            let o = h.run(&["gate"]);
            assert_eq!((o.code, o.stdout.as_str(), o.stderr.as_str()), (0, "", ""), "{what}, {user}");
            let said = h.journal.lock().unwrap().clone();
            assert!(said.len() == 1 && said[0].contains(&path.display().to_string()), "{what}: {said:?}");
        }
        // the notice fails no login either, and says nothing of the fault to the person
        let o = h.run(&["notice"]);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{what}");
        assert!(o.stdout.starts_with("reserved by Name alice") && !o.stdout.contains("p-lace.toml"), "{what}: {o:?}");
    }
    // a whole file again: the person who is not let in is refused, and there is nothing to tell
    std::fs::remove_dir(&path).unwrap();
    put(&whole, 0o644);
    h.journal.lock().unwrap().clear();
    assert_eq!(h.run(&["gate"]).code, 1);
    assert!(h.journal.lock().unwrap().is_empty());
}

#[test]
fn place_host_busy_has_its_exit_codes() {
    let h = Host::new(&[]);
    let b = |h: &Host, extra: &[&str]| {
        let mut a = vec!["busy"];
        a.extend_from_slice(extra);
        h.run(&a)
    };
    let o = b(&h, &[]);
    assert_eq!(o.code, 4, "no copy: unknown");
    assert!(o.stdout.contains("unknown"));
    let o = b(&h, &["--fail-open"]);
    assert_eq!((o.code, o.stdout.as_str()), (0, ""));
    assert!(o.stderr.contains("unknown"));
    fixture(h.state.path(), Mode::Warn, &[], &[], now());
    assert_eq!(b(&h, &[]).code, 0);
    fixture(h.state.path(), Mode::Warn, &[("alice", None)], &["alice"], now());
    let o = b(&h, &[]);
    assert_eq!(o.code, 3);
    assert!(
        o.stdout.starts_with("reserved by Name alice (alice)")
            && o.stdout.ends_with('\n')
            && o.stdout.matches('\n').count() == 1,
        "{o:?}"
    );
    fixture(h.state.path(), Mode::Warn, &[("alice", None)], &["alice"], at(-2000));
    assert_eq!(b(&h, &[]).code, 4, "stale");
    assert_eq!(b(&h, &["--fail-open"]).code, 0);
    std::fs::write(h.state.path().join("reservation.json"), "garbage").unwrap();
    let o = b(&h, &[]);
    assert_eq!(o.code, 4, "a copy that cannot be used is unknown");
    assert!(o.stdout.contains("unknown") && !o.stdout.contains("garbage"));
}

// --- install -------------------------------------------------------------------------------------------------------

const SSHD: &str = "# PAM configuration for the Secure Shell service\n@include common-auth\naccount    required     pam_nologin.so\n@include common-account\nsession [success=ok ignore=ignore module_unknown=ignore default=bad]        pam_selinux.so close\n@include common-session\n";
const GDM: &str = "auth    requisite       pam_nologin.so\nauth    required        pam_succeed_if.so user != root quiet_success\naccount required        pam_permit.so\nsession required        pam_unix.so\n";

#[test]
fn install_writes_exactly_its_lines_once_and_uninstall_removes_exactly_them() {
    let root = dir();
    let pam = root.path().join("etc/pam.d");
    std::fs::create_dir_all(&pam).unwrap();
    std::fs::create_dir_all(root.path().join("etc/alternatives")).unwrap();
    for (n, c, m) in [
        ("sshd", SSHD, 0o644),
        ("gdm-password", GDM, 0o600),
        ("gdm-fingerprint", GDM, 0o644),
        ("gdm-smartcard-sssd-or-password", GDM, 0o644),
    ] {
        std::fs::write(pam.join(n), c).unwrap();
        std::fs::set_permissions(pam.join(n), std::fs::Permissions::from_mode(m)).unwrap();
    }
    // Debian's `gdm-smartcard`: a link to the alternatives system, which points at one of the files (absolute, as dpkg
    // makes it: it is read as under the root, never as the host's own)
    std::os::unix::fs::symlink("/etc/alternatives/gdm-smartcard", pam.join("gdm-smartcard")).unwrap();
    std::os::unix::fs::symlink(
        "/etc/pam.d/gdm-smartcard-sssd-or-password",
        root.path().join("etc/alternatives/gdm-smartcard"),
    )
    .unwrap();
    let cfg = HostConfig::default();
    let report = hostcmd::install(root.path(), &cfg, "/usr/bin/place").unwrap();
    // five services (gdm-authd has no file here: said, not written) and the three other files
    assert_eq!(report.len(), 8, "{report:?}");
    assert!(report.iter().any(|l| l.starts_with("skipped") && l.contains("gdm-authd")), "{report:?}");
    assert!(report.iter().any(|l| l.contains("gdm-smartcard-sssd-or-password") && l.contains("through the link")));
    let sshd = std::fs::read_to_string(pam.join("sshd")).unwrap();
    let lines: Vec<&str> = sshd.lines().collect();
    let gate = lines
        .iter()
        .position(|l| l.starts_with("account requisite pam_exec.so stdout quiet /usr/bin/place host gate"))
        .unwrap();
    let first_account = lines.iter().position(|l| l.starts_with("account    required")).unwrap();
    assert!(gate < first_account, "the gate comes before the other account lines: {sshd}");
    assert_eq!(
        lines.last().unwrap(),
        &"session optional pam_exec.so stdout quiet /usr/bin/place host notice # p-lace host"
    );
    assert!(lines.iter().filter(|l| l.contains("# p-lace host")).count() == 2, "sshd keeps its one gate line");
    // every greeter service that logs a person in: the gate, then the text, then the refusal, before the other account
    // lines, and the gate's line without `stdout` (the greeter drops an info message)
    for n in ["gdm-password", "gdm-fingerprint", "gdm-smartcard-sssd-or-password"] {
        let gdm = std::fs::read_to_string(pam.join(n)).unwrap();
        let at =
            gdm.find("account [success=2 default=ignore] pam_exec.so quiet /usr/bin/place host gate # p-lace host\n");
        let at = at.unwrap_or_else(|| panic!("{n}: {gdm}"));
        let tail = &gdm[at..];
        assert!(
            tail.lines().skip(1).take(2).eq([
                "account requisite pam_nologin.so file=/run/place/refused # p-lace host",
                "account requisite pam_deny.so # p-lace host",
            ]),
            "{n}: {gdm}"
        );
        assert!(at < gdm.find("pam_permit").unwrap(), "{n}");
        assert_eq!(gdm.matches("# p-lace host").count(), 4, "{n}: three account lines and the notice");
    }
    assert_eq!(
        std::fs::metadata(pam.join("gdm-password")).unwrap().permissions().mode() & 0o7777,
        0o600,
        "the mode of the file stays"
    );
    // the link is still a link, to the same place, and its file has the lines
    assert_eq!(
        std::fs::read_link(pam.join("gdm-smartcard")).unwrap().to_str(),
        Some("/etc/alternatives/gdm-smartcard")
    );
    // the other files
    let desktop = std::fs::read_to_string(root.path().join("etc/xdg/autostart/place-notice.desktop")).unwrap();
    assert!(desktop.contains("Exec=/usr/bin/place host notice --desktop") && desktop.contains("NoDisplay=true"));
    let unit = std::fs::read_to_string(root.path().join("etc/systemd/system/p-lace-host.service")).unwrap();
    assert!(unit.contains("ExecStart=/usr/bin/place host sync") && unit.contains("ReadWritePaths=/run/place"));
    assert_eq!(
        std::fs::read_to_string(root.path().join("etc/tmpfiles.d/p-lace.conf")).unwrap().lines().last().unwrap(),
        "d /run/place 0755 root root -"
    );
    for f in [
        "etc/xdg/autostart/place-notice.desktop",
        "etc/systemd/system/p-lace-host.service",
        "etc/tmpfiles.d/p-lace.conf",
    ] {
        assert_eq!(std::fs::metadata(root.path().join(f)).unwrap().permissions().mode() & 0o7777, 0o644, "{f}");
    }
    // idempotent
    hostcmd::install(root.path(), &cfg, "/usr/bin/place").unwrap();
    assert_eq!(std::fs::read_to_string(pam.join("sshd")).unwrap(), sshd);
    let greeter = std::fs::read_to_string(pam.join("gdm-password")).unwrap();
    // a host installed by an earlier release: the one gate line, with `stdout`, is replaced by the stack, not doubled
    let old = GDM.replacen(
        "account required",
        "account requisite pam_exec.so stdout quiet /usr/bin/place host gate # p-lace host\naccount required",
        1,
    ) + "session optional pam_exec.so stdout quiet /usr/bin/place host notice # p-lace host\n";
    std::fs::write(pam.join("gdm-password"), old).unwrap();
    hostcmd::install(root.path(), &cfg, "/usr/bin/place").unwrap();
    assert_eq!(std::fs::read_to_string(pam.join("gdm-password")).unwrap(), greeter);
    // and a host with the gate line without `stdout`, which told a refused person nothing: replaced, not doubled
    let old = sshd.replace("stdout quiet /usr/bin/place host gate", "quiet /usr/bin/place host gate");
    assert_ne!(old, sshd);
    std::fs::write(pam.join("sshd"), old).unwrap();
    hostcmd::install(root.path(), &cfg, "/usr/bin/place").unwrap();
    assert_eq!(std::fs::read_to_string(pam.join("sshd")).unwrap(), sshd);
    // uninstall: the original files, byte for byte, and the other files gone
    let out = hostcmd::uninstall(root.path(), &cfg).unwrap();
    assert_eq!(out.len(), 7, "{out:?}");
    assert_eq!(std::fs::read_to_string(pam.join("sshd")).unwrap(), SSHD);
    for n in ["gdm-password", "gdm-fingerprint", "gdm-smartcard-sssd-or-password"] {
        assert_eq!(std::fs::read_to_string(pam.join(n)).unwrap(), GDM, "{n}");
    }
    assert!(std::fs::symlink_metadata(pam.join("gdm-smartcard")).unwrap().file_type().is_symlink());
    for f in [
        "etc/xdg/autostart/place-notice.desktop",
        "etc/systemd/system/p-lace-host.service",
        "etc/tmpfiles.d/p-lace.conf",
    ] {
        assert!(!root.path().join(f).exists(), "{f}");
    }
    assert!(hostcmd::uninstall(root.path(), &cfg).unwrap().is_empty(), "nothing to remove the second time");
    // a different binary, and a missing PAM service file is skipped and said
    std::fs::remove_file(pam.join("gdm-password")).unwrap();
    let r = hostcmd::install(root.path(), &cfg, "/opt/place/bin/place").unwrap();
    assert!(r.iter().any(|l| l.starts_with("skipped") && l.contains("gdm-password")), "{r:?}");
    assert!(std::fs::read_to_string(pam.join("sshd")).unwrap().contains("/opt/place/bin/place host gate"));
    assert!(
        std::fs::read_to_string(root.path().join("etc/systemd/system/p-lace-host.service"))
            .unwrap()
            .contains("ExecStart=/opt/place/bin/place host sync")
    );
}

#[test]
fn install_through_the_command_line_and_the_pam_services_come_from_the_settings() {
    let h = Host::new(&[]);
    let root = dir();
    std::fs::create_dir_all(root.path().join("etc/pam.d")).unwrap();
    std::fs::write(root.path().join("etc/pam.d/sshd"), SSHD).unwrap();
    std::fs::write(root.path().join("etc/pam.d/cron"), "account required pam_permit.so\n").unwrap();
    let o = h.run(&["install", "--root", &root.path().display().to_string()]);
    assert_eq!(o.code, 0, "{o:?}");
    assert!(o.stdout.contains("systemctl daemon-reload"));
    assert!(std::fs::read_to_string(root.path().join("etc/pam.d/sshd")).unwrap().contains("host gate"));
    // never a service that is not named: cron, sudo, su and the console login must not be gated
    assert_eq!(
        std::fs::read_to_string(root.path().join("etc/pam.d/cron")).unwrap(),
        "account required pam_permit.so\n"
    );
    assert_eq!(h.run(&["uninstall", "--root", &root.path().display().to_string()]).code, 0);
    assert_eq!(std::fs::read_to_string(root.path().join("etc/pam.d/sshd")).unwrap(), SSHD);
}

// --- the token file, the server's name, the host's name ------------------------------------------------------------

#[test]
fn the_token_file_is_a_secret_and_the_token_is_never_in_an_error() {
    let d = dir();
    let p = d.path().join("host-token");
    let token = format!("place_{}", "ab".repeat(32));
    std::fs::write(&p, format!("{token}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(hostcmd::read_token(&p).unwrap(), token);
    for m in [0o644, 0o640, 0o604, 0o666] {
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(m)).unwrap();
        let e = hostcmd::read_token(&p).unwrap_err();
        assert!(e.contains("host-token") && !e.contains(&token), "{m:o}: {e}");
    }
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
    for bad in ["SECRET-not-a-token", "place_ with space", "", "place_x\nplace_y"] {
        std::fs::write(&p, bad).unwrap();
        let e = hostcmd::read_token(&p).unwrap_err();
        assert!(e.contains("host-token") && !e.contains("SECRET"), "{bad:?}: {e}");
    }
    assert!(hostcmd::read_token(&d.path().join("missing")).is_err());
}

fn root_pem() -> String {
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.self_signed(&key).unwrap().pem()
}

#[test]
fn the_token_goes_only_where_the_workspace_rule_allows() {
    let t = || "place_x".to_owned();
    let pem = root_pem();
    // https with a DNS name and the site's root; plain http only to a strict loopback literal
    for ok in ["https://place.example.org", "https://place.example.org:8443/", "https://place.example.org/place"] {
        assert!(hostcmd::UreqApi::new(ok, t(), Some(&pem)).is_ok(), "{ok}");
    }
    for ok in ["http://127.0.0.1:8470", "http://127.1.2.3", "http://[::1]:8470"] {
        assert!(hostcmd::UreqApi::new(ok, t(), None).is_ok(), "{ok}");
    }
    // everything else is refused, and no error holds the URL or the token
    for bad in [
        "http://localhost:8470", // a name: needs https
        "http://place.example.org",
        "http://10.0.0.1",
        "http://127.0.0.1.evil.org",
        "http://0x7f.1",    // not a strict dotted literal
        "https://10.0.0.1", // never an IP literal off loopback
        "https://[2001:db8::1]",
        "https://place.example.org@evil.example",
        "https://user:pw@place.example.org",
        "https://place.example.org/#x",
        "https://place.example.org/a b",
        "https://pla\u{e7}e.example.org",
        "https://place.example.org\n",
        "ftp://x",
        "place.example.org",
        "",
    ] {
        let e = hostcmd::UreqApi::new(bad, t(), Some(&pem)).err().unwrap_or_default();
        assert!(
            e.starts_with("host.server:") && !e.contains("evil") && !e.contains("place_x") && !e.contains("pw"),
            "{bad:?}: {e}"
        );
    }
    // https needs a root, and it must be one certificate
    let e = hostcmd::UreqApi::new("https://place.example.org", t(), None).err().unwrap();
    assert!(e.contains("host.tls_root") && e.contains("required"), "{e}");
    for junk in ["", "SECRETJUNK", "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"] {
        let e = hostcmd::UreqApi::new("https://place.example.org", t(), Some(junk)).err().unwrap();
        assert!(e.starts_with("host.tls_root:") && !e.contains("AAAA") && !e.contains("SECRETJUNK"), "{e}");
    }
    // a root given for a loopback http server is not used (there is no TLS there)
    assert!(hostcmd::UreqApi::new("http://127.0.0.1:8470", t(), Some("junk")).is_ok());
}

#[test]
fn the_root_certificate_file_is_read_under_the_settings_rules() {
    let d = dir();
    let p = d.path().join("root.pem");
    std::fs::write(&p, root_pem()).unwrap();
    for (mode, ok) in [(0o644, true), (0o600, true), (0o664, false), (0o666, false), (0o646, false)] {
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        let r = hostcmd::read_tls_root(&p);
        assert_eq!(r.is_ok(), ok, "{mode:o}: {r:?}");
        if let Err(e) = r {
            assert!(e.contains("root.pem"), "names the file: {e}");
        }
    }
    assert!(hostcmd::read_tls_root(&d.path().join("missing.pem")).is_err());
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::write(&p, vec![b'x'; 100_000]).unwrap();
    assert!(hostcmd::read_tls_root(&p).is_err(), "too large");
}

#[test]
fn the_commands_refuse_an_https_server_without_a_root_and_a_server_off_the_rule() {
    let mut h = Host::new(&[]);
    h.env.api = None; // the real construction: from the settings
    let cfgpath = h.cfg.path().join("p-lace.toml");
    let write = |server: &str, extra: &str| {
        std::fs::write(&cfgpath, format!("[host]\nserver = \"{server}\"\nresource = \"ws01\"\n{extra}")).unwrap();
    };
    write("https://place.example.org", "");
    let o = h.run(&["sync", "--once"]);
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("host.tls_root") && o.stderr.contains("required"), "{o:?}");
    write("http://localhost:8470", "");
    let o = h.run(&["sync", "--once"]);
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("host.server"), "{o:?}");
    // a root that is not a certificate, from a file others can write, and one that is fine (then the missing token file is next)
    let pem = h.cfg.path().join("root.pem");
    std::fs::write(&pem, "junk").unwrap();
    std::fs::set_permissions(&pem, std::fs::Permissions::from_mode(0o644)).unwrap();
    let tok = h.cfg.path().join("tok");
    std::fs::write(&tok, format!("place_{}", "ab".repeat(32))).unwrap();
    std::fs::set_permissions(&tok, std::fs::Permissions::from_mode(0o600)).unwrap();
    write(
        "https://place.example.org",
        &format!("tls_root = \"{}\"\ntoken_file = \"{}\"\n", pem.display(), tok.display()),
    );
    let o = h.run(&["sync", "--once"]);
    assert!(o.stderr.contains("host.tls_root") && !o.stderr.contains("junk"), "{o:?}");
    std::fs::write(&pem, root_pem()).unwrap();
    let o = h.run(&["sync", "--once"]);
    // a good root and token: it tries the network, which is not there (a name that does not resolve or a refused connection)
    assert_eq!(o.code, 1, "{o:?}");
    assert!(o.stderr.contains("cannot reach the server"), "{o:?}");
    std::fs::set_permissions(&pem, std::fs::Permissions::from_mode(0o666)).unwrap();
    let o = h.run(&["sync", "--once"]);
    assert!(o.stderr.contains("root.pem"), "{o:?}");
}

#[test]
fn this_hosts_resource() {
    let mut cfg = HostConfig::default();
    let name = |n: &str| -> Option<String> { Some(n.to_owned()) };
    assert_eq!(hostcmd::resource_name(&cfg, &|| name("WS01.example.org")).unwrap(), "ws01");
    assert_eq!(hostcmd::resource_name(&cfg, &|| name("rt03")).unwrap(), "rt03");
    assert!(hostcmd::resource_name(&cfg, &|| name("bad_host!")).is_err());
    assert!(hostcmd::resource_name(&cfg, &|| None).is_err());
    cfg.resource = "gpu1".into();
    assert_eq!(hostcmd::resource_name(&cfg, &|| name("other")).unwrap(), "gpu1");
}

// --- place reserve and release on a host ---------------------------------------------------------------------------

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    p_ermit::spawn::stand_in::write(&p, body, 0o755);
    p
}

#[test]
fn reserve_and_release_on_a_host_run_the_helper_through_sudo() {
    let uid = p_ermit::peer::own_uid();
    let Some(login) = p_ermit::peer::account_of(uid) else {
        eprintln!("SKIPPED: this uid has no account");
        assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none());
        return;
    };
    let d = dir();
    let log = d.path().join("sudo.log");
    let cfg = d.path().join("p-lace.toml");
    // a sudo that does what sudo does for this purpose: records its arguments, sets SUDO_UID and SUDO_USER, runs the program
    let sudo = write_script(
        d.path(),
        "sudo",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nshift\nshift\nSUDO_UID={uid} SUDO_USER={login} exec '{}' --config '{}' \"$@\"\n",
            log.display(),
            env!("CARGO_BIN_EXE_place"),
            cfg.display()
        ),
    );
    // a server that nobody listens on: the helper must refuse and say which server
    std::fs::write(&cfg, "[host]\nserver = \"http://127.0.0.1:1\"\nresource = \"ws01\"\nstate_dir_is_not_a_key = 1\n")
        .unwrap();
    std::fs::set_permissions(&cfg, std::fs::Permissions::from_mode(0o644)).unwrap();
    // with the stand-in for sudo, so that a refusal that failed to come would not run the person's own `sudo`
    let mut stand_in = Env { now: now(), tz: TimeZone::UTC, actor: None, ..Env::process() };
    stand_in.host.sudo = Some(sudo.clone());
    let bad = run(["place", "--config", &cfg.display().to_string(), "reserve"], &stand_in);
    assert_eq!(bad.code, 1, "an unknown key in the settings is refused: {bad:?}");
    let tokfile = d.path().join("host-token");
    std::fs::write(&tokfile, format!("place_{}\n", "cd".repeat(32))).unwrap();
    std::fs::set_permissions(&tokfile, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(
        &cfg,
        format!(
            "[host]\nserver = \"http://127.0.0.1:1\"\nresource = \"ws01\"\ntoken_file = \"{}\"\n",
            tokfile.display()
        ),
    )
    .unwrap();
    let mut env = Env { now: now(), tz: TimeZone::UTC, actor: None, ..Env::process() };
    env.host.sudo = Some(sudo);
    env.host.vars = Some(BTreeMap::from([("PLACE_BINARY".to_owned(), env!("CARGO_BIN_EXE_place").to_owned())]));
    let args = |extra: &[&str]| {
        let mut a = vec!["place".to_owned(), "--config".into(), cfg.display().to_string()];
        a.extend(extra.iter().map(|s| (*s).to_owned()));
        a
    };
    let o = run(args(&["reserve", "--purpose", "latency", "--for", "1h"]), &env);
    assert_eq!(o.code, 1, "{o:?}");
    assert!(o.stderr.contains("cannot reach the server http://127.0.0.1:1") && o.stderr.contains("refused"), "{o:?}");
    let o = run(args(&["release"]), &env);
    assert_eq!(o.code, 1, "{o:?}");
    let logged = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = logged.lines().collect();
    assert_eq!(lines.len(), 2, "{logged}");
    assert!(
        lines[0].starts_with(&format!("-n {} host claim --purpose latency --until ", env!("CARGO_BIN_EXE_place"))),
        "{logged}"
    );
    assert!(lines[1] == format!("-n {} host unclaim", env!("CARGO_BIN_EXE_place")), "{logged}");
    // argv after the program's path (which may contain anything, a login name too) names no user
    for line in &lines {
        let after = line
            .strip_prefix(&format!("-n {} ", env!("CARGO_BIN_EXE_place")))
            .unwrap_or_else(|| panic!("unexpected sudo line: {line}"));
        assert!(after.starts_with("host claim") || after == "host unclaim", "{after}");
        assert!(!after.split_whitespace().any(|a| a.contains(login.as_str())), "argv names no user: {after}");
    }
    // --holder is the administrator's, through the server
    assert_eq!(run(args(&["release", "ws01", "--holder", "x"]), &env).code, 2);
    // an explicit resource is passed on; and without a host configuration an id is needed
    run(args(&["reserve", "ws02"]), &env);
    assert!(std::fs::read_to_string(&log).unwrap().lines().last().unwrap().contains("host claim ws02 "));
    let plain = d.path().join("plain.toml");
    std::fs::write(&plain, "").unwrap();
    std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
    let o = run(
        [
            "place",
            "--config",
            &plain.display().to_string(),
            "--socket",
            &d.path().join("none").display().to_string(),
            "reserve",
        ],
        &Env { now: now(), tz: TimeZone::UTC, actor: None, ..Env::process() },
    );
    assert_eq!(o.code, 2, "{o:?}");
}
