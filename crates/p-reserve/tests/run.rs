#![cfg(all(feature = "engine-tests", not(target_os = "macos")))]
//! Built only with the engine and its test helper: `cargo test -p p-reserve --features engine-tests`.
//!
//! `preserve run`, `preserve reprovision` and the restore test of a dump source as processes, each in a temporary directory of its own: a repository
//! made, a tree backed up and restored byte for byte, the ledger and the markers as the rules say.

// Its configuration names a `[[target]]`, which a Mac's preserve refuses: there the verbs are tested through the
// site's side (`src/site_tests.rs`).

use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use p_reserve_core::engine::Engine;
use p_reserve_core::lock::Locks;
use p_reserve_core::marker::{Job, JobKind, MarkerDir};
use p_reserve_core::rustic::{Location, RusticEngine};
use p_reserve_core::textfile::{DEFAULT_PREFIX, Textfile};
use p_reserve_core::{Entry, Outcome, Pair};

#[path = "../src/guard.rs"]
mod guard;
use guard::{HANG_GUARD, until};

const PASSWORD: &str = "pw-for-the-run-test";

fn write_mode(path: &Path, text: &str, mode: u32) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// The latest snapshot's `path` restored to `into` by `preserve restore`. On a Mac that asks for the person's yes,
/// which no test can give (it is a hand check of the record `what-widens-on-preserves-socket`), so there the engine
/// restores the same itself.
fn restore(w: &World, path: &str, into: &Path) {
    if cfg!(target_os = "macos") {
        let repository = w.root.join("repo").display().to_string();
        let location = Location { repository, options: Default::default() };
        RusticEngine::open(&location, PASSWORD).unwrap().restore("latest", path, into).unwrap();
    } else {
        let restored = w.preserve(&["restore", "good", "latest", path, "--to", into.to_str().unwrap()]);
        assert_eq!(code(&restored), Some(0), "{restored:?}");
    }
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
    assert_eq!(
        (json(&made)["repository"].clone(), json(&made)["dumps"].clone()),
        ("initialised".into(), serde_json::json!([]))
    );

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
    restore(&w, home.to_str().unwrap(), &into);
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
        target: None,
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
    // On a Mac `ls` and `restore` ask for the person's yes before they take a lock, and no test can give it.
    let verbs: Vec<&[&str]> =
        verbs.into_iter().filter(|v| !(cfg!(target_os = "macos") && matches!(v[0], "ls" | "restore"))).collect();
    let held = hold(&lock);
    for &verb in &verbs {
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
    let patience = HANG_GUARD.as_secs().to_string();
    let mut child = Command::new(env!("CARGO_BIN_EXE_preserve"))
        .args(["ls", "good", "latest", home.to_str().unwrap(), "--lock-wait", &patience])
        .args(["--config", w.config.to_str().unwrap()])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    until("preserve ls pausing for the lock", || {
        assert!(child.try_wait().unwrap().is_none(), "it waits");
        pausing_with(child.id(), &lock).then_some(())
    });
    drop(held);
    let mut out = child.stdout.take().unwrap();
    out.read_exact(&mut [0]).unwrap();
    let busy = Locks::default().take(&lock, Duration::ZERO, "x").unwrap_err().to_string();
    assert!(busy.contains(&format!("held by preserve ls pid {}", child.id())), "{busy}");
    out.read_to_end(&mut Vec::new()).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(fs::read_to_string(&lock).unwrap(), "");
}

/// Whether the process has `file` open and a thread of it sleeps: of one that was started to take the lock on `file`,
/// that it found the lock held and pauses before it asks again. The kernel tells no more of it than this (Linux).
fn pausing_with(process: u32, file: &Path) -> bool {
    let of = PathBuf::from(format!("/proc/{process}"));
    let entries = |dir: &str| fs::read_dir(of.join(dir)).into_iter().flatten().flatten();
    entries("fd").any(|fd| fs::read_link(fd.path()).is_ok_and(|to| to == file))
        && entries("task")
            .any(|task| fs::read_to_string(task.path().join("wchan")).is_ok_and(|at| at.contains("nanosleep")))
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
        restore(&w, &inside, &into);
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

/// A service on this machine: the dump source `db` of [`add_dump`] with a `stop`, a `load` and a `staging`. Its data
/// is the file `live`; `stop` and `load` write what they did to `log`, and `load` puts what it finds in the staging
/// directory it is given into `loaded`.
struct Service {
    live: PathBuf,
    guard: PathBuf,
    staging: PathBuf,
    log: PathBuf,
    loaded: PathBuf,
}

impl Service {
    fn new(w: &World, directory: bool) -> Service {
        let service = Service {
            live: w.root.join("live"),
            guard: w.root.join("db.initialized"),
            staging: w.root.join("restore/db.staging"),
            log: w.root.join("log"),
            loaded: w.root.join("loaded"),
        };
        let dump = if directory {
            format!("mkdir \"$1\" && cp {} \"$1/database\"", service.live.display())
        } else {
            format!("cat {}", service.live.display())
        };
        add_dump(w, directory, &dump);
        let log = service.log.display();
        let stop = serde_json::json!(["/bin/sh", "-c", format!("echo stop >> {log}")]);
        let load = format!(
            "echo \"load $1 $(ls -ld \"$1\" | cut -c1-10)\" >> {log}; echo from-the-load; rm -rf {loaded}; cp -r \"$1\" {loaded}",
            loaded = service.loaded.display()
        );
        service.declare(w, &format!("stop = {stop}\nload = {}\n", serde_json::json!(["/bin/sh", "-c", load, "load"])));
        let staging = format!("staging = \"{}\"\n", service.staging.display());
        service.declare(w, &staging);
        service
    }

    /// Put `keys` into the source's `[source.dump]` table.
    fn declare(&self, w: &World, keys: &str) {
        let end = "\n[[pair]]\nsource = \"db\"";
        let text = fs::read_to_string(&w.config).unwrap();
        assert!(text.contains(end));
        write_mode(&w.config, &text.replace(end, &format!("{keys}{end}")), 0o644);
    }

    /// Back up `data` as the service's data.
    fn backed_up(&self, w: &World, data: &str) {
        fs::write(&self.live, data).unwrap();
        let out = w.preserve(&["run"]);
        assert_eq!(code(&out), Some(0), "{out:?}");
    }

    fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }
}

/// The answer of a `reprovision good` that has to end with 0: the repository, and the state and seed of `db`.
fn provisioned(w: &World) -> (String, String, bool) {
    let out = w.preserve(&["reprovision", "good", "--format", "json"]);
    assert_eq!(code(&out), Some(0), "{out:?}");
    let j = json(&out);
    assert_eq!((j["type"].clone(), j["target"].clone()), ("reprovision".into(), "good".into()));
    assert_eq!(j["dumps"].as_array().map(Vec::len), Some(1), "{j}");
    assert_eq!(j["dumps"][0]["source"], "db");
    let text = |v: &serde_json::Value| v.as_str().unwrap().to_owned();
    (text(&j["repository"]), text(&j["dumps"][0]["state"]), j["dumps"][0]["seed"].as_bool().unwrap())
}

fn answer(repository: &str, state: &str, seed: bool) -> (String, String, bool) {
    (repository.to_owned(), state.to_owned(), seed)
}

#[test]
fn a_fresh_instance_gets_the_latest_dump_into_staging_stopped_then_loaded_and_only_then_its_guard() {
    for (directory, file) in [(true, "database"), (false, "db.dump")] {
        let w = World::new(&[]);
        let service = Service::new(&w, directory);
        assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
        service.backed_up(&w, "yesterday");
        service.backed_up(&w, "today");
        // a new machine: no guard, and the leftovers of a try that did not end
        fs::remove_file(&service.guard).unwrap();
        mkdir(&service.staging);
        fs::write(service.staging.join("half"), "of another try").unwrap();

        assert_eq!(provisioned(&w), answer("exists", "restored", false));
        assert_eq!(service.log(), format!("stop\nload {} drwx------\n", service.staging.display()));
        assert_eq!(fs::read_to_string(service.loaded.join(file)).unwrap(), "today");
        assert!(!service.loaded.join("half").exists(), "two tries are mixed");
        assert!(service.guard.is_file());
        assert!(!service.staging.exists(), "the staging directory is still there");
        assert!(w.markers().is_empty());

        // with its guard it is left as it is
        assert_eq!(provisioned(&w), answer("exists", "kept", false));
        assert_eq!(service.log().matches("load").count(), 1, "loaded twice");
    }
}

#[test]
fn a_fresh_instance_bootstraps_only_where_there_is_nothing_of_it_and_a_guarded_one_over_nothing_is_a_seed() {
    let w = World::new(&[("home", "good")]);
    let service = Service::new(&w, true);
    fs::remove_file(&service.guard).unwrap();
    // proven absent: made here, and not a seed, since the service has not started
    assert_eq!(provisioned(&w), answer("initialised", "bootstrapped", false));
    assert!(service.guard.is_file());
    assert_eq!(service.log(), "", "nothing was stopped or loaded");
    // the guard is there and the repository holds nothing of it
    assert_eq!(provisioned(&w), answer("exists", "kept", true));

    // the snapshot of another source is not one of this one
    fs::remove_file(&service.guard).unwrap();
    assert_eq!(code(&w.preserve(&["run"])), Some(3), "db has no guard, home is stored");
    assert_eq!(provisioned(&w), answer("exists", "bootstrapped", false));
    assert_eq!(provisioned(&w), answer("exists", "kept", true));
    service.backed_up(&w, "rows");
    assert_eq!(provisioned(&w), answer("exists", "kept", false));

    let text = w.preserve(&["reprovision", "good"]);
    assert_eq!(String::from_utf8_lossy(&text.stdout), "good: exists\ndb -> good: kept\n");
}

#[test]
fn could_not_tell_is_never_empty_a_fresh_instance_fails_and_a_guarded_one_is_left_as_it_is() {
    let w = World::new(&[]);
    let service = Service::new(&w, false);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    service.backed_up(&w, "rows");
    let repo = w.root.join("repo");
    let password = w.root.join("good.pw");
    // a repository that is there and cannot be opened, then a place that cannot be looked at
    for (outcome, looks) in [("wrong-password", "exists"), ("failed", "unknown")] {
        if looks == "exists" {
            write_mode(&password, "not the password\n", 0o600);
        } else {
            write_mode(&password, &format!("{PASSWORD}\n"), 0o600);
            fs::remove_dir_all(&repo).unwrap();
            write_mode(&repo, "not a directory", 0o644);
        }
        write_mode(&service.guard, "", 0o600);
        let out = w.preserve(&["reprovision", "good", "--format", "json"]);
        assert_eq!(code(&out), Some(0), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("could not be looked at"), "{out:?}");
        assert_eq!(provisioned(&w), answer(looks, "kept", false), "no seed on what is not known");

        fs::remove_file(&service.guard).unwrap();
        let out = w.preserve(&["reprovision", "good", "--format", "json"]);
        assert_eq!(code(&out), Some(3), "{out:?}");
        assert_eq!((json(&out)["type"].clone(), json(&out)["outcome"].clone()), ("error".into(), outcome.into()));
        assert!(String::from_utf8_lossy(&out.stderr).contains(outcome), "a converge is told why: {out:?}");
        assert!(!service.guard.exists(), "{outcome}: bootstrapped on an unknown state");
    }
    // a config lost beside what survives was looked at: no instance passes over it
    fs::remove_file(&repo).unwrap();
    mkdir(&repo.join("keys"));
    write_mode(&repo.join("keys").join("a".repeat(64)), "x", 0o644);
    write_mode(&service.guard, "", 0o600);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(3));
    assert!(!repo.join("config").exists());
    assert_eq!(service.log(), "");
}

