#![cfg(feature = "testing")]
//! The SFTP backend against a real `sshd` on a port of its own, run as the person running the test (no root, nothing
//! installed, no file outside the temporary directory). Not part of the default test run (it needs the `engine-rustic`
//! feature, an `sshd`, `ssh`, `ssh-keygen` and `ssh-agent`):
//!
//! `PRESERVE_REQUIRE_SSHD=1 cargo test -p p-reserve-core --features testing --offline --test sftp`
//!
//! Where a test cannot run (no `sshd`, no local TCP port) it says SKIPPED and does nothing; with
//! `PRESERVE_REQUIRE_SSHD=1` in the environment not running is a failure, so that a pass means it ran.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::ops::Deref;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use p_ermit::xpc::{Connection, End, Event, Handler};
use p_reserve_core::Outcome;
use p_reserve_core::engine::Engine;
use p_reserve_core::guard::{HANG_GUARD, within};
use p_reserve_core::relay::{self, Relay};
use p_reserve_core::rustic::{Reprovisioned, RusticEngine, reprovision_sftp};
use p_reserve_core::sftp::{SftpBackend, SftpFailure, SftpOptions};
use p_reserve_core::testing;
use rustic_core::{
    BackupOptions, ConfigOptions, Credentials, FileType, Id, KeyOptions, PathList, ReadBackend, Repository,
    RepositoryBackends, RepositoryOptions, SnapshotOptions, WriteBackend,
};

const PASSWORD: &str = "sftp-test-password";

fn skipped(why: &str) -> bool {
    eprintln!("SKIPPED sftp test: {why}");
    assert!(
        std::env::var_os("PRESERVE_REQUIRE_SSHD").is_none(),
        "PRESERVE_REQUIRE_SSHD is set, and an sftp test could not run: {why}"
    );
    true
}

fn run(command: &mut Command) -> std::process::Output {
    let out = command.stdin(Stdio::null()).output().expect("run");
    assert!(out.status.success(), "{command:?}: {}", String::from_utf8_lossy(&out.stderr));
    out
}

/// A child that is killed and reaped when the test ends, however it ends.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// An `ssh-agent` on `socket` that holds `key`.
fn agent(socket: &Path, key: &Path) -> Reaped {
    let agent = Command::new("ssh-agent")
        .arg("-D")
        .arg("-a")
        .arg(socket)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("ssh-agent");
    let mut agent = Reaped(agent);
    // The path is there before `ssh-agent` listens on it, and `ssh-add` does not try again: its first line, which it
    // prints once it listens, is waited for.
    let said = agent.0.stdout.take().expect("piped");
    let (line, _said) = within("ssh-agent says where it listens", move || {
        let (mut said, mut line) = (BufReader::new(said), String::new());
        said.read_line(&mut line).expect("ssh-agent's output");
        (line, said)
    });
    assert!(line.starts_with("SSH_AUTH_SOCK="), "ssh-agent did not listen on its socket: {line:?}");
    run(Command::new("ssh-add").arg(key).env("SSH_AUTH_SOCK", socket));
    agent
}

