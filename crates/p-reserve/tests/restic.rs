#![cfg(all(feature = "engine-tests", not(target_os = "macos")))]
//! Built only with the engine and its test helper: `cargo test -p p-reserve --features engine-tests`. It needs a
//! `restic` on the PATH; without one the test says SKIPPED and counts as not run (with `PRESERVE_TESTS_STRICT` set it
//! fails instead).
//!
//! The move of a host's off-site backup from restic to preserve keeps the repository: restic writes it, preserve goes
//! on in it, and restic is the judge of what preserve wrote.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PASSWORD: &str = "pw-for-the-restic-test";

fn write_mode(path: &Path, bytes: impl AsRef<[u8]>, mode: u32) {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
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

fn restic_available() -> bool {
    Command::new("restic").arg("version").output().is_ok_and(|o| o.status.success())
}

/// A test that cannot run where it is run says SKIPPED (and counts as not run); with `PRESERVE_TESTS_STRICT` set it
/// fails instead.
fn skip(why: &str) {
    assert!(std::env::var_os("PRESERVE_TESTS_STRICT").is_none(), "SKIPPED in strict mode: {why}");
    eprintln!("SKIPPED: {why}; this test did not run");
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl World {
    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn restic(&self, args: &[&str]) -> Output {
        let out = Command::new("restic")
            .args(["--quiet", "--no-cache", "-r"])
            .arg(self.repo())
            .args(args)
            .env("RESTIC_PASSWORD", PASSWORD)
            .output()
            .unwrap();
        assert!(out.status.success(), "restic {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        out
    }

    fn preserve(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_preserve"))
            .args(args)
            .args(["--config", self.root.join("p-reserve.toml").to_str().unwrap()])
            .output()
            .unwrap()
    }

    /// What `restic forget --dry-run` would remove for these rules, and what preserve's dry-run prune of `target`, which
    /// sets the same rules, forgets: the ids of both.
    fn forgotten(&self, target: &str, rules: &[&str]) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut args = vec!["forget", "--dry-run", "--json"];
        args.extend_from_slice(rules);
        let groups: serde_json::Value = serde_json::from_slice(&self.restic(&args).stdout).unwrap();
        let restic = groups
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|group| group["remove"].as_array().cloned().unwrap_or_default())
            .map(|snapshot| snapshot["id"].as_str().unwrap().to_owned())
            .collect();
        let out = self.preserve(&["prune", target, "--dry-run", "--format", "json"]);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        let said: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let preserve = said["forgotten"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect();
        (restic, preserve)
    }

    fn snapshots(&self) -> Vec<serde_json::Value> {
        serde_json::from_slice(&self.restic(&["snapshots", "--json"]).stdout).unwrap()
    }
}

fn files_of(tree: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![tree.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push((path.strip_prefix(tree).unwrap().to_owned(), fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

/// The restore of `tree` from the snapshot `id` by preserve, found equal to the tree's files, byte for byte.
fn assert_restores_equal(w: &World, id: &str, tree: &Path, into: &str) {
    let into = w.root.join(into);
    let out = w.preserve(&["restore", "data", id, tree.to_str().unwrap(), "--to", into.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(files_of(&into), files_of(tree), "{} restored by preserve", tree.display());
}

#[test]
fn continues_a_repository_restic_wrote() {
    if !restic_available() {
        return skip("no `restic` binary on the path");
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let w = World { _dir: dir, root: root.clone() };
    let (home, docs) = (root.join("home"), root.join("docs"));
    for tree in [&home, &docs] {
        fs::create_dir_all(tree.join("d")).unwrap();
        write_mode(&tree.join("d/big.bin"), noise(300_000, 1), 0o644);
    }
    write_mode(&root.join("pw"), format!("{PASSWORD}\n"), 0o600);

    // restic writes: a history over a month end and a 29 February (2024 is a leap year), then its own forget and prune
    w.restic(&["init"]);
    let backup = |tree: &Path, time: &str, revision: usize| {
        write_mode(&tree.join("note.txt"), format!("revision {revision} at {time}\n"), 0o644);
        w.restic(&["backup", "--time", &format!("{time} 12:00:00"), tree.to_str().unwrap()]);
    };
    let days = [
        "2024-01-31",
        "2024-02-28",
        "2024-02-29",
        "2024-03-01",
        "2024-03-25",
        "2024-03-26",
        "2024-03-27",
        "2024-03-28",
        "2024-03-30",
        "2024-03-31",
    ];
    for (i, day) in days.iter().enumerate() {
        backup(&home, day, i);
    }
    // the newest of this tree is 29 February: counted back a month it is 29 January, and 31 January is within
    for (i, day) in ["2024-01-31", "2024-02-29"].iter().enumerate() {
        backup(&docs, day, i);
    }
    w.restic(&["forget", "--keep-last", "100", "--prune"]);
    let written = w.snapshots().len();
    assert_eq!(written, days.len() + 2);

    // preserve's configuration for it: the host's names, the same trees at the same paths, and one target per rule set
    let mut text = format!("ledger = \"{}\"\n\n", root.join("state/ledger.prom").display());
    for (name, tree) in [("home", &home), ("docs", &docs)] {
        text.push_str(&format!("[[source]]\nname = \"{name}\"\npath = \"{}\"\n\n", tree.display()));
    }
    let rules = [
        (
            "data",
            "keep_daily = 7\nkeep_weekly = 4\nkeep_monthly = 12",
            vec!["--keep-daily", "7", "--keep-weekly", "4", "--keep-monthly", "12"],
        ),
        ("within-month", "keep_within = \"1m\"", vec!["--keep-within", "1m"]),
        ("within-days-hours", "keep_within = \"2d12h\"", vec!["--keep-within", "2d12h"]),
        (
            "within-month-monthly",
            "keep_within = \"1m\"\nkeep_monthly = \"unlimited\"",
            vec!["--keep-within", "1m", "--keep-monthly", "unlimited"],
        ),
    ];
    for (name, rule, _) in &rules {
        text.push_str(&format!(
            "[[target]]\nname = \"{name}\"\nrepository = \"{}\"\npassword_file = \"{}\"\n[target.retention]\n{rule}\n\n",
            w.repo().display(),
            root.join("pw").display(),
        ));
    }
    for source in ["home", "docs"] {
        text.push_str(&format!("[[pair]]\nsource = \"{source}\"\ntarget = \"data\"\n\n"));
    }
    write_mode(&root.join("p-reserve.toml"), text, 0o644);

    // preserve reads restic's history: for each rule set it forgets what restic's forget would, the durations
    // included (a month back from 31 March is 2 March in restic, and from 29 February it is 29 January)
    let mut forgetting = 0;
    for (name, _, restic_rules) in &rules[1..] {
        let (restic, preserve) = w.forgotten(name, restic_rules);
        assert_eq!(preserve, restic, "target {name}, the rules {restic_rules:?}");
        forgetting += restic.len();
    }
    assert!(forgetting >= 8, "the comparison has to forget something to show anything: {forgetting}");

    // preserve writes: the first run finds restic's newest snapshot of the tree as its parent, and what it stored
    // restores byte for byte, by preserve and by restic
    let out = w.preserve(&["run"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let all = w.snapshots();
    assert_eq!(all.len(), written + 2);
    for tree in [&home, &docs] {
        let mut of_tree: Vec<_> = all.iter().filter(|s| s["paths"][0] == tree.to_str().unwrap()).collect();
        of_tree.sort_by_key(|s| s["time"].as_str().unwrap().to_owned());
        let (first_by_preserve, restics_newest) = (of_tree[of_tree.len() - 1], of_tree[of_tree.len() - 2]);
        assert_eq!(
            first_by_preserve["parent"],
            restics_newest["id"],
            "the parent of the first run in {}",
            tree.display()
        );
        let (id, name) = (first_by_preserve["id"].as_str().unwrap(), tree.file_name().unwrap().to_str().unwrap());
        assert_restores_equal(&w, id, tree, &format!("restored-by-preserve-{name}"));
        let by_restic = root.join(format!("restored-by-restic-{name}"));
        w.restic(&["restore", id, "--target", by_restic.to_str().unwrap()]);
        assert_eq!(files_of(&by_restic.join(tree.strip_prefix("/").unwrap())), files_of(tree));
    }

    // preserve prunes with data's rules as restic's forget would, and restic finds the repository sound
    let (restic, preserve) = w.forgotten("data", &rules[0].2);
    assert_eq!(preserve, restic, "data's rules");
    assert!(!preserve.is_empty(), "data's rules forget something of this history");
    let out = w.preserve(&["prune", "data"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let left: BTreeSet<String> = w.snapshots().iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect();
    assert_eq!(left.len(), all.len() - preserve.len());
    assert!(preserve.iter().all(|id| !left.contains(id)));
    w.restic(&["check", "--read-data"]);
}

#[test]
fn a_first_backup_over_snapshots_restic_wrote_of_the_same_tree_under_another_path_stores_no_blob_the_repository_holds()
{
    use p_reserve_core::engine::Engine as _;
    use p_reserve_core::rustic::{Location, RusticEngine, adopt};

    if !restic_available() {
        return skip("no `restic` binary on the path");
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let w = World { _dir: dir, root: root.clone() };
    let tree = root.join("mount/home");
    fs::create_dir_all(tree.join("d")).unwrap();
    write_mode(&tree.join("d/big.bin"), noise(600_000, 7), 0o644);
    write_mode(&tree.join("small.txt"), "a small file\n", 0o644);
    w.restic(&["init"]);
    // the old program backed up a mount of its own, under that mount's path
    w.restic(&["backup", tree.to_str().unwrap()]);
    let before = w.snapshots().len();

    // preserve takes the repository over and backs up the same files under the path they have on the Mac
    let own = "preserve-own-password";
    let location = Location::local(w.repo().to_str().unwrap());
    let next = Path::new("/Users/someone");
    let adopted = adopt(&location, PASSWORD, own, true, Some(next)).unwrap();
    assert_eq!((adopted.parent.as_deref(), adopted.snapshots), (None, 1), "another path has no parent");
    let engine = RusticEngine::open(&location, own).unwrap();
    let stored = engine.backup_as(&tree, next, &["home".to_owned()], &[]).unwrap();
    // what a backup stores that the repository holds already is nothing: the data and the trees are found by their hashes
    assert!(stored.added_bytes < 4096, "the backup stored {} bytes that the repository holds", stored.added_bytes);
    assert_eq!(stored.files, 2);

    // restic is the judge: with preserve's password, over everything both programs wrote, and the old key is gone
    let own_file = root.join("own");
    write_mode(&own_file, own, 0o600);
    let out = Command::new("restic")
        .args(["--quiet", "--no-cache", "-r"])
        .arg(w.repo())
        .args(["check", "--read-data"])
        .env("RESTIC_PASSWORD_FILE", &own_file)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(
        !Command::new("restic")
            .args(["--quiet", "--no-cache", "-r"])
            .arg(w.repo())
            .arg("snapshots")
            .env("RESTIC_PASSWORD", PASSWORD)
            .output()
            .unwrap()
            .status
            .success()
    );
    let listed: serde_json::Value = serde_json::from_slice(
        &Command::new("restic")
            .args(["--quiet", "--no-cache", "--json", "-r"])
            .arg(w.repo())
            .arg("snapshots")
            .env("RESTIC_PASSWORD_FILE", &own_file)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert_eq!(listed.as_array().unwrap().len(), before + 1);
}