impl World {
    /// Put a file where the repository's directory is looked for: the location cannot be looked at.
    fn cannot_be_looked_at(&self) {
        let repo = self.root.join("repo");
        if repo.is_dir() {
            fs::rename(&repo, self.root.join("repo.away")).unwrap();
        }
        write_mode(&repo, "not a directory", 0o644);
    }

    /// A `reprovision good` over such a location that has to fail, naming `missing` as what has not backed up.
    fn refused_naming(&self, missing: &str) {
        let out = self.preserve(&["reprovision", "good", "--format", "json"]);
        assert_eq!(code(&out), Some(3), "{out:?}");
        assert_eq!((json(&out)["type"].clone(), json(&out)["outcome"].clone()), ("error".into(), "failed".into()));
        assert!(String::from_utf8_lossy(&out.stderr).contains(missing), "{missing}: {out:?}");
        assert_eq!(fs::read_to_string(self.root.join("repo")).unwrap(), "not a directory");
        assert!(self.markers().is_empty());
    }
}

#[test]
fn a_tree_that_never_backed_up_fails_a_reprovision_that_cannot_look() {
    let w = World::new(&[("home", "good")]);
    w.cannot_be_looked_at();
    w.refused_naming("home: no success in the ledger");
    // a run that stored nothing is an entry in the ledger and no success
    assert_eq!(code(&w.preserve(&["run"])), Some(3));
    assert!(fs::read_to_string(w.root.join("state/ledger.prom")).unwrap().contains("home"));
    w.refused_naming("home: no success in the ledger");

    // every tree of the target must have one: here `gone` never does
    let w = World::new(&[("home", "good"), ("gone", "good")]);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    assert_eq!(code(&w.preserve(&["run"])), Some(3), "home is stored, gone is not");
    w.cannot_be_looked_at();
    w.refused_naming("gone: no success in the ledger");

    // a ledger that lost its entries, or that cannot be read, shows no success
    let w = World::new(&[("home", "good")]);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    assert_eq!(code(&w.preserve(&["run"])), Some(0));
    w.cannot_be_looked_at();
    let ledger = w.root.join("state/ledger.prom");
    fs::remove_file(&ledger).unwrap();
    w.refused_naming("home: no success in the ledger");
    write_mode(&ledger, "not a ledger {\n", 0o644);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(3));

    // a target without a declared pair has nothing to show for itself
    let w = World::new(&[]);
    w.cannot_be_looked_at();
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(3));
}