fn keygen(file: &Path) {
    run(Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"]).arg(file));
}

/// A running [`testing::Sshd`] and the temporary directory it lives in.
struct Server {
    sshd: testing::Sshd,
    dir: tempfile::TempDir,
}

impl Deref for Server {
    type Target = testing::Sshd;

    fn deref(&self) -> &testing::Sshd {
        &self.sshd
    }
}

impl Server {
    fn start() -> Option<Server> {
        let dir = tempfile::tempdir().expect("tempdir");
        // the session starts in a directory of the test's own, not in the home of the person running it
        let login = dir.path().join("login");
        fs::create_dir(&login).expect("login directory");
        match testing::Sshd::start(dir.path(), Some(&login)) {
            Ok(sshd) => Some(Server { sshd, dir }),
            Err(why) => {
                skipped(&why);
                None
            }
        }
    }

    /// The temporary directory by its real name. A backup records the real path of its tree, and a snapshot is read by
    /// that path: where the temporary directory is reached through a link (`/tmp` and `/var` are links on a Mac), the
    /// tree named through the directory's own path would not be found in the snapshot.
    fn real_root(&self) -> PathBuf {
        self.dir.path().canonicalize().expect("real path of the temporary directory")
    }

    /// Options for a repository in `repo` (a path on this machine, which the server sees too), with the key file.
    fn options(&self, repo: &Path) -> SftpOptions {
        SftpOptions::new(
            "127.0.0.1",
            self.port,
            &self.user,
            repo.to_str().expect("utf-8"),
            &self.known_hosts,
            &self.key,
        )
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).expect("stat").permissions().mode() & 0o777
}

/// Every file under `dir`, as relative paths.
fn tree(dir: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(at).expect("read_dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push(path.strip_prefix(root).expect("under root").to_owned());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn a_repository_is_made_written_read_and_restored_over_sftp_with_a_pinned_host_key() {
    let Some(server) = Server::start() else { return };
    let source = server.real_root().join("source");
    fs::create_dir(&source).expect("source");
    fs::write(source.join("small.txt"), b"a small file\n").expect("small");
    // Several megabytes that do not compress away: more than one read of the protocol, so a short read would show.
    let big: Vec<u8> = (0..6_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    fs::write(source.join("big.bin"), &big).expect("big");
    let repo = server.dir.path().join("repo");
    let options = server.options(&repo);

    // The backend alone: layout, atomic write, partial read, listing, removal.
    let backend = SftpBackend::connect(&options).expect("connect");
    assert_eq!(backend.list(FileType::Config).expect("list config"), Vec::<Id>::new(), "no repository yet");
    backend.create().expect("create");
    assert_eq!(mode(&repo), 0o700, "the repository directory is the person's only");
    assert!(repo.join("data").join("ff").is_dir(), "the 256 pack directories are made");
    let id = Id::new(*b"0123456789abcdef0123456789abcdef");
    let hex = id.to_hex().to_string();
    let content: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let mut chunks = rustic_core::BytesList::from(content[..100_000].to_vec());
    chunks.add(bytes::Bytes::from(content[100_000..].to_vec()));
    backend.write_bytes(FileType::Pack, &id, false, chunks).expect("write");
    let written = repo.join("data").join(&hex[0..2]).join(&hex);
    assert_eq!(fs::read(&written).expect("on disk"), content, "both chunks arrive, in order");
    assert_eq!(mode(&written), 0o600, "a file is the person's only");
    assert!(tree(&repo).iter().all(|p| !p.to_string_lossy().contains(".tmp-")), "no temporary file is left");
    assert_eq!(backend.list_with_size(FileType::Pack).expect("list"), vec![(id, 300_000)]);
    assert_eq!(backend.read_full(FileType::Pack, &id).expect("full").as_ref(), content.as_slice());
    assert_eq!(
        backend.read_partial(FileType::Pack, &id, false, 99_990, 20).expect("partial").as_ref(),
        &content[99_990..100_010],
        "a range across the chunk border"
    );
    assert!(backend.read_partial(FileType::Pack, &id, false, 299_990, 20).is_err(), "a range past the end is an error");
    // The same content again is the same file, not an error.
    backend
        .write_bytes(FileType::Pack, &id, false, rustic_core::BytesList::from(content.clone()))
        .expect("write again");
    backend.remove(FileType::Pack, &id, false).expect("remove");
    assert!(backend.list(FileType::Pack).expect("list").is_empty());
    drop(backend);

    // rustic on the backend: init and back up over SFTP, then open the engine on it and restore.
    let backends = RepositoryBackends::new(Arc::new(SftpBackend::connect(&options).expect("connect")), None);
    let written = Repository::new(&RepositoryOptions::default().no_cache(true), &backends)
        .expect("repository")
        .init(&Credentials::password(PASSWORD), &KeyOptions::default(), &ConfigOptions::default())
        .expect("init")
        .to_indexed_ids()
        .expect("index");
    let paths = PathList::from_string(source.to_str().expect("utf-8")).expect("paths").sanitize().expect("sanitize");
    written
        .backup(&BackupOptions::default(), &paths, SnapshotOptions::default().to_snapshot().expect("snapshot"))
        .expect("backup");
    drop(written);
    drop(backends);
    for file in tree(&repo) {
        assert_eq!(mode(&repo.join(&file)) & 0o077, 0, "{} is the person's only", file.display());
    }

    let engine = RusticEngine::open_sftp(&options, PASSWORD).expect("open over sftp");
    assert_eq!(engine.snapshots().expect("snapshots").len(), 1);
    let mut dumped = Vec::new();
    let name = |file: &str| source.join(file).to_str().expect("utf-8").to_owned();
    engine.dump("latest", &name("big.bin"), &mut dumped).expect("dump");
    assert_eq!(dumped, big, "the big file comes back byte for byte");
    let restored = server.dir.path().join("restored");
    fs::create_dir(&restored).expect("restored");
    engine.restore("latest", &name("small.txt"), &restored.join("small.txt")).expect("restore");
    assert_eq!(fs::read(restored.join("small.txt")).expect("restored"), b"a small file\n");

    let wrong = RusticEngine::open_sftp(&options, "not the password").expect_err("wrong password");
    assert_eq!(wrong.outcome, Outcome::WrongPassword);
    let nowhere = server.options(&server.dir.path().join("no-repository-here"));
    assert_eq!(RusticEngine::open_sftp(&nowhere, PASSWORD).expect_err("no repository").outcome, Outcome::NoRepository);
}

#[test]
fn a_host_key_other_than_the_pinned_one_ends_the_connection_and_the_pinned_file_stays_as_it_was() {
    let Some(server) = Server::start() else { return };
    // A pinned file that holds some other host's key for this address: what a person sees when the server is
    // not the one the site named.
    let other = server.dir.path().join("other_host_key");
    keygen(&other);
    let pinned = server.dir.path().join("pinned_known_hosts");
    let line =
        format!("[127.0.0.1]:{} {}", server.port, fs::read_to_string(other.with_extension("pub")).expect("pub").trim());
    fs::write(&pinned, &line).expect("pinned");
    let mut options = server.options(&server.dir.path().join("repo"));
    options.known_hosts = pinned.clone();
    let refused = SftpBackend::connect(&options).expect_err("a changed host key is refused");
    assert_eq!(refused.failure, SftpFailure::HostKey, "{refused}");
    assert_eq!(fs::read_to_string(&pinned).expect("pinned"), line, "ssh does not add to or change the pinned file");

    // A pinned file with no key for the address: strict means unknown is refused too, never accepted and added.
    fs::write(&pinned, "").expect("empty");
    let unknown = SftpBackend::connect(&options).expect_err("an unknown host key is refused");
    assert_eq!(unknown.failure, SftpFailure::HostKey, "{unknown}");
    assert_eq!(fs::read_to_string(&pinned).expect("pinned"), "", "nothing was learned");
}

#[test]
fn an_agent_signs_for_a_key_of_which_only_the_public_half_is_named_and_no_agent_means_no_key() {
    let Some(server) = Server::start() else { return };
    let socket = server.dir.path().join("agent.sock");
    let _agent = agent(&socket, &server.key);
    // From here only the agent has the private half.
    let public = server.dir.path().join("only_public.pub");
    fs::copy(server.key.with_extension("pub"), &public).expect("pub");
    fs::remove_file(&server.key).expect("remove private half");
    fs::remove_file(server.key.with_extension("pub")).expect("remove pub");
    let repo = server.dir.path().join("repo");
    let mut options = server.options(&repo);
    options.identity = Some(public);

    let none = SftpBackend::connect(&options).expect_err("without the agent the key cannot sign");
    assert_eq!(none.failure, SftpFailure::Auth, "{none}");
    let backend = SftpBackend::connect(&options.clone().agent_socket(&socket)).expect("through the agent");
    assert_eq!(backend.list(FileType::Config).expect("list"), Vec::<Id>::new());

    // No file names the identity: the agent's keys alone log in.
    let root = repo.to_str().expect("utf-8");
    let through =
        SftpOptions::through_agent("127.0.0.1", server.port, &server.user, root, &server.known_hosts, &socket);
    let backend = SftpBackend::connect(&through).expect("with what the agent offers");
    assert_eq!(backend.list(FileType::Config).expect("list"), Vec::<Id>::new());
    run(Command::new("ssh-add").arg("-D").env("SSH_AUTH_SOCK", &socket));
    let empty = SftpBackend::connect(&through).expect_err("an agent without the key");
    assert_eq!(empty.failure, SftpFailure::Auth, "{empty}");
}

/// What the `ssh` of this machine makes of the command line, without connecting: `ssh -G` prints the effective
/// configuration. This is the check that runs on a Mac against Apple's `ssh`, where the quoting of a path with a
/// space and the option names have to mean the same as on Debian.
#[test]
fn the_ssh_of_this_machine_reads_the_command_line_as_a_pinned_strict_one() {
    if Command::new("ssh").arg("-V").stdin(Stdio::null()).output().is_err() {
        skipped("no ssh found");
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let spaced = dir.path().join("a person's state");
    fs::create_dir(&spaced).expect("dir");
    let options = SftpOptions::new(
        "backup.example",
        2222,
        "person",
        "/srv/repo",
        spaced.join("known_hosts"),
        spaced.join("key.pub"),
    )
    .agent_socket(spaced.join("agent.sock"));
    let mut args = p_reserve_core::sftp::ssh_arguments(&options).expect("arguments");
    // `-G` prints the configuration and exits; the rest of the line is the one that connects.
    args.insert(0, "-G".into());
    let out = run(Command::new("ssh").args(&args));
    let text = String::from_utf8(out.stdout).expect("utf-8");
    let value = |name: &str| -> Vec<String> {
        text.lines()
            .filter_map(|l| l.strip_prefix(&format!("{name} ")))
            .map(|v| v.trim().trim_matches('"').to_owned())
            .collect()
    };
    let path = |name: &str| spaced.join(name).to_str().expect("utf-8").to_owned();
    assert_eq!(value("stricthostkeychecking"), ["true"], "{text}");
    assert_eq!(value("userknownhostsfile"), [path("known_hosts")], "the pinned file, with its space, and no other");
    assert_eq!(value("globalknownhostsfile"), ["/dev/null"], "{text}");
    assert_eq!(value("updatehostkeys"), ["false"], "{text}");
    assert_eq!(value("batchmode"), ["yes"], "{text}");
    assert_eq!(value("identitiesonly"), ["yes"], "{text}");
    assert_eq!(value("identityfile"), [path("key.pub")], "the one named identity and no default");
    assert_eq!(value("identityagent"), [path("agent.sock")], "{text}");
    assert_eq!(value("port"), ["2222"], "{text}");
    assert_eq!(value("user"), ["person"], "{text}");
    assert_eq!(value("hostname"), ["backup.example"], "{text}");
    assert_eq!(value("forwardagent"), ["no"], "{text}");

    let through = SftpOptions::through_agent(
        "backup.example",
        22,
        "person",
        "repo",
        spaced.join("known_hosts"),
        spaced.join("agent.sock"),
    );
    let mut args = p_reserve_core::sftp::ssh_arguments(&through).expect("arguments");
    args.insert(0, "-G".into());
    let out = run(Command::new("ssh").args(&args));
    let text = String::from_utf8(out.stdout).expect("utf-8");
    let files: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("identityfile ")).collect();
    assert_eq!(files, ["none"], "no file of the person's is offered: {text}");
    assert!(text.lines().any(|l| l == "identitiesonly no"), "{text}");
}

#[test]
fn a_repository_is_made_and_a_tree_backed_up_over_sftp_and_nothing_is_made_where_absence_is_not_proven() {
    let Some(server) = Server::start() else { return };
    let source = server.real_root().join("source");
    fs::create_dir(&source).expect("source");
    fs::write(source.join("small.txt"), b"a small file\n").expect("small");
    let big: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    fs::write(source.join("big.bin"), &big).expect("big");

    // Where there is no repository, and no directory either, one is made; where there is one, it is left alone.
    let repo = server.dir.path().join("repo");
    let options = server.options(&repo);
    assert_eq!(reprovision_sftp(&options, PASSWORD).expect("reprovision"), Reprovisioned::Initialised);
    assert_eq!(mode(&repo), 0o700);
    let config = fs::read(repo.join("config")).expect("config");
    assert_eq!(reprovision_sftp(&options, "not the password").expect("again"), Reprovisioned::Exists);
    assert_eq!(fs::read(repo.join("config")).expect("config"), config, "a repository that is there is not written to");

    // A backup through the engine opened over SFTP; the snapshot is read back through an engine opened afresh.
    let engine = RusticEngine::open_sftp(&options, PASSWORD).expect("open");
    let summary = engine.backup(&source, &["home".to_owned()]).expect("backup");
    assert_eq!((summary.files, summary.unreadable), (2, 0));
    assert!(summary.added_bytes >= big.len() as u64, "{summary:?}");
    drop(engine);
    let engine = RusticEngine::open_sftp(&options, PASSWORD).expect("open again");
    let snapshots = engine.snapshots().expect("snapshots");
    assert_eq!((snapshots.len(), snapshots[0].tags.clone()), (1, vec!["home".to_owned()]));
    let mut dumped = Vec::new();
    engine.dump("latest", source.join("big.bin").to_str().expect("utf-8"), &mut dumped).expect("dump");
    assert!(dumped == big, "the big file comes back byte for byte");
    for file in tree(&repo) {
        assert_eq!(mode(&repo.join(&file)) & 0o077, 0, "{} is the person's only", file.display());
    }
    // Another backup of the same tree through this engine (opened afresh, so it has made none yet) stores only what
    // changed, and then it has made one and refuses a second.
    let again = engine.backup(&source, &[]).expect("next");
    assert!(again.added_bytes < 50_000, "only what changed is stored again: {again:?}");
    assert!(engine.backup(&source, &[]).is_err(), "an engine that has made a backup does not make another");
    drop(engine);

    // A directory that holds something else, and files of a repository without its config, are not proven absent.
    let stray = server.dir.path().join("stray");
    fs::create_dir(&stray).expect("stray");
    fs::write(stray.join("notes.txt"), b"mine").expect("notes");
    let refused = reprovision_sftp(&server.options(&stray), PASSWORD).expect_err("a stray file");
    assert_eq!(refused.outcome, Outcome::Failed, "{refused}");
    assert!(!stray.join("config").exists() && tree(&stray) == [PathBuf::from("notes.txt")], "nothing was made");
    let lost = server.dir.path().join("lost");
    fs::create_dir_all(lost.join("keys")).expect("lost");
    fs::write(lost.join("keys").join("a".repeat(64)), b"x").expect("key");
    let refused = reprovision_sftp(&server.options(&lost), PASSWORD).expect_err("keys without a config");
    assert_eq!((refused.outcome, refused.unseen), (Outcome::Failed, false), "{refused}");
    assert!(!lost.join("config").exists());

    // A server that cannot be told from the pinned one is not an empty place: nothing is made.
    let other = server.dir.path().join("other_host_key");
    keygen(&other);
    let pinned = server.dir.path().join("pinned_known_hosts");
    let line =
        format!("[127.0.0.1]:{} {}", server.port, fs::read_to_string(other.with_extension("pub")).expect("pub").trim());
    fs::write(&pinned, line).expect("pinned");
    let new = server.dir.path().join("never-made");
    let mut options = server.options(&new);
    options.known_hosts = pinned;
    let refused = reprovision_sftp(&options, PASSWORD).expect_err("a changed host key");
    assert_eq!((refused.outcome, refused.unseen), (Outcome::Failed, true), "{refused}");
    assert!(!new.exists(), "nothing was made behind a refused host key");
}

/// pledge's bound key service as the relay meets it, with an `ssh-agent` holding the key behind it: one connection to
/// the agent for each XPC connection, one answer for each message. `away`: no such service.
struct Pledge {
    agent: PathBuf,
    away: bool,
    connections: AtomicUsize,
}

struct ToAgent {
    agent: Option<Mutex<UnixStream>>,
    handler: Handler,
}

impl Connection for ToAgent {
    fn send(&self, frame: &[u8]) {
        let Some(agent) = &self.agent else {
            let _ = (self.handler)(Event::End(End::Invalid));
            return;
        };
        let mut agent = agent.lock().expect("lock");
        agent.write_all(frame).expect("to the agent");
        let mut answer = vec![0; 4];
        agent.read_exact(&mut answer).expect("length");
        answer.resize(4 + u32::from_be_bytes(answer[..4].try_into().expect("four")) as usize, 0);
        agent.read_exact(&mut answer[4..]).expect("answer");
        let _ = (self.handler)(Event::Data(&answer));
    }

    fn cancel(&self) {}
}

impl relay::System for Pledge {
    fn connect(&self, _service: &str, _requirement: &str, handler: Handler) -> Result<Arc<dyn Connection>, String> {
        self.connections.fetch_add(1, Ordering::SeqCst);
        let agent = (!self.away).then(|| Mutex::new(UnixStream::connect(&self.agent).expect("the agent")));
        Ok(Arc::new(ToAgent { agent, handler }))
    }

    // Nothing is printed: the hand script of a Mac reads the line that names the test and its result.
    fn log(&self, _line: &str) {}
}

/// The command line's `ssh` logs in through a socket of the connection's own, which this process, another one of the
/// same user, cannot use while that `ssh` runs.
#[test]
fn ssh_logs_in_through_the_relay_which_serves_no_other_process_meanwhile() {
    let Some(server) = Server::start() else { return };
    let socket = server.dir.path().join("agent.sock");
    let _agent = agent(&socket, &server.key);
    fs::remove_file(&server.key).expect("only the agent has the private half");
    // A short path: a Unix socket's path is at most 103 bytes on a Mac, and `TMPDIR` can be long. The Mac's hand script
    // names the directory of its run, so that it can tell its leftovers from another run's.
    let parent = std::env::var_os("PRESERVE_TEST_SHORT_DIR").unwrap_or_else(|| "/tmp".into());
    let short = tempfile::Builder::new().prefix("preserve-relay-").tempdir_in(parent).expect("a short directory");
    let sockets = short.path();
    let repo = server.dir.path().join("repo");
    let options = |pledge: &Arc<Pledge>| {
        let system = Arc::clone(pledge) as Arc<dyn relay::System>;
        let relay = Relay::new("ABCDE12345", sockets, system).expect("a team");
        SftpOptions::through_relay(
            "127.0.0.1",
            server.port,
            &server.user,
            repo.to_str().expect("utf-8"),
            &server.known_hosts,
            Arc::new(relay),
        )
    };

    let away = Arc::new(Pledge { agent: socket.clone(), away: true, connections: AtomicUsize::new(0) });
    let refused = SftpBackend::connect(&options(&away)).expect_err("no service, no login");
    assert_eq!(refused.failure, SftpFailure::Auth, "{refused}");
    assert!(refused.detail.contains("bound key service is not there"), "{refused}");

    let pledge = Arc::new(Pledge { agent: socket.clone(), away: false, connections: AtomicUsize::new(0) });
    let backend = SftpBackend::connect(&options(&pledge)).expect("through the relay");
    assert_eq!(backend.list(FileType::Config).expect("list"), Vec::<Id>::new());
    assert_eq!(pledge.connections.load(Ordering::SeqCst), 1);

    // One directory, this connection's: the one of the refused connection is gone.
    let made: Vec<PathBuf> = fs::read_dir(sockets).expect("read").map(|e| e.expect("entry").path()).collect();
    let [directory] = made.as_slice() else { panic!("{made:?}") };
    assert_eq!(mode(directory), 0o700);
    let mut other = UnixStream::connect(directory.join("agent")).expect("connect");
    other.set_read_timeout(Some(HANG_GUARD)).expect("timeout");
    let _ = other.write_all(&[0, 0, 0, 1, 11]);
    let mut answer = [0; 1];
    // ended, not merely silent
    match other.read(&mut answer) {
        Ok(0) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
        read => panic!("another process is answered nothing and its connection ended: {read:?}"),
    }
    assert_eq!(pledge.connections.load(Ordering::SeqCst), 1, "and reaches nobody");

    drop(backend);
    assert_eq!(fs::read_dir(sockets).expect("read").count(), 0);
}
