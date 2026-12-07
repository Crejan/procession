#![cfg(feature = "engine-tests")]
//! Built only with the engine and its test helper: `cargo test -p p-reserve --features engine-tests`.
//!
//! `preserve run` and `preserve reprovision` as processes, each in a temporary directory of its own: a repository
//! made, a tree backed up and restored byte for byte, the ledger and the markers as the rules say.

use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use p_reserve_core::lock::Locks;
use p_reserve_core::marker::{Job, JobKind, MarkerDir};
use p_reserve_core::textfile::{DEFAULT_PREFIX, Textfile};
use p_reserve_core::{Entry, Outcome, Pair};

const PASSWORD: &str = "pw-for-the-run-test";

fn write_mode(path: &Path, text: &str, mode: u32) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn mkdir(path: &Path) {
    fs::create_dir_all(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl World {
    /// A tree `home` of two files, one of several chunks; the targets `good` (a repository that is not there yet)
    /// and `wrongpw` (the same one, with another password); the declared pairs are `extra`.
    fn new(pairs: &[(&str, &str)]) -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let home = root.join("home");
        mkdir(&home.join("d"));
        write_mode(&home.join("a.txt"), "hello\n", 0o644);
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let big: Vec<u8> = (0..300_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect();
        fs::write(home.join("d/big.bin"), &big).unwrap();
        write_mode(&root.join("good.pw"), &format!("{PASSWORD}\n"), 0o600);
        write_mode(&root.join("bad.pw"), "another password\n", 0o600);
        let mut text = format!(
            "ledger = \"{}\"\n\n[[source]]\nname = \"home\"\npath = \"{}\"\n\n[[source]]\nname = \"gone\"\npath = \"{}\"\n\n",
            root.join("state/ledger.prom").display(),
            home.display(),
            root.join("no-such-tree").display(),
        );
        for (name, pw) in [("good", "good.pw"), ("wrongpw", "bad.pw")] {
            text.push_str(&format!(
                "[[target]]\nname = \"{name}\"\nrepository = \"{}\"\npassword_file = \"{}\"\n\n",
                root.join("repo").display(),
                root.join(pw).display()
            ));
        }
        for (source, target) in pairs {
            text.push_str(&format!("[[pair]]\nsource = \"{source}\"\ntarget = \"{target}\"\n\n"));
        }
        let config = root.join("p-reserve.toml");
        write_mode(&config, &text, 0o644);
        World { _dir: dir, root, config }
    }

    fn preserve(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_preserve"))
            .args(args)
            .args(["--config", self.config.to_str().unwrap()])
            .output()
            .unwrap()
    }

    fn markers(&self) -> Vec<PathBuf> {
        match fs::read_dir(self.root.join("state/markers")) {
            Ok(entries) => entries.map(|e| e.unwrap().path()).collect(),
            Err(_) => Vec::new(),
        }
    }
}

fn json(out: &Output) -> serde_json::Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {out:?}"))
}

fn code(out: &Output) -> Option<i32> {
    out.status.code()
}

#[test]
fn a_run_stores_the_tree_records_the_pair_and_leaves_no_marker_and_what_it_stored_restores() {
    let w = World::new(&[("home", "good")]);
    let made = w.preserve(&["reprovision", "good", "--format", "json"]);
    assert_eq!(code(&made), Some(0), "{made:?}");
    assert_eq!(json(&made)["result"], "initialised");

    let out = w.preserve(&["run", "--format", "json"]);
    assert_eq!(code(&out), Some(0), "{out:?}");
    let j = json(&out);
    assert_eq!((j["type"].clone(), j["outcome"].clone()), ("run".into(), "ok".into()));
    assert_eq!(j["pairs"][0]["source"], "home");
    assert_eq!(j["pairs"][0]["target"], "good");
    assert_eq!(j["pairs"][0]["unreadable"], 0);
    assert!(j["pairs"][0]["added_bytes"].as_u64().unwrap() >= 300_000, "{j}");
    let snapshot = j["pairs"][0]["snapshot"].as_str().unwrap().to_owned();

    // the ledger has the pair, so health is ok; the marker is gone with its entry
    let health = w.preserve(&["health"]);
    assert_eq!(code(&health), Some(0), "{health:?}");
    assert!(w.markers().is_empty(), "{:?}", w.markers());
    let ledger = w.root.join("state/ledger.prom");
    assert_eq!(fs::metadata(&ledger).unwrap().permissions().mode() & 0o777, 0o644);

    // the snapshot is the tree, tagged with the source's name, and a file of it comes back as it was
    let listed = w.preserve(&["snapshots", "good", "--format", "json"]);
    let s = json(&listed);
    assert_eq!(s["snapshots"].as_array().unwrap().len(), 1);
    assert_eq!(s["snapshots"][0]["id"], snapshot.as_str());
    assert_eq!(s["snapshots"][0]["tags"][0], "home");
    let into = w.root.join("restored");
    let home = w.root.join("home");
    let restored = w.preserve(&["restore", "good", "latest", home.to_str().unwrap(), "--to", into.to_str().unwrap()]);
    assert_eq!(code(&restored), Some(0), "{restored:?}");
    assert_eq!(fs::read(into.join("a.txt")).unwrap(), b"hello\n");
    assert!(fs::read(into.join("d/big.bin")).unwrap() == fs::read(home.join("d/big.bin")).unwrap());

    // a second run adds next to nothing: the latest snapshot of the tree is its parent
    let again = json(&w.preserve(&["run", "--format", "json"]));
    assert!(again["pairs"][0]["added_bytes"].as_u64().unwrap() < 50_000, "{again}");
}

#[test]
fn a_pair_that_fails_is_named_and_recorded_and_does_not_stop_the_others() {
    // the second target holds the right repository and the wrong password; the third source is not there
    let w = World::new(&[("home", "good"), ("home", "wrongpw"), ("gone", "good")]);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    let out = w.preserve(&["run", "--format", "json"]);
    assert_eq!(code(&out), Some(3), "{out:?}");
    let j = json(&out);
    assert_eq!(j["outcome"], "failed", "the worst of them: {j}");
    let outcomes: Vec<_> =
        j["pairs"].as_array().unwrap().iter().map(|p| p["outcome"].as_str().unwrap().to_owned()).collect();
    assert_eq!(outcomes, ["ok", "wrong-password", "failed"]);
    assert!(w.markers().is_empty());
    // the one that worked keeps its success, the others are warnings (not yet critical: they are within their grace)
    let health = w.preserve(&["health", "--format", "json"]);
    assert_eq!(code(&health), Some(1), "{health:?}");
    let h = json(&health);
    let level = |source: &str, target: &str| {
        h["pairs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["source"] == source && p["target"] == target)
            .unwrap_or_else(|| panic!("{h}"))["level"]
            .clone()
    };
    assert_eq!(level("home", "good"), "ok");
    assert_eq!(level("home", "wrongpw"), "warning");
    assert_eq!(level("gone", "good"), "warning");
    // the engine's own words are in the text output on stderr, never in the JSON
    assert!(!String::from_utf8_lossy(&out.stdout).contains("rustic"));
}

#[test]
fn a_job_that_began_and_never_ended_is_found_at_the_next_run_and_recorded_as_interrupted() {
    let w = World::new(&[("home", "good")]);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    // what a run killed half-way leaves: a marker nobody holds, for a pair that is not the one this run does
    let markers = MarkerDir::new(w.root.join("state/markers"));
    let job = Job {
        id: "killed-1".to_owned(),
        kind: JobKind::Backup,
        pairs: vec![Pair::new("gone", "good")],
        started: std::time::SystemTime::now() - std::time::Duration::from_secs(60),
    };
    drop(markers.begin(&job).unwrap());
    assert_eq!(w.markers().len(), 1);
    let out = w.preserve(&["run"]);
    assert_eq!(code(&out), Some(0), "{out:?}");
    assert!(w.markers().is_empty(), "the orphan marker is turned into its ledger entry and removed");
    // `gone -> good` is not a declared pair, so health does not list it; the ledger holds it, as a run that was
    // interrupted
    let ledger = fs::read_to_string(w.root.join("state/ledger.prom")).unwrap();
    let line =
        ledger.lines().find(|l| l.contains("gone") && l.contains("outcome")).unwrap_or_else(|| panic!("{ledger}"));
    assert!(line.contains("failed") && line.contains("interrupted"), "{line}");
}

#[test]
fn reprovision_makes_the_repository_once_and_does_not_guess_where_it_cannot_tell() {
    let w = World::new(&[("home", "good")]);
    let repo = w.root.join("repo");
    assert_eq!(String::from_utf8_lossy(&w.preserve(&["reprovision", "good"]).stdout).trim(), "good: initialised");
    let config_file = repo.join("config");
    let made = fs::read(&config_file).unwrap();
    assert_eq!(String::from_utf8_lossy(&w.preserve(&["reprovision", "good"]).stdout).trim(), "good: exists");
    assert_eq!(fs::read(&config_file).unwrap(), made, "a repository that is there is not written to");
    assert!(w.markers().is_empty());

    // a place that holds something else is not a place for a repository
    fs::remove_dir_all(&repo).unwrap();
    mkdir(&repo);
    write_mode(&repo.join("notes.txt"), "mine", 0o644);
    let refused = w.preserve(&["reprovision", "good", "--format", "json"]);
    assert_eq!(code(&refused), Some(3), "{refused:?}");
    let j = json(&refused);
    assert_eq!((j["type"].clone(), j["outcome"].clone()), ("error".into(), "failed".into()));
    assert!(!repo.join("config").exists());
    assert_eq!(fs::read(repo.join("notes.txt")).unwrap(), b"mine");
    // a target that is not declared, and no target given, are not guessed either
    assert_eq!(code(&w.preserve(&["reprovision", "nowhere"])), Some(3));
    assert_eq!(code(&w.preserve(&["reprovision"])), Some(4));
}

impl World {
    /// Give `target` a lock file (and a retention, for `prune`), and return its path.
    fn locked_by_file(&self, target: &str) -> PathBuf {
        let lock = self.root.join(format!("{target}.lock"));
        let head = format!("name = \"{target}\"\nrepository");
        let text = fs::read_to_string(&self.config).unwrap();
        assert!(text.contains(&head));
        let with = format!(
            "name = \"{target}\"\nlock_file = \"{}\"\nretention = {{ keep_last = 1 }}\nrepository",
            lock.display()
        );
        write_mode(&self.config, &text.replace(&head, &with), 0o644);
        lock
    }
}

/// Another program holding the lock at `path`, as a unit of fundament's would.
fn hold(path: &Path) -> Locks {
    let mut locks = Locks::default();
    locks.take(path, Duration::ZERO, "backup-chat.service pid 7").unwrap();
    locks
}

fn ledger_entry(w: &World, source: &str, target: &str) -> Entry {
    let store = Textfile::new(w.root.join("state/ledger.prom"), DEFAULT_PREFIX).unwrap();
    *store.load().unwrap().entry(&Pair::new(source, target)).unwrap()
}

#[test]
fn every_verb_that_opens_a_repository_ends_locked_with_75_and_names_the_holder() {
    let w = World::new(&[("home", "good")]);
    let lock = w.locked_by_file("good");
    let home = w.root.join("home");
    let into = w.root.join("restored");
    let verbs: [&[&str]; 8] = [
        &["reprovision", "good"],
        &["snapshots", "good"],
        &["ls", "good", "latest"],
        &["restore", "good", "latest", home.to_str().unwrap(), "--to", into.to_str().unwrap()],
        &["prune", "good"],
        &["prune", "good", "--dry-run"],
        &["check", "good"],
        &["verify"],
    ];
    let held = hold(&lock);
    for verb in verbs {
        let out = w.preserve(&[verb, &["--format", "json"]].concat());
        assert_eq!(code(&out), Some(75), "{verb:?}: {out:?}");
        assert_eq!((json(&out)["type"].clone(), json(&out)["outcome"].clone()), ("error".into(), "locked".into()));
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains("held by backup-chat.service pid 7"), "{verb:?}: {said}");
    }
    assert!(!w.root.join("repo").exists(), "a repository that is not there is not made without the lock");
    assert!(!into.exists());
    assert!(w.markers().is_empty(), "a job that did not get the lock never began");
    // the lock is free again: the same verbs go on, and each leaves the file empty for the next
    drop(held);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    assert_eq!(code(&w.preserve(&["run"])), Some(0));
    for verb in verbs {
        let out = w.preserve(verb);
        assert_eq!(code(&out), Some(0), "{verb:?}: {out:?}");
        assert_eq!(fs::read_to_string(&lock).unwrap(), "", "{verb:?}");
    }
}

#[test]
fn a_pair_without_its_lock_is_recorded_locked_keeps_its_success_and_75_is_only_for_runs_with_nothing_worse() {
    let w = World::new(&[("home", "good"), ("home", "wrongpw")]);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    let good = w.locked_by_file("good");
    let wrong = w.locked_by_file("wrongpw");
    w.preserve(&["run"]);
    let success = ledger_entry(&w, "home", "good").last_success.unwrap();

    // the locked pair beside one that fails for another reason: that failure is what the run ends with
    let held = hold(&good);
    let out = w.preserve(&["run", "--format", "json"]);
    assert_eq!(code(&out), Some(3), "{out:?}");
    assert_eq!(json(&out)["pairs"][0]["outcome"], "locked");
    assert_eq!(json(&out)["pairs"][1]["outcome"], "wrong-password");
    assert!(String::from_utf8_lossy(&out.stderr).contains("held by backup-chat.service pid 7"), "{out:?}");
    let entry = ledger_entry(&w, "home", "good");
    assert_eq!((entry.last_outcome, entry.last_success), (Some(Outcome::Locked), Some(success)));
    drop(held);

    // the other way round: one pair stores, the other has no lock: 75
    let _held = hold(&wrong);
    let out = w.preserve(&["run", "--format", "json"]);
    assert_eq!(code(&out), Some(75), "{out:?}");
    let j = json(&out);
    assert_eq!((j["outcome"].clone(), j["pairs"][0]["outcome"].clone()), ("locked".into(), "ok".into()));
    assert_eq!(ledger_entry(&w, "home", "wrongpw").last_outcome, Some(Outcome::Locked));
    assert!(w.markers().is_empty());
}

#[test]
fn lock_wait_waits_for_the_holder_and_a_verb_holds_the_lock_until_it_is_done() {
    let w = World::new(&[("home", "good")]);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    // more names than a pipe holds, so that `ls` below is still writing while it is looked at
    for i in 0..1500 {
        fs::write(w.root.join(format!("home/{i:0>100}")), "").unwrap();
    }
    assert_eq!(code(&w.preserve(&["run"])), Some(0));
    let lock = w.locked_by_file("good");
    assert_eq!(code(&w.preserve(&["snapshots", "good", "--lock-wait", "soon"])), Some(4));

    let held = hold(&lock);
    let home = w.root.join("home");
    let mut child = Command::new(env!("CARGO_BIN_EXE_preserve"))
        .args(["ls", "good", "latest", home.to_str().unwrap(), "--lock-wait", "120"])
        .args(["--config", w.config.to_str().unwrap()])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(child.try_wait().unwrap().is_none(), "it waits");
    drop(held);
    let mut out = child.stdout.take().unwrap();
    out.read_exact(&mut [0]).unwrap();
    let busy = Locks::default().take(&lock, Duration::ZERO, "x").unwrap_err().to_string();
    assert!(busy.contains(&format!("held by preserve ls pid {}", child.id())), "{busy}");
    out.read_to_end(&mut Vec::new()).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(fs::read_to_string(&lock).unwrap(), "");
}

/// Declare the dump source `db` in place of what `World::new` declares, paired with `good`.
fn add_dump(w: &World, directory: bool, script: &str) -> PathBuf {
    let path = w.root.join("dumps/db.dump");
    write_mode(&w.root.join("db.initialized"), "", 0o600);
    let command = serde_json::json!(["/bin/sh", "-c", script, "dump"]);
    let text = format!(
        "{}[[source]]\nname = \"db\"\n[source.dump]\ncommand = {command}\ndirectory = {directory}\npath = \"{}\"\n\
         guard = \"{}\"\n\n[[pair]]\nsource = \"db\"\ntarget = \"good\"\n",
        fs::read_to_string(&w.config).unwrap(),
        path.display(),
        w.root.join("db.initialized").display(),
    );
    write_mode(&w.config, &text, 0o644);
    path
}

#[test]
fn a_dump_is_stored_under_its_path_with_the_sources_name_and_is_gone_once_stored() {
    for (directory, script, file) in [
        (false, "echo the-rows; echo to-the-log >&2", ""),
        (true, "echo to-the-log; mkdir \"$1\" && echo the-rows > \"$1/database\"", "/database"),
    ] {
        let w = World::new(&[]);
        let path = add_dump(&w, directory, script);
        assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
        let out = w.preserve(&["run", "--format", "json"]);
        assert_eq!(code(&out), Some(0), "{out:?}");
        // the report is JSON alone: what the command printed went to standard error
        assert_eq!(json(&out)["pairs"][0]["outcome"], "ok");
        assert!(String::from_utf8_lossy(&out.stderr).contains("to-the-log"), "{out:?}");
        assert!(!path.exists(), "the dump is still there");

        let s = json(&w.preserve(&["snapshots", "good", "--format", "json"]));
        assert_eq!(s["snapshots"][0]["tags"][0], "db", "{s}");
        assert_eq!(s["snapshots"][0]["paths"][0], path.to_str().unwrap(), "{s}");
        let into = w.root.join("restored");
        let inside = format!("{}{file}", path.display());
        let restored = w.preserve(&["restore", "good", "latest", &inside, "--to", into.to_str().unwrap()]);
        assert_eq!(code(&restored), Some(0), "{restored:?}");
        assert_eq!(fs::read_to_string(&into).unwrap(), "the-rows\n");
    }
}

#[test]
fn a_dump_that_fails_stores_nothing_and_is_recorded_as_a_failed_pair() {
    let w = World::new(&[]);
    let path = add_dump(&w, false, "echo half; exit 3");
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    let out = w.preserve(&["run", "--format", "json"]);
    assert_eq!(code(&out), Some(3), "{out:?}");
    assert_eq!(json(&out)["pairs"][0]["outcome"], "failed");
    assert!(!path.exists());
    let s = json(&w.preserve(&["snapshots", "good", "--format", "json"]));
    assert!(s["snapshots"].as_array().unwrap().is_empty(), "{s}");
    assert_eq!(code(&w.preserve(&["health"])), Some(1));
}