#[test]
fn a_tree_with_a_success_in_the_ledger_passes_and_nothing_changes() {
    let w = World::new(&[("home", "good")]);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    assert_eq!(code(&w.preserve(&["run"])), Some(0));
    let ledger = w.root.join("state/ledger.prom");
    let before = fs::read_to_string(&ledger).unwrap();
    w.cannot_be_looked_at();
    let out = w.preserve(&["reprovision", "good", "--format", "json"]);
    assert_eq!(code(&out), Some(0), "{out:?}");
    let j = json(&out);
    assert_eq!(
        (j["type"].clone(), j["repository"].clone(), j["dumps"].clone()),
        ("reprovision".into(), "unknown".into(), serde_json::json!([]))
    );
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("could not be looked at") && said.contains("nothing is changed"), "{out:?}");
    assert_eq!(fs::read_to_string(w.root.join("repo")).unwrap(), "not a directory");
    assert_eq!(fs::read_to_string(&ledger).unwrap(), before);
    assert!(w.markers().is_empty());

    // a later run that fails keeps the success
    assert_eq!(code(&w.preserve(&["run"])), Some(3));
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));

    // a target with a dump and a tree: each pair by its own evidence, and all must hold
    let w = World::new(&[("home", "good")]);
    let service = Service::new(&w, false);
    write_mode(&service.guard, "", 0o600);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    w.cannot_be_looked_at();
    w.refused_naming("home: no success in the ledger");
    fs::remove_file(w.root.join("repo")).unwrap();
    fs::rename(w.root.join("repo.away"), w.root.join("repo")).unwrap();
    service.backed_up(&w, "rows");
    // a repository that is there and cannot be opened counts as one that cannot be looked at
    write_mode(&w.root.join("good.pw"), "not the password\n", 0o600);
    assert_eq!(provisioned(&w), answer("exists", "kept", false));
    w.cannot_be_looked_at();
    assert_eq!(provisioned(&w), answer("unknown", "kept", false));
    fs::remove_file(&service.guard).unwrap();
    w.refused_naming("db: no guard");
}

