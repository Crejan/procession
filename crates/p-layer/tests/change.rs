//! The change socket on a real Unix socket: its file, who it serves, and `POST /act` on a fixture root. (A short directory as in `daemon.rs`; where
//! the sandbox refuses the bind with EPERM a test says SKIPPED, and fails when PLAYER_TESTS_STRICT is set.) No test
//! here spawns a process: on macOS a child spawned while another thread binds inherits the listener.

mod socket_dir;

#[path = "../src/guard.rs"]
mod guard;

use guard::HANG_GUARD;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use p_ermit::peer::{account_groups, account_id, account_of, group_id, own_gid, own_uid};
use p_layer::config::{ChangeAccess, Config};
use p_layer::engine::Engine;
use p_layer::person;
use p_layer::server::{
    AppState, ChangeSocket, bind_change, bind_unix, change_socket_path, run, serve_change, serve_unix,
};
use p_layer::view::Sampler;
use p_roc::Root;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::watch;

fn skipped<T>(why: &str) -> Option<T> {
    eprintln!("SKIPPED: {why}");
    assert!(std::env::var_os("PLAYER_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
    None
}

/// One of this account's groups, not its primary one where it has another, so that the chown changes something
/// on Linux too (there a new file already has the primary group). Never gid 0.
fn own_other_group() -> u32 {
    let others = account_of(own_uid()).and_then(|login| account_groups(&login, own_gid()).ok()).unwrap_or_default();
    others
        .iter()
        .filter_map(|name| group_id(name).ok().flatten())
        .find(|gid| *gid != 0 && *gid != own_gid())
        .unwrap_or(own_gid())
}

/// An existing account that is neither this one nor root, on macOS and on Linux.
fn other_account() -> u32 {
    ["nobody", "daemon"]
        .into_iter()
        .find_map(|name| account_id(name).ok().flatten().filter(|uid| *uid != 0 && *uid != own_uid()))
        .expect("nobody or daemon")
}

/// An engine on an empty fixture tree under `dir`, with no `user_group`: nobody is entitled.
fn engine(dir: &Path) -> Arc<Engine<person::System>> {
    let root = Root::new(dir.join("proc"), dir.join("sys"), dir.join("dev"));
    Arc::new(Engine::new(&Config::default(), person::System, root, dir.join("p-usher.toml")))
}

fn bound(path: &Path, gid: u32) -> Option<tokio::net::UnixListener> {
    match bind_change(path, gid) {
        Ok(listener) => Some(listener),
        Err(e) if e.raw_os_error() == Some(1) => skipped(&format!("cannot bind a Unix socket here: {e}")),
        Err(e) => panic!("bind_change {}: {e}", path.display()),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_change_socket_is_bound_only_when_asked_with_its_group_and_0660_and_removed_on_stop() {
    let gid = own_other_group();
    for access in [None, Some(ChangeAccess { uid: own_uid(), gid })] {
        let dir = socket_dir::make("pc");
        let change = access.map(|access| ChangeSocket { access, engine: engine(dir.path()), manage: None });
        let sock = dir.path().join("p-layer.sock");
        let change_sock = change_socket_path(&sock);
        let sampler = Sampler::new(
            Root::new(dir.path().join("proc"), dir.path().join("sys"), dir.path().join("dev")),
            Duration::from_millis(50),
        );
        let state = Arc::new(AppState::new(sampler, Duration::from_millis(100)));
        let seen = Arc::new(Mutex::new(None));
        let stop = {
            let (seen, change_sock) = (Arc::clone(&seen), change_sock.clone());
            async move {
                let m = fs::symlink_metadata(&change_sock).ok();
                *seen.lock().unwrap() = Some(m.map(|m| (m.uid(), m.gid(), m.mode() & 0o7777)));
            }
        };
        if let Err(e) = run(state, &sock, change, None, stop).await {
            assert!(e.contains("os error 1)"), "{e}");
            skipped::<()>(&e);
            return;
        }
        let expected = access.map(|c| (own_uid(), c.gid, 0o660));
        assert_eq!(*seen.lock().unwrap(), Some(expected), "{access:?}");
        assert!(!sock.exists() && !change_sock.exists(), "{access:?}: a socket file is left");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_configured_account_is_admitted_and_a_path_other_than_act_is_not_built() {
    let dir = socket_dir::make("pc");
    let path = dir.path().join("change.sock");
    let Some(listener) = bound(&path, own_gid()) else { return };
    let (_stop, rx) = watch::channel(false);
    tokio::spawn(serve_change(listener, own_uid(), engine(dir.path()), rx));
    for (method, route) in [("GET", "/api/host"), ("POST", "/api/changes"), ("GET", "/ws")] {
        let stream = UnixStream::connect(&path).await.unwrap();
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.unwrap();
        tokio::spawn(conn);
        let req = hyper::Request::builder().method(method).uri(route).header("host", "localhost");
        let resp = sender.send_request(req.body(Empty::<Bytes>::new()).unwrap()).await.unwrap();
        let status = resp.status();
        let body: serde_json::Value =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert!(status.is_client_error(), "{method} {route}: {status}");
        assert_eq!(body["error"]["check"], "not_built", "{method} {route}: {body}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_account_is_dropped_without_a_word() {
    let dir = socket_dir::make("pc");
    let path = dir.path().join("change.sock");
    let Some(listener) = bound(&path, own_gid()) else { return };
    let (_stop, rx) = watch::channel(false);
    tokio::spawn(serve_change(listener, other_account(), engine(dir.path()), rx));
    let mut stream = UnixStream::connect(&path).await.unwrap();
    let _ = stream.write_all(b"GET /api/host HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n").await;
    let mut answer = Vec::new();
    let read = tokio::time::timeout(HANG_GUARD, stream.read_to_end(&mut answer)).await;
    assert!(read.is_ok(), "the connection was neither answered nor closed");
    assert!(answer.is_empty(), "{}", String::from_utf8_lossy(&answer));
}

/// One raw request on its own connection; the status and the JSON body of the answer, read to the close.
async fn exchange(path: &Path, request: &[u8]) -> (u16, serde_json::Value) {
    let mut stream = UnixStream::connect(path).await.unwrap();
    stream.write_all(request).await.unwrap();
    let mut answer = Vec::new();
    tokio::time::timeout(HANG_GUARD, stream.read_to_end(&mut answer)).await.expect("the answer and the close").unwrap();
    let text = String::from_utf8(answer).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or_else(|| panic!("no head: {text}"));
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or_else(|| panic!("no status: {head}"));
    (status, serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}")))
}

fn post_act(body: &[u8]) -> Vec<u8> {
    let head = format!(
        "POST /act HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_act_is_answered_with_the_refusals_class_and_an_oversized_body_with_413() {
    let dir = socket_dir::make("pc");
    let path = dir.path().join("change.sock");
    let Some(listener) = bound(&path, own_gid()) else { return };
    let (_stop, rx) = watch::channel(false);
    tokio::spawn(serve_change(listener, own_uid(), engine(dir.path()), rx));
    let login = account_of(own_uid()).expect("this account's login");
    let act = serde_json::json!({
        "schema_version": 1, "login": login, "call_id": "3f1c2a4e-9b7d-4c2e-8f10-2a3b4c5d6e7f", "tgid": 4242,
        "tid": 4243, "start_time": 987_654, "comm": "worker", "knob": "nice", "from": 0, "to": 5,
    });
    let (status, body) = exchange(&path, &post_act(act.to_string().as_bytes())).await;
    assert_eq!(status, 422, "{body}");
    assert_eq!(body["error"]["check"], "person_not_entitled", "{body}");
    assert_eq!(body["error"]["class"], "refused/not-allowed", "{body}");

    let (status, body) = exchange(&path, &post_act(&vec![b' '; p_layer::act::MAX_BODY_BYTES + 1])).await;
    assert_eq!((status, body["error"]["check"].as_str()), (413, Some("too_large")), "{body}");
}

/// The view socket of a daemon with the change routes and the unit routes (its helper is no program), in `dir`; it
/// serves while the sender is kept.
fn view_socket(dir: &Path) -> Option<(std::path::PathBuf, watch::Sender<bool>)> {
    let path = dir.join("p-layer.sock");
    let listener = match bind_unix(&path) {
        Ok(listener) => listener,
        Err(e) if e.raw_os_error() == Some(1) => return skipped(&format!("cannot bind a Unix socket here: {e}")),
        Err(e) => panic!("bind_unix: {e}"),
    };
    let root = Root::new(dir.join("proc"), dir.join("sys"), dir.join("dev"));
    let state = AppState::new(Sampler::new(root, Duration::from_millis(50)), Duration::from_millis(50));
    let (stop, rx) = watch::channel(false);
    tokio::spawn(serve_unix(Arc::new(state.with_changes(engine(dir)).with_units("/nonexistent-helper")), listener, rx));
    Some((path, stop))
}

/// S1 A: what a forwarded port carries is bytes, so a change comes only on a connection whose first message passed a
/// file descriptor. The same request without one is refused before the engine is asked; the views and the list of
/// changes need none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_on_the_view_socket_needs_a_descriptor_passed_with_its_first_message() {
    use p_layer::client;
    let dir = socket_dir::make("pc");
    let Some((path, _stop)) = view_socket(dir.path()) else { return };
    let timeout = HANG_GUARD;
    tokio::task::spawn_blocking(move || {
        let body = r#"{"nice":5}"#;
        let route = "/api/threads/4243/tuning";
        let without = client::post(&path, route, body, timeout).unwrap();
        assert_eq!((without.status, without.check().as_str()), (403, "descriptor"), "{}", without.body);
        let with = client::post_change(&path, route, body, timeout).unwrap();
        assert_eq!(with.status, 422, "{}", with.body);
        assert_ne!(with.check(), "descriptor", "{}", with.body);
        let irq_body = r#"{"cpus":"0"}"#;
        let irq = "/api/irqs/45/affinity";
        let without = client::post(&path, irq, irq_body, timeout).unwrap();
        assert_eq!((without.status, without.check().as_str()), (403, "descriptor"), "{}", without.body);
        let with = client::post_change(&path, irq, irq_body, timeout).unwrap();
        assert_ne!(with.check(), "descriptor", "{}", with.body);
        let revert = client::post(&path, "/api/changes/3f1c2a4e-9b7d/revert", "", timeout).unwrap();
        assert_eq!((revert.status, revert.check().as_str()), (403, "descriptor"), "{}", revert.body);
        let list = client::get(&path, "/api/changes", timeout).unwrap();
        assert_eq!(list.status, 200, "{}", list.body);
    })
    .await
    .unwrap();
}

/// A unit act (a verb, a tuning, a debug wrapper and its removal) needs the descriptor, and then a person in
/// `user_group` or an administrator. The engine here has no `user_group`, and the helper is no program: a refusal
/// `person_not_entitled` shows the check came before the user manager was asked. Logs are a view and need neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_unit_act_needs_a_descriptor_and_user_group() {
    use p_layer::client;
    let dir = socket_dir::make("pc");
    let Some((path, _stop)) = view_socket(dir.path()) else { return };
    let timeout = HANG_GUARD;
    tokio::task::spawn_blocking(move || {
        let unit = "/api/units/plws/demo.service";
        let acts = [
            (format!("{unit}/start"), ""),
            (format!("{unit}/enable"), ""),
            (format!("{unit}/tuning"), r#"{"nice":5}"#),
            (format!("{unit}/debug"), r#"{"preset":"strace"}"#),
        ];
        for (route, body) in &acts {
            let without = client::post(&path, route, body, timeout).unwrap();
            assert_eq!((without.status, without.check().as_str()), (403, "descriptor"), "{route}: {}", without.body);
            let with = client::post_change(&path, route, body, timeout).unwrap();
            assert_eq!((with.status, with.check().as_str()), (422, "person_not_entitled"), "{route}: {}", with.body);
        }
        let clear = client::delete_change(&path, &format!("{unit}/debug"), timeout).unwrap();
        assert_eq!((clear.status, clear.check().as_str()), (422, "person_not_entitled"), "{}", clear.body);
        let logs = client::get(&path, &format!("{unit}/logs"), timeout).unwrap();
        assert_ne!(logs.check(), "person_not_entitled", "{}", logs.body);
    })
    .await
    .unwrap();
}
