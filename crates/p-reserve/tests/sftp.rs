#![cfg(all(feature = "engine-tests", not(target_os = "macos")))]
//! The command line on a `[target.sftp]`: every verb that opens a repository, as a process, against a local `sshd` on
//! a port of its own with keys made for the run. Not part of the default test run:
//!
//! `PRESERVE_REQUIRE_SSHD=1 cargo test -p p-reserve --features engine-tests --offline --test sftp`
//!
//! Where no `sshd` can run it says SKIPPED and does nothing; with `PRESERVE_REQUIRE_SSHD=1` that is a failure.

// Its configuration names a `[[target]]`, which a Mac's preserve refuses: there the verbs are tested through the
// site's side (`src/site_tests.rs`).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use p_reserve_core::testing::Sshd;
use p_reserve_core::textfile::{DEFAULT_PREFIX, Textfile};
use p_reserve_core::{Pair, Run};

fn write_mode(path: &Path, text: &str, mode: u32) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

struct World {
    sshd: Sshd,
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl World {
    /// A tree `home`, and a server whose login directory is `login`.
    fn start() -> Option<World> {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["home", "login", "me"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        write_mode(&root.join("home/a.txt"), "hello\n", 0o644);
        write_mode(&root.join("pw"), "pw-for-the-sftp-test\n", 0o600);
        match Sshd::start(&root, Some(&root.join("login"))) {
            Ok(sshd) => Some(World { sshd, _dir: dir, root }),
            Err(why) => {
                eprintln!("SKIPPED sftp test: {why}");
                assert!(std::env::var_os("PRESERVE_REQUIRE_SSHD").is_none(), "PRESERVE_REQUIRE_SSHD is set: {why}");
                None
            }
        }
    }

    /// A configuration whose one target is a `[target.sftp]`, its `path` relative to the login directory, as a host's
    /// file has it.
    fn config(&self, name: &str, repository: &str, known_hosts: &Path) -> PathBuf {
        self.config_with(name, repository, known_hosts, "")
    }

    /// [`World::config`], with `more` lines in the target's table.
    fn config_with(&self, name: &str, repository: &str, known_hosts: &Path, more: &str) -> PathBuf {
        let at = |name: &str| self.root.join(name).display().to_string();
        let text = format!(
            "ledger = \"{}\"\n\n[[source]]\nname = \"home\"\npath = \"{}\"\n\n\
             [[target]]\nname = \"off\"\npassword_file = \"{}\"\n{more}\
             [target.sftp]\nhost = \"127.0.0.1\"\nport = {}\nuser = \"{}\"\npath = \"{repository}\"\n\
             known_hosts = \"{}\"\nidentity = \"{}\"\n\
             [target.retention]\nkeep_last = 1\n[target.check]\nread_groups = 1\n\n\
             [[pair]]\nsource = \"home\"\ntarget = \"off\"\n",
            at("state/ledger.prom"),
            at("home"),
            at("pw"),
            self.sshd.port,
            self.sshd.user,
            known_hosts.display(),
            self.sshd.key.display(),
        );
        let config = self.root.join(name);
        write_mode(&config, &text, 0o644);
        config
    }

    /// `preserve` with a home of its own, so that the engine's cache stays in the test's directory.
    fn preserve(&self, config: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_preserve"))
            .args(args)
            .arg("--config")
            .arg(config)
            .env("HOME", self.root.join("me"))
            .env_remove("XDG_CACHE_HOME")
            .env_remove("SSH_AUTH_SOCK")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// The JSON of a verb that has to end with 0.
    fn json(&self, config: &Path, args: &[&str]) -> serde_json::Value {
        let out = self.preserve(config, &[args, &["--format", "json"]].concat());
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {out:?}"))
    }
}

#[test]
fn every_verb_that_opens_a_repository_reaches_it_over_sftp_with_the_pinned_host_key() {
    let Some(w) = World::start() else { return };
    let config = w.config("p-reserve.toml", "chat", &w.sshd.known_hosts);
    let home = w.root.join("home");
    let home = home.to_str().unwrap();

    assert_eq!(w.json(&config, &["reprovision", "off"])["repository"], "initialised");
    assert!(w.root.join("login/chat/config").is_file(), "the repository is below the login directory");
    assert_eq!(w.json(&config, &["reprovision", "off"])["repository"], "exists");

    assert_eq!(w.json(&config, &["run"])["outcome"], "ok");
    write_mode(&w.root.join("home/b.txt"), "more\n", 0o644);
    assert_eq!(w.json(&config, &["run"])["outcome"], "ok");

    let listed = w.json(&config, &["snapshots", "off"]);
    assert_eq!(listed["snapshots"].as_array().unwrap().len(), 2, "{listed}");
    // On a Mac `ls` and `restore` ask for the person's yes, which no test can give.
    if !cfg!(target_os = "macos") {
        let entries = w.json(&config, &["ls", "off", "latest", home]);
        assert_eq!(entries["entries"].as_array().unwrap().len(), 2, "{entries}");
        let into = w.root.join("restored");
        w.json(&config, &["restore", "off", "latest", home, "--to", into.to_str().unwrap()]);
        assert_eq!(fs::read(into.join("b.txt")).unwrap(), b"more\n");
    }

    w.json(&config, &["verify"]);
    w.json(&config, &["check", "off"]);
    let pruned = w.json(&config, &["prune", "off"]);
    assert_eq!(pruned["forgotten"].as_array().unwrap().len(), 1, "{pruned}");
    assert_eq!(w.json(&config, &["snapshots", "off"])["snapshots"].as_array().unwrap().len(), 1);
}

#[test]
fn a_server_whose_key_is_not_the_pinned_one_is_neither_read_nor_taken_for_empty() {
    let Some(w) = World::start() else { return };
    // The pinned file names another key for this address: that of the user, which is a well-formed one.
    let other = fs::read_to_string(w.sshd.key.with_extension("pub")).unwrap();
    let pinned = w.root.join("other_known_hosts");
    write_mode(&pinned, &format!("[127.0.0.1]:{} {}", w.sshd.port, other.trim()), 0o644);
    let config = w.config("pinned.toml", "chat", &pinned);

    for args in [&["reprovision", "off"][..], &["snapshots", "off"], &["run"]] {
        let out = w.preserve(&config, args);
        assert_eq!(out.status.code(), Some(3), "{args:?}: {out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("HostKey"), "{args:?}: {out:?}");
    }
    assert!(!w.root.join("login/chat").exists(), "nothing was made behind a refused host key");

    // A running service, its guard there, beside a tree that never backed up there: the guard does not speak for it.
    let guard = w.root.join("db.initialized");
    write_mode(&guard, "", 0o600);
    let dump = format!(
        "{}\n[[source]]\nname = \"db\"\n[source.dump]\ncommand = [\"true\"]\npath = \"{}\"\nguard = \"{}\"\n\
         [[pair]]\nsource = \"db\"\ntarget = \"off\"\n",
        fs::read_to_string(&config).unwrap(),
        w.root.join("dumps/db.dump").display(),
        guard.display()
    );
    write_mode(&config, &dump, 0o644);
    let out = w.preserve(&config, &["reprovision", "off"]);
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("home: no success in the ledger"), "{out:?}");

    // With the tree's success in the ledger both are established, over a server that cannot be looked at: the
    // converge goes on.
    let store = Textfile::new(w.root.join("state/ledger.prom"), DEFAULT_PREFIX).unwrap();
    let mut ledger = store.load().unwrap();
    ledger.record(Pair::new("home", "off"), Run::stored(1, 0), std::time::SystemTime::now());
    store.save(&ledger).unwrap();
    let answer = w.json(&config, &["reprovision", "off"]);
    assert_eq!(answer["repository"], "unknown", "{answer}");
    assert_eq!(answer["dumps"][0], serde_json::json!({"source": "db", "state": "kept", "seed": false}));
    assert!(!w.root.join("login/chat").exists());
}

#[test]
fn a_backup_to_a_target_with_an_upload_limit_is_held_to_its_pace_inside_the_hours_and_not_outside_them() {
    let Some(w) = World::start() else { return };
    let noise = |salt: u64| -> Vec<u8> {
        let mut x: u64 = 0x2545_f491_4f6c_dd1d ^ salt;
        (0..400_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    };
    // Every hour of the day: the limit holds now. 100 KiB a second for the 400 000 bytes that cannot be made smaller.
    let always = w.config_with(
        "limited.toml",
        "chat",
        &w.sshd.known_hosts,
        "upload_limit_kib = 100\nupload_limit_hours = \"0-24\"\n",
    );
    assert_eq!(w.json(&always, &["reprovision", "off"])["repository"], "initialised");
    fs::write(w.root.join("home/noise.bin"), noise(1)).unwrap();
    let began = std::time::Instant::now();
    assert_eq!(w.json(&always, &["run"])["outcome"], "ok");
    let took = began.elapsed();
    assert!(took >= std::time::Duration::from_secs(3), "400 000 bytes at 100 KiB/s took {took:?}");

    // One hour that is not this one: no limit, and the run is not delayed to wait for the hours either.
    // SAFETY: `time` and `localtime_r` take a value and a buffer of their own.
    let hour = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        tm.tm_hour
    };
    let elsewhere = if hour == 0 { "1-2" } else { "0-1" };
    let outside = w.config_with(
        "outside.toml",
        "chat",
        &w.sshd.known_hosts,
        &format!("upload_limit_kib = 100\nupload_limit_hours = \"{elsewhere}\"\n"),
    );
    fs::write(w.root.join("home/more.bin"), noise(2)).unwrap();
    assert_eq!(w.json(&outside, &["run"])["outcome"], "ok");
}