#[test]
fn a_restore_that_cannot_end_in_a_load_leaves_the_instance_fresh_for_the_next_try() {
    let w = World::new(&[]);
    let service = Service::new(&w, true);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    service.backed_up(&w, "rows");
    fs::remove_file(&service.guard).unwrap();
    let whole = fs::read_to_string(&w.config).unwrap();

    // without a `load` the data would be restored, thrown away and called done
    let without: String = whole.lines().filter(|l| !l.starts_with("load = ")).map(|l| format!("{l}\n")).collect();
    write_mode(&w.config, &without, 0o644);
    let out = w.preserve(&["reprovision", "good"]);
    assert_eq!(code(&out), Some(3), "{out:?}");
    assert!(!service.guard.exists());
    assert_eq!(service.log(), "", "the service was stopped with nothing to load it with");

    // a `stop` that fails stops before the load, a `load` that fails leaves what it was given to look at
    let fails = serde_json::json!(["/bin/sh", "-c", "exit 7"]);
    for key in ["stop", "load"] {
        let broken: String = whole
            .lines()
            .map(|l| if l.starts_with(&format!("{key} = ")) { format!("{key} = {fails}\n") } else { format!("{l}\n") })
            .collect();
        write_mode(&w.config, &broken, 0o644);
        let out = w.preserve(&["reprovision", "good"]);
        assert_eq!(code(&out), Some(3), "{key}: {out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains(&format!("the {key} command failed")), "{out:?}");
        assert!(!service.guard.exists(), "{key}");
        assert!(!service.loaded.exists(), "{key}");
        assert!(service.staging.join("database").is_file(), "{key}");
    }

    write_mode(&w.config, &whole, 0o644);
    assert_eq!(provisioned(&w), answer("exists", "restored", false));
    assert_eq!(fs::read_to_string(service.loaded.join("database")).unwrap(), "rows");
    assert!(service.guard.is_file() && !service.staging.exists());
}

/// Declare a restore test for `db`: `script` runs with the argument the configuration spells `word`.
fn declare_verify(w: &World, service: &Service, script: &str, word: &str) -> PathBuf {
    let scratch = w.root.join("scratch/verify-db");
    let verify = serde_json::json!(["/bin/sh", "-c", script, "verify", word]);
    service.declare(w, &format!("verify = {verify}\nscratch = \"{}\"\n", scratch.display()));
    scratch
}

/// The exit code of a `verify` and its one pair's record.
fn tested(w: &World, more: &[&str]) -> (Option<i32>, serde_json::Value, Output) {
    let out = w.preserve(&[&["verify", "--format", "json"], more].concat());
    (code(&out), json(&out)["pairs"][0].clone(), out)
}

#[test]
fn a_dumps_restore_test_passes_only_where_its_command_ends_well_on_the_restored_dump_and_leaves_no_copy() {
    for (directory, word) in [(true, "{path}/database"), (false, "{path}")] {
        let w = World::new(&[]);
        let service = Service::new(&w, directory);
        let seen = w.root.join("seen");
        let scratch = w.root.join("scratch/verify-db");
        // what it is given, and how closed the directory is that holds the copy
        let script = format!(
            "ls -ld {} | cut -c1-10 > {seen}.mode; cat \"$1\" > {seen}; echo the-listing; echo to-the-log >&2",
            scratch.display(),
            seen = seen.display()
        );
        declare_verify(&w, &service, &script, word);
        assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
        // nothing to restore is a failure, and the command is not run
        let (exit, pair, out) = tested(&w, &[]);
        assert_eq!((exit, pair["result"].clone()), (Some(3), "failed".into()), "{out:?}");
        assert!(!seen.exists());

        service.backed_up(&w, "yesterday");
        service.backed_up(&w, "today");
        mkdir(&scratch);
        fs::write(scratch.join("left"), "of a test that was killed").unwrap();
        let (exit, pair, out) = tested(&w, &[]);
        assert_eq!((exit, pair["result"].clone()), (Some(0), "verified".into()), "{out:?}");
        assert_eq!(pair["path"], w.root.join("dumps/db.dump").to_str().unwrap(), "{pair}");
        assert_eq!(pair["bytes"], 5, "{pair}");
        assert_eq!(fs::read_to_string(&seen).unwrap(), "today", "the newest dump");
        assert_eq!(fs::read_to_string(w.root.join("seen.mode")).unwrap(), "drwx------\n");
        // the report is JSON alone, which `tested` read
        assert!(String::from_utf8_lossy(&out.stderr).contains("to-the-log"), "{out:?}");
        assert!(!scratch.exists(), "a copy of the dump stays");
        assert!(w.markers().is_empty());
    }
}

#[test]
fn a_dumps_restore_test_fails_where_the_command_does_or_the_dump_does_not_come_back_and_skips_without_a_command() {
    let w = World::new(&[]);
    let service = Service::new(&w, false);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    // large enough that its data is the repository's largest pack
    fs::copy(w.root.join("home/d/big.bin"), &service.live).unwrap();
    assert_eq!(code(&w.preserve(&["run"])), Some(0));
    let (exit, pair, out) = tested(&w, &[]);
    assert_eq!((exit, pair["result"].clone()), (Some(1), "skipped".into()), "{out:?}");

    let without = fs::read_to_string(&w.config).unwrap();
    let scratch = declare_verify(&w, &service, "exit 4", "{path}");
    let (exit, pair, out) = tested(&w, &[]);
    assert_eq!((exit, pair["result"].clone()), (Some(3), "failed".into()), "{out:?}");
    assert!(!scratch.exists());
    let text = w.preserve(&["verify"]);
    assert!(String::from_utf8_lossy(&text.stderr).contains("the verify command failed"), "{text:?}");

    // a command that looks at nothing does not make a dump that cannot be read back pass
    write_mode(&w.config, &without, 0o644);
    declare_verify(&w, &service, "true", "{path}");
    assert_eq!(tested(&w, &[]).0, Some(0));
    let mut packs = Vec::new();
    for dir in fs::read_dir(w.root.join("repo/data")).unwrap() {
        packs.extend(fs::read_dir(dir.unwrap().path()).unwrap().map(|e| e.unwrap().path()));
    }
    let largest = packs.into_iter().max_by_key(|p| fs::metadata(p).unwrap().len()).unwrap();
    let mut bytes = fs::read(&largest).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    fs::set_permissions(&largest, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&largest, bytes).unwrap();
    let (exit, pair, out) = tested(&w, &[]);
    assert_eq!((exit, pair["result"].clone()), (Some(3), "failed".into()), "{out:?}");
    assert!(!scratch.exists(), "half a copy stays");
}

#[test]
fn the_register_gets_one_line_per_run_of_the_restore_test_and_none_from_one_that_ends_locked() {
    let w = World::new(&[]);
    let service = Service::new(&w, true);
    declare_verify(&w, &service, "test -f \"$1\"", "{path}/database");
    let lock = w.root.join("repo.lock");
    let text = fs::read_to_string(&w.config).unwrap();
    let locked = format!("name = \"good\"\nlock_file = \"{}\"\n", lock.display());
    write_mode(&w.config, &text.replace("name = \"good\"\n", &locked), 0o644);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    service.backed_up(&w, "rows");
    let register = w.root.join("restore-tests.log");
    let by_hand = "# by hand:\n2026-01-02 | the whole host | 2h | ok | -\n";
    fs::write(&register, by_hand).unwrap();
    let arg = register.to_str().unwrap();

    let held = hold(&lock);
    assert_eq!(code(&w.preserve(&["verify", "--register", arg])), Some(75));
    assert_eq!(fs::read_to_string(&register).unwrap(), by_hand, "a test that did not run is not recorded");
    drop(held);

    // the day before the run and after it: a run may cross midnight
    let today = || {
        let date = Command::new("date").arg("+%Y-%m-%d").output().unwrap();
        String::from_utf8_lossy(&date.stdout).trim().to_owned()
    };
    let before = today();
    assert_eq!(tested(&w, &["--register", arg]).0, Some(0));
    let written = fs::read_to_string(&register).unwrap();
    let line = written.strip_prefix(by_hand).unwrap().strip_suffix('\n').unwrap();
    assert!([before, today()].iter().any(|day| line.starts_with(day.as_str())), "{line}");
    let fields: Vec<&str> = line.split(" | ").collect();
    assert_eq!(fields[1], "auto: restored and listed out of restic:good", "{line}");
    assert!(fields[2].strip_suffix('s').unwrap().parse::<u64>().unwrap() >= 1, "{line}");
    assert_eq!(fields[3..], ["ok", "1 verified, 0 failed, 0 skipped"], "{line}");

    // a dump the command refuses, and a repository that cannot be opened: each a line that says fail and why
    let whole = fs::read_to_string(&w.config).unwrap();
    for (from, to, why) in
        [("test -f", "test -d", "db: the verify command failed"), ("good.pw", "bad.pw", "db: wrong-password")]
    {
        write_mode(&w.config, &whole.replace(from, to), 0o644);
        fs::write(&register, "").unwrap();
        assert_eq!(tested(&w, &["--register", arg]).0, Some(3), "{why}");
        let written = fs::read_to_string(&register).unwrap();
        assert_eq!(written.lines().count(), 1, "{written}");
        let fields: Vec<&str> = written.trim_end().split(" | ").collect();
        assert_eq!(fields[3], "fail", "{written}");
        assert!(fields[4].contains("0 verified, 1 failed, 0 skipped - nothing was verified"), "{written}");
        assert!(fields[4].contains(&format!(" - {why}")), "{written}");
    }

    // a line that cannot be written is not a passed run, whatever the test found
    write_mode(&w.config, &whole, 0o644);
    let (exit, pair, out) = tested(&w, &["--register", w.root.to_str().unwrap()]);
    assert_eq!((exit, pair["result"].clone()), (Some(3), "verified".into()), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("register"), "{out:?}");
}

#[test]
fn the_store_child_of_a_dataset_stores_what_is_mounted_at_the_datasets_path_under_the_kits_tags_and_takes_no_other_snapshot()
 {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mounted = root.join("snap/dpool/home");
    mkdir(&mounted);
    write_mode(&mounted.join("a.txt"), "hello\n", 0o644);
    write_mode(&root.join("good.pw"), &format!("{PASSWORD}\n"), 0o600);
    let config = root.join("p-reserve.toml");
    write_mode(
        &config,
        &format!(
            "ledger = \"{0}/state/ledger.prom\"\n[[source]]\nname = \"home\"\n[source.zfs]\ndataset = \"dpool/home\"\n\
             mount_root = \"{0}/snap\"\n[[pair]]\nsource = \"home\"\ntarget = \"good\"\n\
             [[target]]\nname = \"good\"\nrepository = \"{0}/repo\"\npassword_file = \"{0}/good.pw\"\n",
            root.display()
        ),
        0o644,
    );
    p_reserve_core::testing::without_a_cache();
    let made = Command::new(env!("CARGO_BIN_EXE_preserve"))
        .args(["reprovision", "good", "--config", config.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(code(&made), Some(0), "{made:?}");
    let store = |snapshot: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_preserve"))
            .args(["__store", config.to_str().unwrap(), "home", "good"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), format!("{snapshot}\n").as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    };
    let wrong = store("dpool/other@new");
    assert_eq!(code(&wrong), Some(3), "{wrong:?}");
    assert!(String::from_utf8_lossy(&wrong.stdout).contains("outcome"), "{wrong:?}");
    let stored = store("dpool/home@autosnap_1");
    assert_eq!(code(&stored), Some(0), "{stored:?}");
    assert_eq!(json(&stored)["files"], 1, "{stored:?}");
    let location = Location::local(root.join("repo").to_str().unwrap());
    let snapshots = RusticEngine::open(&location, PASSWORD).unwrap().snapshots().unwrap();
    assert_eq!(snapshots.len(), 1, "the refused one stored nothing");
    assert_eq!(snapshots[0].paths, [mounted.to_str().unwrap()]);
    assert_eq!(snapshots[0].tags, ["dpool/home", "snap:autosnap_1"]);
}

#[test]
fn a_hosts_backup_leaves_out_what_the_excludes_file_of_the_source_root_names_and_stores_nothing_if_it_cannot_be_used() {
    let w = World::new(&[("home", "good")]);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    let home = w.root.join("home");
    // no default list on a host: a name a Mac would leave out is stored, and what the file names is not
    mkdir(&home.join("node_modules"));
    write_mode(&home.join("node_modules/x.js"), "x\n", 0o644);
    write_mode(&home.join(".backup_excludes"), "# the big one\nbig.bin\n/a.txt\n", 0o644);

    let out = w.preserve(&["run", "--format", "json"]);
    assert_eq!(code(&out), Some(0), "{out:?}");
    let into = w.root.join("restored");
    restore(&w, home.to_str().unwrap(), &into);
    assert!(!into.join("d/big.bin").exists() && !into.join("a.txt").exists(), "what the file names was stored");
    assert!(into.join("node_modules/x.js").is_file() && into.join(".backup_excludes").is_file());

    // a file that group or others can write is no file to leave things out by: the pair fails, nothing is stored
    // and the file is not taken for an empty one
    fs::set_permissions(home.join(".backup_excludes"), fs::Permissions::from_mode(0o666)).unwrap();
    let out = w.preserve(&["run", "--format", "json"]);
    assert_eq!(code(&out), Some(3), "{out:?}");
    assert_eq!(json(&out)["pairs"][0]["outcome"], "failed");
    assert_eq!(ledger_entry(&w, "home", "good").last_cause.map(|c| c.name()), Some("excludes-refused"));
    let listed = json(&w.preserve(&["snapshots", "good", "--format", "json"]));
    assert_eq!(listed["snapshots"].as_array().unwrap().len(), 1, "the refused run stored a snapshot: {listed}");
}

#[test]
fn a_target_this_machine_does_not_write_refuses_run_and_prune_whole_and_reprovision_makes_no_repository() {
    let w = World::new(&[("home", "good")]);
    let service = Service::new(&w, true);
    let text = fs::read_to_string(&w.config).unwrap();
    let flip = |writer: bool| {
        let on = "name = \"good\"\n";
        let text = text.replace(on, &format!("{on}writer = {writer}\n"));
        write_mode(&w.config, &text, 0o644);
    };
    flip(false);
    let said = |out: &Output| String::from_utf8_lossy(&out.stderr).into_owned();

    // refused before a lock, a marker or a ledger entry, whatever the options: exit 3, the target named
    for args in [&["run"][..], &["prune", "good"], &["prune", "good", "--dry-run"]] {
        let out = w.preserve(args);
        assert_eq!(code(&out), Some(3), "{args:?}: {out:?}");
        assert!(said(&out).contains("not the writer of target good"), "{args:?}: {out:?}");
    }
    let ledger = fs::read_to_string(w.root.join("state/ledger.prom")).unwrap_or_default();
    assert!(
        ledger.lines().all(|line| line.is_empty() || line.starts_with('#')) && w.markers().is_empty(),
        "a refused verb wrote to the books: {ledger}"
    );

    // reprovision restores and bootstraps as a writer's does, but makes no repository
    fs::remove_file(&service.guard).unwrap();
    assert_eq!(provisioned(&w), answer("absent", "bootstrapped", false));
    assert!(!w.root.join("repo").exists(), "a repository was made by a machine that is not its writer");
    assert!(said(&w.preserve(&["reprovision", "good"])).contains("not its writer"));

    // over a repository that holds nothing of the service the writer's answer is a seed, and the reader's is not
    flip(true);
    assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
    assert_eq!(provisioned(&w), answer("exists", "kept", true));
    flip(false);
    assert_eq!(provisioned(&w), answer("exists", "kept", false));
}
