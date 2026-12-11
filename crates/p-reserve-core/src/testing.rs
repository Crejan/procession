//! A throwaway repository and a throwaway `sshd` for tests. [`make_repository`] is the only code here that
//! writes to a repository. Only built for tests (`cfg(test)` or the `testing` feature); never to be pointed at
//! anything real.

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;

use rustic_backend::BackendOptions;
use rustic_core::{
    BackupOptions, ConfigOptions, Credentials, KeyOptions, PathList, Repository, RepositoryOptions, SnapshotOptions,
};

use crate::guard::HANG_GUARD;

/// Initialise a new repository at `repo` (a directory that does not exist yet
/// or is empty) with `password`, and store one snapshot of `source` in it.
///
/// # Panics
/// On any error: it is a test helper.
pub fn make_repository(repo: &Path, password: &str, source: &Path) {
    let backends =
        BackendOptions::default().repository(repo.to_str().expect("utf-8 path")).to_backends().expect("backend");
    let repository = Repository::new(&RepositoryOptions::default(), &backends)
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
        // The port is free when it is chosen and may be taken by the time sshd binds it: sshd then says so and ends,
        // and another is tried.
        let mut said = String::new();
        for _ in 0..5 {
            let probe = TcpListener::bind("127.0.0.1:0")
                .map_err(|_| "binding a local TCP port is not allowed here, so no sshd can run".to_owned())?;
            let port = probe.local_addr().expect("addr").port();
            drop(probe);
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
            let server = Sshd { port, daemon, known_hosts, key, user: user.clone() };
            match listening(log) {
                Ok(()) => return Ok(server),
                Err(why) => said = why,
            }
        }
        panic!("sshd did not listen: {said}");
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
