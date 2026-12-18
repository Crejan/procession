#![cfg(all(feature = "engine-tests", not(target_os = "macos")))]
//! Built only with the engine and its test helper: `cargo test -p p-reserve --features engine-tests`.
//!
//! `preserve prune`, `check` and `verify` as processes, each in a temporary directory of its own, against a
//! repository the test makes with `preserve reprovision` and fills with `preserve run`.

// Its configuration names a `[[target]]`, which a Mac's preserve refuses: there the verbs are tested through the
// site's side (`src/site_tests.rs`).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use p_reserve_core::engine::Engine;
use p_reserve_core::rustic::{Location, RusticEngine};

const PASSWORD: &str = "pw-for-the-maintain-test";

fn write_mode(path: &Path, bytes: impl AsRef<[u8]>, mode: u32) {
    fs::write(path, bytes).unwrap();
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

fn noise(len: usize, salt: u64) -> Vec<u8> {
    let mut x: u64 = 0x2545_f491_4f6c_dd1d ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl World {
    /// A tree `home` of two files; the target `good`, which keeps the newest snapshot and reads its whole repository
    /// back in a check; the target `bare`, the same repository with neither a policy nor a check; the pair
    /// `home -> good`. The repository is made, and one snapshot is in it.
    fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let home = root.join("home");
        mkdir(&home.join("d"));
        write_mode(&home.join("a.txt"), "revision 0\n", 0o644);
        write_mode(&home.join("d/big.bin"), noise(300_000, 1), 0o644);
        write_mode(&root.join("good.pw"), format!("{PASSWORD}\n"), 0o600);
        let repo = root.join("repo");
        let text = format!(
            "ledger = \"{ledger}\"\n\n[[source]]\nname = \"home\"\npath = \"{home}\"\n\n\
             [[target]]\nname = \"good\"\nrepository = \"{repo}\"\npassword_file = \"{pw}\"\n\
             [target.retention]\nkeep_last = 1\n[target.check]\nread_groups = 1\n\n\
             [[target]]\nname = \"bare\"\nrepository = \"{repo}\"\npassword_file = \"{pw}\"\n\n\
             [[pair]]\nsource = \"home\"\ntarget = \"good\"\n",
            ledger = root.join("state/ledger.prom").display(),
            home = home.display(),
            repo = repo.display(),
            pw = root.join("good.pw").display(),
        );
        let config = root.join("p-reserve.toml");
        write_mode(&config, text, 0o644);
        let w = World { _dir: dir, root, config };
        assert_eq!(code(&w.preserve(&["reprovision", "good"])), Some(0));
        w.backup();
        w
    }

    fn preserve(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_preserve"))
            .args(args)
            .args(["--config", self.config.to_str().unwrap()])
            .output()
            .unwrap()
    }

    /// Another snapshot of a tree that changed a little.
    fn backup(&self) {
        let out = self.preserve(&["run"]);
        assert_eq!(code(&out), Some(0), "{out:?}");
    }

    fn edit(&self, revision: u32) {
        write_mode(&self.root.join("home/a.txt"), format!("revision {revision}\n"), 0o644);
    }

    fn snapshots(&self) -> usize {
        json(&self.preserve(&["snapshots", "good", "--format", "json"]))["snapshots"].as_array().unwrap().len()
    }

    fn markers(&self) -> Vec<PathBuf> {
        match fs::read_dir(self.root.join("state/markers")) {
            Ok(entries) => entries.map(|e| e.unwrap().path()).collect(),
            Err(_) => Vec::new(),
        }
    }

    fn ledger(&self) -> String {
        fs::read_to_string(self.root.join("state/ledger.prom")).unwrap()
    }

    /// The files of the repository with their content.
    fn repository(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![self.root.join("repo")];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    out.push((path.clone(), fs::read(&path).unwrap()));
                }
            }
        }
        out.sort();
        out
    }
}

fn json(out: &Output) -> serde_json::Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {out:?}"))
}

