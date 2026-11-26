//! The change socket on a real Unix socket: its file, and who it serves. (A short directory as in `daemon.rs`; where
//! the sandbox refuses the bind with EPERM a test says SKIPPED, and fails when PLAYER_TESTS_STRICT is set.) No test
//! here spawns a process: on macOS a child spawned while another thread binds inherits the listener.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use p_ermit::peer::{account_groups, account_id, account_of, group_id, own_gid, own_uid};
use p_layer::config::ChangeAccess;
use p_layer::server::{AppState, bind_change, change_socket_path, run, serve_change};
use p_layer::view::Sampler;
use p_roc::Root;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::watch;

fn socket_dir() -> Option<tempfile::TempDir> {
    let dir = [PathBuf::from("/tmp/claude"), PathBuf::from("/tmp"), std::env::temp_dir()]
        .into_iter()
        .filter(|d| d.is_dir())
        .find_map(|d| {
            tempfile::Builder::new().prefix("pc").tempdir_in(d).ok().filter(|t| t.path().as_os_str().len() <= 80)
        })?;
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    Some(dir)
}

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
    for change in [None, Some(ChangeAccess { uid: own_uid(), gid })] {
        let Some(dir) = socket_dir().or_else(|| skipped("cannot make a directory for a Unix socket")) else { return };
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
        let expected = change.map(|c| (own_uid(), c.gid, 0o660));
        assert_eq!(*seen.lock().unwrap(), Some(expected), "{change:?}");
        assert!(!sock.exists() && !change_sock.exists(), "{change:?}: a socket file is left");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_configured_account_is_admitted_and_refused_every_act_as_not_built() {
    let Some(dir) = socket_dir().or_else(|| skipped("cannot make a directory for a Unix socket")) else { return };
    let path = dir.path().join("change.sock");
    let Some(listener) = bound(&path, own_gid()) else { return };
    let (_stop, rx) = watch::channel(false);
    tokio::spawn(serve_change(listener, own_uid(), rx));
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
    let Some(dir) = socket_dir().or_else(|| skipped("cannot make a directory for a Unix socket")) else { return };
    let path = dir.path().join("change.sock");
    let Some(listener) = bound(&path, own_gid()) else { return };
    let (_stop, rx) = watch::channel(false);
    tokio::spawn(serve_change(listener, other_account(), rx));
    let mut stream = UnixStream::connect(&path).await.unwrap();
    let _ = stream.write_all(b"GET /api/host HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n").await;
    let mut answer = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut answer)).await;
    assert!(read.is_ok(), "the connection was neither answered nor closed");
    assert!(answer.is_empty(), "{}", String::from_utf8_lossy(&answer));
}
