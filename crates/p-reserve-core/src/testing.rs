//! A throwaway repository and a throwaway `sshd` for tests. [`make_repository`] is the only code here that
//! writes to a repository. Only built for tests (`cfg(test)` or the `testing` feature); never to be pointed at
//! anything real.

use std::fs;
use std::io::{BufRead as _, BufReader, ErrorKind};
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, Once};
use std::thread;

use p_ermit::testing::HeldPort;
use rustic_backend::BackendOptions;
use rustic_core::{
    BackupOptions, ConfigOptions, Credentials, KeyOptions, PathList, Repository, RepositoryOptions, SnapshotOptions,
};

use crate::guard::HANG_GUARD;

static AT_EXIT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// A new empty directory under the temporary directory (mode 0700) for a fixture that lives in a `static`: a `static`
/// is never dropped, so a `TempDir` in one is never removed. This directory is removed when the test process ends
/// (`atexit`: it runs when the harness ends the process, after a failed test too). A process that is killed leaves it;
/// the run that started that process removes its temporary directory (`ci/sweep/sweep.sh`).
///
/// # Panics
/// If no directory can be made.
#[must_use]
pub fn process_dir() -> PathBuf {
    extern "C" fn remove() {
        if let Ok(mut dirs) = AT_EXIT.lock() {
            for dir in dirs.drain(..) {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }
    static REGISTERED: Once = Once::new();
    let base = std::env::temp_dir();
    for n in 0.. {
        let dir = base.join(format!(".tmp-fixture-{}-{n}", std::process::id()));
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {
                AT_EXIT.lock().unwrap().push(dir.clone());
                // SAFETY: registers a plain function that touches only a static.
                REGISTERED.call_once(|| unsafe {
                    libc::atexit(remove);
                });
                return dir;
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => panic!("no directory for a fixture under {}: {e}", base.display()),
        }
    }
    unreachable!("the count does not end")
}

/// From here on this process makes no cache for a repository it opens: rustic keeps one in the user's cache directory
/// (on a Mac `~/Library/Caches/rustic`), which is the person's who runs the tests and not theirs to write in.
/// [`make_repository`] and [`Sshd::start`] do it already; a test that opens a repository some other way calls this first.
pub fn without_a_cache() {
    crate::rustic::without_a_cache();
}

/// Initialise a new repository at `repo` (a directory that does not exist yet
/// or is empty) with `password`, and store one snapshot of `source` in it.
///
/// # Panics
/// On any error: it is a test helper.
pub fn make_repository(repo: &Path, password: &str, source: &Path) {
    let backends =
        BackendOptions::default().repository(repo.to_str().expect("utf-8 path")).to_backends().expect("backend");
    without_a_cache();
    let repository = Repository::new(&RepositoryOptions::default().no_cache(true), &backends)
        .expect("repository")
        .init(&Credentials::password(password), &KeyOptions::default(), &ConfigOptions::default())
        .expect("init")
        .to_indexed_ids()
        .expect("index");
    let paths =
        PathList::from_string(source.to_str().expect("utf-8 path")).expect("paths").sanitize().expect("sanitize");
    let snapshot = SnapshotOptions::default().to_snapshot().expect("snapshot options");
    repository.backup(&BackupOptions::default(), &paths, snapshot).expect("backup");
}

/// An `sshd` on a port of 127.0.0.1 of its own, run as the person running the test (no root, nothing installed, no
/// file outside its directory). It is killed and reaped when dropped. Its keys are made for this one run.
pub struct Sshd {
    pub port: u16,
    daemon: Child,
    /// The pinned file with the server's host key, as a person's bundle would carry it.
    pub known_hosts: PathBuf,
    /// The private key that is authorized.
    pub key: PathBuf,
    pub user: String,
    /// Its port, which nobody else gets while the server lives.
    _held: HeldPort,
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

impl Sshd {
    /// Keys, `known_hosts` and configuration in `dir`. `login`: the directory an SFTP session starts in, from which
    /// a relative path is taken; `None` is the home of the person running the test.
    ///
    /// # Errors
    /// Why no server can run here (no `sshd`, no local TCP port): the test says that it was skipped.
    ///
    /// # Panics
    /// On any other failure: it is a test helper.
    pub fn start(dir: &Path, login: Option<&Path>) -> Result<Sshd, String> {
        let sshd = ["/usr/sbin/sshd", "/usr/bin/sshd"]
            .into_iter()
            .find(|p| Path::new(p).exists())
            .ok_or_else(|| "no sshd found".to_owned())?;
        // the engine that a test opens through this server makes no cache in the person's cache directory
        without_a_cache();
        let at = |name: &str| dir.join(name);
        for key in ["host_key", "user_key"] {
            let made = Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"])
                .arg(at(key))
                .stdin(Stdio::null())
                .status()
                .expect("ssh-keygen");
            assert!(made.success(), "ssh-keygen {key}");
        }
        let host_pub = fs::read_to_string(at("host_key.pub")).expect("host pub");
        fs::copy(at("user_key.pub"), at("authorized_keys")).expect("authorized_keys");
        let login = login.map_or(String::new(), |d| format!(" -d {}", d.display()));
        let id = Command::new("id").arg("-un").output().expect("id");
        let user = String::from_utf8(id.stdout).expect("user").trim().to_owned();
        // sshd takes no port 0 and says no port: it is given one that stays this server's while it lives.
        let held = HeldPort::new()
            .map_err(|_| "binding a local TCP port is not allowed here, so no sshd can run".to_owned())?;
        let port = held.port();
        fs::write(at("known_hosts"), format!("[127.0.0.1]:{port} {}", host_pub.trim())).expect("known_hosts");
        fs::write(
            at("sshd_config"),
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nPidFile {}\nAuthorizedKeysFile {}\nUsePAM no\n\
                 PasswordAuthentication no\nStrictModes no\nSubsystem sftp internal-sftp{login}\nLogLevel INFO\n",
                at("host_key").display(),
                at("sshd.pid").display(),
                at("authorized_keys").display(),
            ),
        )
        .expect("config");
        let mut daemon = Command::new(sshd)
            .args(["-D", "-e", "-f"])
            .arg(at("sshd_config"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("sshd");
        let log = daemon.stderr.take().expect("piped");
        let (known_hosts, key) = (at("known_hosts"), at("user_key"));
        let server = Sshd { port, daemon, known_hosts, key, user, _held: held };
        if let Err(why) = listening(log) {
            panic!("sshd did not listen: {why}");
        }
        Ok(server)
    }
}

/// Waits for the line by which `sshd` says that it listens; what it said instead, where it ended without. Its log is
/// read to its end all the same, so that a full pipe never holds the server up.
fn listening(log: ChildStderr) -> Result<(), String> {
    let (tell, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(log).lines().map_while(Result::ok) {
            let _ = tell.send(line); // nobody listens once the server is up
        }
    });
    let mut said = String::new();
    loop {
        match lines.recv_timeout(HANG_GUARD) {
            Ok(line) if line.contains("Server listening on") => return Ok(()),
            Ok(line) => said = said + &line + "\n",
            Err(RecvTimeoutError::Disconnected) => return Err(said),
            Err(RecvTimeoutError::Timeout) => panic!("sshd neither listens nor ends after {HANG_GUARD:?}: {said}"),
        }
    }
}