fn code(out: &Output) -> Option<i32> {
    out.status.code()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn a_prune_forgets_by_the_targets_policy_and_what_stays_restores_and_a_dry_run_and_a_target_without_a_policy_change_nothing()
 {
    let w = World::new();
    for revision in 1..=2 {
        w.edit(revision);
        w.backup();
    }
    assert_eq!(w.snapshots(), 3);
    let (before, ledger) = (w.repository(), w.ledger());

    // a target that declares no policy forgets nothing
    let bare = w.preserve(&["prune", "bare"]);
    assert_eq!(code(&bare), Some(3), "{bare:?}");
    assert!(stderr(&bare).contains("retention"), "{}", stderr(&bare));
    // and a dry run says what it would do, and writes nothing, not even a marker
    let dry = w.preserve(&["prune", "good", "--dry-run", "--format", "json"]);
    assert_eq!(code(&dry), Some(0), "{dry:?}");
    let j = json(&dry);
    assert_eq!((j["type"].clone(), j["dry_run"].clone(), j["kept"].clone()), ("prune".into(), true.into(), 1.into()));
    assert_eq!(j["forgotten"].as_array().unwrap().len(), 2);
    assert_eq!(w.repository(), before);
    assert_eq!(w.snapshots(), 3);
    assert!(w.markers().is_empty());

    let done = w.preserve(&["prune", "good", "--format", "json"]);
    assert_eq!(code(&done), Some(0), "{done:?}");
    let j = json(&done);
    assert_eq!((j["dry_run"].clone(), j["kept"].clone()), (false.into(), 1.into()));
    assert_eq!(j["forgotten"], json(&dry)["forgotten"], "what the dry run said is what was forgotten");
    assert_eq!(w.snapshots(), 1);
    assert!(w.markers().is_empty(), "the marker ends with the job");
    // the prune is on record for its target; no pair's freshness moved, and the dry run left nothing
    let pairs = |text: &str| -> Vec<String> {
        let sample = |line: &&str| !line.starts_with('#') && !line.contains("_backup_maintenance_");
        text.lines().filter(sample).map(str::to_owned).collect()
    };
    assert_eq!(pairs(&w.ledger()), pairs(&ledger));
    assert!(!ledger.contains("job=\"prune\""), "{ledger}");
    assert!(w.ledger().contains("_last_result{target=\"good\",job=\"prune\",result=\"ok\"} 1"), "{}", w.ledger());

    // the newest is what stays, and it comes back as it was
    let into = w.root.join("restored");
    let home = w.root.join("home");
    restore(&w, home.to_str().unwrap(), &into);
    assert_eq!(fs::read(into.join("a.txt")).unwrap(), b"revision 2\n");
    assert!(fs::read(into.join("d/big.bin")).unwrap() == noise(300_000, 1));
    assert_eq!(code(&w.preserve(&["check", "good"])), Some(0));

    // a target that is not declared, and none given, are not guessed
    assert_eq!(code(&w.preserve(&["prune", "nowhere"])), Some(3));
    assert_eq!(code(&w.preserve(&["prune"])), Some(4));
}

#[test]
fn a_check_reads_the_data_back_and_a_pack_damaged_in_place_makes_it_fail_with_the_engines_words_on_stderr_only() {
    let w = World::new();
    let sound = w.preserve(&["check", "good", "--format", "json"]);
    assert_eq!(code(&sound), Some(0), "{sound:?}");
    let j = json(&sound);
    assert_eq!((j["type"].clone(), j["sound"].clone(), j["errors"].clone()), ("check".into(), true.into(), 0.into()));
    assert_eq!(j["read_subset"], serde_json::json!([1, 1]));
    // a target without [target.check] looks at the structure only
    let bare = json(&w.preserve(&["check", "bare", "--format", "json"]));
    assert_eq!((bare["sound"].clone(), bare["read_subset"].clone()), (true.into(), serde_json::Value::Null));
    assert!(w.markers().is_empty());

    // a byte flipped in the middle of the largest pack: same size, the trees are whole, the structure looks right
    let (largest, mut bytes) = w
        .repository()
        .into_iter()
        .filter(|(path, _)| path.starts_with(w.root.join("repo/data")))
        .max_by_key(|(_, bytes)| bytes.len())
        .unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    fs::write(&largest, bytes).unwrap();
    assert_eq!(json(&w.preserve(&["check", "bare", "--format", "json"]))["sound"], true);

    let broken = w.preserve(&["check", "good", "--format", "json"]);
    assert_eq!(code(&broken), Some(3), "{broken:?}");
    let j = json(&broken);
    assert_eq!(j["sound"], false);
    assert!(j["errors"].as_u64().unwrap() >= 1, "{j}");
    assert!(!String::from_utf8_lossy(&broken.stdout).contains("pack"), "the engine's words are not in the JSON");
    // in text output they are on stderr
    let text = w.preserve(&["check", "good"]);
    assert_eq!(code(&text), Some(3), "{text:?}");
    assert!(String::from_utf8_lossy(&text.stdout).contains("NOT sound"), "{text:?}");
    assert!(stderr(&text).contains("pack"), "{}", stderr(&text));
    assert!(w.markers().is_empty());
    // the failure is on record by a word, and a backup after it does not lift the warning
    w.edit(1);
    w.preserve(&["run"]);
    let failed = "_last_result{target=\"good\",job=\"check\",result=\"failed\",cause=\"not-sound\"} 1";
    assert!(w.ledger().contains(failed), "{}", w.ledger());
    let health = w.preserve(&["health", "--format", "json"]);
    assert_eq!(code(&health), Some(1), "{health:?}");
    assert_eq!(json(&health)["targets"][0]["reasons"], serde_json::json!(["check-failed"]), "{health:?}");
}

#[test]
fn a_check_with_metrics_writes_the_four_families_the_rule_reads_whole_and_a_failed_check_writes_them_too() {
    use std::os::unix::fs::MetadataExt;

    let w = World::new();
    let dir = w.root.join("textfile");
    mkdir(&dir);
    let file = dir.join("fundament_backup_check_chat.prom");
    let args = ["check", "good", "--metrics", file.to_str().unwrap(), "--backup", "chat"];
    // the four values of the one sample of each family, by the rule's names (the config's prefix is the default)
    let read = || -> Vec<(String, String)> {
        let text = fs::read_to_string(&file).unwrap();
        let mut found = Vec::new();
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            let (name, value) = line.rsplit_once(' ').unwrap();
            let (name, labels) = name.split_once('{').unwrap();
            assert_eq!(labels, "backup=\"chat\",target=\"good\"}", "{text}");
            found.push((name.trim_start_matches("preserve_backup_check_").to_owned(), value.to_owned()));
        }
        found
    };
    let before = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let sound = w.preserve(&args);
    assert_eq!(code(&sound), Some(0), "{sound:?}");
    let found = read();
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["last_run_timestamp_seconds", "last_success", "duration_seconds", "errors"]);
    assert!(found[0].1.parse::<u64>().unwrap() >= before, "{found:?}");
    assert_eq!((found[1].1.as_str(), found[3].1.as_str()), ("1", "0"), "{found:?}");
    // 0644 whatever the umask, and nothing else was left in the directory
    assert_eq!(fs::metadata(&file).unwrap().mode() & 0o7777, 0o644);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);

    // a byte flipped in the middle of the largest pack: the check fails and says so in the same four families
    let (largest, mut bytes) = w
        .repository()
        .into_iter()
        .filter(|(path, _)| path.starts_with(w.root.join("repo/data")))
        .max_by_key(|(_, bytes)| bytes.len())
        .unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    fs::write(&largest, bytes).unwrap();
    let broken = w.preserve(&args);
    assert_eq!(code(&broken), Some(3), "{broken:?}");
    let found = read();
    assert_eq!(found[1].1, "0", "{found:?}");
    assert!(found[3].1.parse::<u64>().unwrap() >= 1, "{found:?}");

    // each key alone is a usage error
    let alone = w.preserve(&["check", "good", "--metrics", file.to_str().unwrap()]);
    assert_eq!(code(&alone), Some(4), "{alone:?}");
    assert_eq!(code(&w.preserve(&["check", "good", "--backup", "chat"])), Some(4));
}

