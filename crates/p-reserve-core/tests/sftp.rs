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
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use p_reserve_core::Outcome;
use p_reserve_core::engine::Engine;
use p_reserve_core::rustic::{Reprovisioned, RusticEngine, reprovision_sftp};
use p_reserve_core::sftp::{SftpBackend, SftpFailure, SftpOptions};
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

fn keygen(file: &Path) {
    run(Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"]).arg(file));
}

struct Sshd {
    dir: tempfile::TempDir,
    port: u16,
    daemon: Child,
    /// The pinned file with the server's host key, as a person's bundle would carry it.
    known_hosts: PathBuf,
    /// The private key that is authorized.
    key: PathBuf,
    user: String,
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

impl Sshd {
    fn start() -> Option<Sshd> {
        let Ok(probe) = TcpListener::bind("127.0.0.1:0") else {
            skipped("binding a local TCP port is not allowed here, so no sshd can run");
            return None;
        };
        let port = probe.local_addr().expect("addr").port();
        drop(probe);
        let Some(sshd) = ["/usr/sbin/sshd", "/usr/bin/sshd"].into_iter().find(|p| Path::new(p).exists()) else {
            skipped("no sshd found");
            return None;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let at = |name: &str| dir.path().join(name);
        keygen(&at("host_key"));
        keygen(&at("user_key"));
        let host_pub = fs::read_to_string(at("host_key.pub")).expect("host pub");
        fs::write(at("known_hosts"), format!("[127.0.0.1]:{port} {}", host_pub.trim())).expect("known_hosts");
        fs::copy(at("user_key.pub"), at("authorized_keys")).expect("authorized_keys");
        fs::write(
            at("sshd_config"),
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nPidFile {}\nAuthorizedKeysFile {}\nUsePAM no\n\
                 PasswordAuthentication no\nStrictModes no\nSubsystem sftp internal-sftp\nLogLevel ERROR\n",
                at("host_key").display(),
                at("sshd.pid").display(),
                at("authorized_keys").display(),
            ),
        )
        .expect("config");
        let daemon = Command::new(sshd)
            .args(["-D", "-e", "-f"])
            .arg(at("sshd_config"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("sshd");
        let started = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10), "sshd did not listen on {port}");
            thread::sleep(Duration::from_millis(50));
        }
        let user = String::from_utf8(run(Command::new("id").arg("-un")).stdout).expect("user").trim().to_owned();
        Some(Sshd { port, daemon, known_hosts: at("known_hosts"), key: at("user_key"), user, dir })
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
    let Some(server) = Sshd::start() else { return };
    let source = server.dir.path().join("source");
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
    let written = Repository::new(&RepositoryOptions::default(), &backends)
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
    let Some(server) = Sshd::start() else { return };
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
    let Some(server) = Sshd::start() else { return };
    let socket = server.dir.path().join("agent.sock");
    let agent = Command::new("ssh-agent")
        .arg("-D")
        .arg("-a")
        .arg(&socket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("ssh-agent");
    let _agent = Reaped(agent);
    let started = Instant::now();
    while !socket.exists() {
        assert!(started.elapsed() < Duration::from_secs(10), "ssh-agent did not make its socket");
        thread::sleep(Duration::from_millis(50));
    }
    run(Command::new("ssh-add").arg(&server.key).env("SSH_AUTH_SOCK", &socket));
    // From here only the agent has the private half.
    let public = server.dir.path().join("only_public.pub");
    fs::copy(server.key.with_extension("pub"), &public).expect("pub");
    fs::remove_file(&server.key).expect("remove private half");
    fs::remove_file(server.key.with_extension("pub")).expect("remove pub");
    let repo = server.dir.path().join("repo");
    let mut options = server.options(&repo);
    options.identity = public;

    let none = SftpBackend::connect(&options).expect_err("without the agent the key cannot sign");
    assert_eq!(none.failure, SftpFailure::Auth, "{none}");
    let backend = SftpBackend::connect(&options.clone().agent_socket(&socket)).expect("through the agent");
    assert_eq!(backend.list(FileType::Config).expect("list"), Vec::<Id>::new());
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
}

#[test]
fn a_repository_is_made_and_a_tree_backed_up_over_sftp_and_nothing_is_made_where_absence_is_not_proven() {
    let Some(server) = Sshd::start() else { return };
    let source = server.dir.path().join("source");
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
    assert_eq!(refused.outcome, Outcome::Failed, "{refused}");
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
    assert_eq!(refused.outcome, Outcome::Failed, "{refused}");
    assert!(!new.exists(), "nothing was made behind a refused host key");
}