#[test]
fn the_restore_test_proves_a_file_and_says_so_when_it_could_prove_nothing_and_fails_what_differs() {
    let w = World::new();
    let proved = w.preserve(&["verify", "--format", "json"]);
    assert_eq!(code(&proved), Some(0), "{proved:?}");
    let j = json(&proved);
    assert_eq!((j["type"].clone(), j["result"].clone()), ("verify".into(), "verified".into()));
    let path = j["pairs"][0]["path"].as_str().unwrap().to_owned();
    assert!(["a.txt", "d/big.bin"].contains(&path.as_str()), "{path}");
    assert_eq!(j["pairs"][0]["bytes"], fs::metadata(w.root.join("home").join(&path)).unwrap().len());
    let text = w.preserve(&["verify"]);
    assert!(String::from_utf8_lossy(&text.stdout).starts_with("home -> good: verified ("), "{text:?}");
    assert!(w.markers().is_empty(), "a restore test writes nothing, so it has no marker");

    // a source that is edited since the backup proves nothing: not a pass, not a failure either
    w.edit(1);
    write_mode(&w.root.join("home/d/big.bin"), noise(300_001, 2), 0o644);
    let skipped = w.preserve(&["verify", "--format", "json"]);
    assert_eq!(code(&skipped), Some(1), "{skipped:?}");
    let j = json(&skipped);
    assert_eq!((j["result"].clone(), j["pairs"][0]["result"].clone()), ("skipped".into(), "skipped".into()));

    // a snapshot is taken of what is there now; the file is then changed in its content only, and its size and time
    // are put back: that is the difference a restore test exists to find
    w.backup();
    let file = w.root.join("home/d/big.bin");
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    let mut rotten = noise(300_001, 2);
    rotten[1000] ^= 1;
    write_mode(&file, rotten, 0o644);
    fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
    let a = w.root.join("home/a.txt");
    let modified = fs::metadata(&a).unwrap().modified().unwrap();
    write_mode(&a, "revision X\n", 0o644);
    fs::File::options().write(true).open(&a).unwrap().set_modified(modified).unwrap();
    let failed = w.preserve(&["verify", "--format", "json"]);
    assert_eq!(code(&failed), Some(3), "{failed:?}");
    assert_eq!(json(&failed)["pairs"][0]["result"], "failed");
    let text = w.preserve(&["verify"]);
    assert_eq!(code(&text), Some(3), "{text:?}");
    assert!(stderr(&text).contains("checksum"), "{}", stderr(&text));
    // nothing was written to the repository by any of this
    assert!(w.markers().is_empty());
    // the ledger has how the last one ended, as a word: not the file's name
    let failed = "_last_result{target=\"good\",job=\"verify\",result=\"failed\",cause=\"mismatch\"} 1";
    assert!(w.ledger().contains(failed), "{}", w.ledger());
    assert!(!w.ledger().contains("big.bin") && !w.ledger().contains("a.txt"), "{}", w.ledger());
}

#[test]
fn the_restore_test_of_a_source_that_was_never_backed_up_fails() {
    let w = World::new();
    // the declared pair's source is another tree than the one in the repository
    let other = w.root.join("other");
    mkdir(&other);
    write_mode(&other.join("x.txt"), "x", 0o644);
    let text = fs::read_to_string(&w.config)
        .unwrap()
        .replace(&w.root.join("home").display().to_string(), &other.display().to_string());
    write_mode(&w.config, text, 0o644);
    let out = w.preserve(&["verify"]);
    assert_eq!(code(&out), Some(3), "{out:?}");
}

#[test]
fn a_retention_that_keeps_nothing_or_a_check_of_no_parts_is_refused_when_the_configuration_is_read() {
    let w = World::new();
    for (from, to) in [("keep_last = 1", "keep_last = 0"), ("read_groups = 1", "read_groups = 0")] {
        let text = fs::read_to_string(&w.config).unwrap().replace(from, to);
        write_mode(&w.config, text, 0o644);
        let out = w.preserve(&["check", "good"]);
        assert_eq!(code(&out), Some(3), "{to}: {out:?}");
        assert_eq!(w.snapshots_or_zero(), 0, "the configuration is refused before anything is opened");
        write_mode(&w.config, fs::read_to_string(&w.config).unwrap().replace(to, from), 0o644);
    }
}

impl World {
    /// Snapshots of `good` if the configuration is accepted, else 0.
    fn snapshots_or_zero(&self) -> usize {
        let out = self.preserve(&["snapshots", "good", "--format", "json"]);
        if code(&out) == Some(0) { 1 } else { 0 }
    }
}
