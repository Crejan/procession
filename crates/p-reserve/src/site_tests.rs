//! The verbs of the command line on a Mac's side of the seam, with a model of pledge's answer, against a local `sshd`
//! whose key an `ssh-agent` of the test holds. Where no `sshd` can run it says SKIPPED; with
//! `PRESERVE_REQUIRE_SSHD=1` that is a failure.

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use p_reserve_core::snapshot::machine::Machine;
use p_reserve_core::testing::Sshd;
use serde_json::Value;

use crate::guard::within;
use crate::owner::Reading;
use crate::site::model::{Model, answer};
use crate::site::{self, Answer, Targets, Without};
use crate::{maintain, repo, write};

struct Agent(Child);

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// This machine, without the question of a Mac about what the test's process may read.
pub(crate) fn machine() -> Machine {
    let mut machine = Machine::system();
    machine.access = None;
    machine
}

/// An agent on `socket` that holds `key`.
fn agent(socket: &Path, key: &Path) -> Agent {
    let quiet = |command: &mut Command| {
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    };
    let mut start = Command::new("ssh-agent");
    quiet(start.arg("-D").arg("-a").arg(socket));
    let mut agent = Agent(start.stdout(Stdio::piped()).spawn().expect("ssh-agent"));
    // The path is there before `ssh-agent` listens on it, and `ssh-add` does not try again: its first line, which it
    // prints once it listens, is waited for. Its output stays open for as long as the test needs the agent.
    let said = agent.0.stdout.take().expect("piped");
    let (line, said) = within("ssh-agent says where it listens", move || {
        let (mut said, mut line) = (BufReader::new(said), String::new());
        said.read_line(&mut line).expect("ssh-agent's output");
        (line, said)
    });
    assert!(line.starts_with("SSH_AUTH_SOCK="), "ssh-agent did not listen on its socket: {line:?}");
    agent.0.stdout = Some(said.into_inner());
    let mut add = Command::new("ssh-add");
    quiet(add.arg(key).env("SSH_AUTH_SOCK", socket));
    assert!(add.status().expect("ssh-add").success());
    agent
}

fn write_mode(path: &Path, text: &str, mode: u32) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A Mac whose pledge names a server of the test's own.
struct Mac {
    pledge: Model,
    targets: Targets,
    there: Answer,
    config: PathBuf,
    root: PathBuf,
    _agent: Agent,
    _sshd: Sshd,
    _dir: tempfile::TempDir,
}

impl Mac {
    fn start() -> Option<Mac> {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["home", "login"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        write_mode(&root.join("home/a.txt"), "hello\n", 0o644);
        let sshd = match Sshd::start(&root, Some(&root.join("login"))) {
            Ok(sshd) => sshd,
            Err(why) => {
                eprintln!("SKIPPED site test: {why}");
                assert!(std::env::var_os("PRESERVE_REQUIRE_SSHD").is_none(), "PRESERVE_REQUIRE_SSHD is set: {why}");
                return None;
            }
        };
        let socket = root.join("a.sock");
        let agent = agent(&socket, &sshd.key);
        // The identity is the agent's alone: no file of the private half is left.
        fs::remove_file(&sshd.key).unwrap();
        let pinned = fs::read_to_string(&sshd.known_hosts).unwrap();
        let mut words = pinned.split_whitespace().skip(1);
        let host_key = format!("{} {}", words.next().unwrap(), words.next().unwrap());
        let there = Answer { port: sshd.port, user: sshd.user.clone(), path: "chat".to_owned(), host_key, ..answer() };
        let pledge = Model::new(Err(Without::NoBackup));
        // as on a Mac, where the state directory's path has a space in it
        let targets = pledge.mac(&root.join("Application Support"), &socket);
        let config = root.join("p-reserve.toml");
        let text = format!(
            "ledger = \"{}\"\n[[source]]\nname = \"home\"\npath = \"{}\"\nsnapshot = \"never\"\n[[pair]]\nsource = \"home\"\n\
             target = \"site\"\n[site.retention]\nkeep_last = 1\n[site.check]\nread_groups = 1\n",
            root.join("state/ledger.prom").display(),
            root.join("home").display(),
        );
        write_mode(&config, &text, 0o644);
        Some(Mac { pledge, targets, there, config, root, _agent: agent, _sshd: sshd, _dir: dir })
    }

    /// A verb with `--format json`: its exit code and its records.
    fn verb(&self, args: &[&str]) -> (u8, Vec<Value>) {
        let config = self.config.to_str().unwrap();
        let (verb, rest) = args.split_first().unwrap();
        let all: Vec<&str> = [rest, &["--config", config, "--format", "json"]].concat();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let t = &self.targets;
        let code = match *verb {
            "snapshots" => repo::run_on(repo::Verb::Snapshots, &all, t, &Reading::Free, &mut out, &mut err),
            "ls" => repo::run_on(repo::Verb::Ls, &all, t, &Reading::Free, &mut out, &mut err),
            "restore" => repo::run_on(repo::Verb::Restore, &all, t, &Reading::Free, &mut out, &mut err),
            "run" => write::run_on(write::Verb::Run, &all, t, machine, &mut out, &mut err),
            "reprovision" => write::run_on(write::Verb::Reprovision, &all, t, machine, &mut out, &mut err),
            "prune" => maintain::run_on(
                maintain::Verb::Prune,
                &all,
                t,
                &Reading::Free,
                &p_reserve_core::zfs::System::default(),
                &mut out,
                &mut err,
            ),
            "check" => maintain::run_on(
                maintain::Verb::Check,
                &all,
                t,
                &Reading::Free,
                &p_reserve_core::zfs::System::default(),
                &mut out,
                &mut err,
            ),
            "verify" => maintain::run_on(
                maintain::Verb::Verify,
                &all,
                t,
                &Reading::Free,
                &p_reserve_core::zfs::System::default(),
                &mut out,
                &mut err,
            ),
            other => panic!("{other}"),
        };
        let records = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
            .collect();
        eprintln!("{args:?}: {code}: {}", String::from_utf8_lossy(&err));
        (code, records)
    }
}

/// Whether a record, or a part of one, has `cause` with this value.
fn says_cause(value: &Value, cause: &str) -> bool {
    match value {
        Value::Object(object) => {
            object.get("cause").is_some_and(|c| c == cause) || object.values().any(|v| says_cause(v, cause))
        }
        Value::Array(list) => list.iter().any(|v| says_cause(v, cause)),
        _ => false,
    }
}

#[test]
fn on_a_mac_every_verb_takes_the_sites_target_from_pledge_before_it_opens_the_repository() {
    let Some(mac) = Mac::start() else { return };
    let home = mac.root.join("home");
    let home = home.to_str().unwrap();
    let into = mac.root.join("restored");
    let verbs: [&[&str]; 8] = [
        &["reprovision", "site"],
        &["run"],
        &["snapshots", "site"],
        &["ls", "site", "latest", home],
        &["restore", "site", "latest", home, "--to", into.to_str().unwrap()],
        &["verify"],
        &["check", "site"],
        &["prune", "site"],
    ];

    // Without pledge's answer each ends failed with pledge's code, and nothing reaches the server.
    for (without, cause) in [(Without::NoBackup, "no-backup"), (Without::NotAdmitted, "refused")] {
        mac.pledge.says(Err(without));
        for args in verbs {
            let asked = mac.pledge.asked();
            let (code, records) = mac.verb(args);
            assert_eq!(code, 3, "{args:?}: {records:?}");
            assert!(records.iter().any(|r| says_cause(r, cause)), "{args:?}: {records:?}");
            assert!(mac.pledge.asked() > asked, "{args:?} did not ask");
        }
    }
    assert_eq!(fs::read_dir(mac.root.join("login")).unwrap().count(), 0);

    mac.pledge.says(Ok(mac.there.clone()));
    let mut shown = Vec::new();
    assert_eq!(site::run(&["--format", "json"], &mac.targets, &mut shown, &mut Vec::new()), 0);
    let shown: Value = serde_json::from_slice(&shown).unwrap();
    let password = shown["password"].as_str().expect("shown once").to_owned();
    let mut again = Vec::new();
    assert_eq!(site::run(&[], &mac.targets, &mut again, &mut Vec::new()), 0);
    assert!(!String::from_utf8(again).unwrap().contains(&password));

    for args in verbs {
        let asked = mac.pledge.asked();
        let (code, records) = mac.verb(args);
        assert_eq!(code, 0, "{args:?}: {records:?}");
        assert!(mac.pledge.asked() > asked, "{args:?} did not ask");
    }
    assert!(mac.root.join("login/chat/config").is_file());
    assert_eq!(fs::read(into.join("a.txt")).unwrap(), b"hello\n");

    // What pledge says now is where the next verb goes: no value was kept.
    mac.pledge.says(Ok(Answer { path: "other".to_owned(), ..mac.there.clone() }));
    let (code, records) = mac.verb(&["snapshots", "site"]);
    assert_eq!((code, records[0]["outcome"].as_str()), (3, Some("no-repository")), "{records:?}");
}

// What `preserve adopt` does to a repository another program made, with restic as that program and as the judge. It
// needs `restic` and an `sshd`; without either it says SKIPPED (`PRESERVE_TESTS_STRICT` makes that a failure).

mod adopt {
    use std::collections::BTreeSet;
    use std::process::Output;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::adopt::{self as verb, OldPassword};
    use crate::owner::fake::Person;
    use crate::owner::{self, Reading};

    const OLD: &str = "old-program-password-7Qz-sentinel";
    const THIRD: &str = "third-key-password-4Kd-sentinel";

    /// What the person types.
    struct Typed {
        password: &'static str,
        reads: AtomicUsize,
    }

    impl Typed {
        fn new(password: &'static str) -> Typed {
            Typed { password, reads: AtomicUsize::new(0) }
        }
    }

    impl OldPassword for Typed {
        fn read(&self) -> Result<String, String> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            Ok(self.password.to_owned())
        }
    }

    fn restic_there() -> bool {
        Command::new("restic").arg("version").output().is_ok_and(|o| o.status.success())
    }

    /// The Mac, and the repository of "the old program" in the account, which preserve has not touched: made by restic
    /// with the key `OLD`, a second key `THIRD`, and one snapshot of the home.
    struct World {
        mac: Mac,
        repo: PathBuf,
        own_file: PathBuf,
        snapshot: String,
    }

    impl World {
        fn start() -> Option<World> {
            let mac = Mac::start()?;
            if !restic_there() {
                eprintln!("SKIPPED adopt test: no `restic` binary on the path; this test did not run");
                assert!(std::env::var_os("PRESERVE_TESTS_STRICT").is_none(), "SKIPPED in strict mode: no restic");
                return None;
            }
            mac.pledge.says(Ok(mac.there.clone()));
            let mut shown = Vec::new();
            assert_eq!(site::run(&["--format", "json"], &mac.targets, &mut shown, &mut Vec::new()), 0);
            let repo = mac.root.join("login/chat");
            let own_file = mac.root.join("Application Support/repository-password");
            let world = World { mac, repo, own_file, snapshot: String::new() };
            Some(world)
        }

        fn restic(&self, password: &str, args: &[&str]) -> Output {
            Command::new("restic")
                .args(["--quiet", "--no-cache", "-r"])
                .arg(&self.repo)
                .args(args)
                .env("RESTIC_PASSWORD", password)
                .output()
                .unwrap()
        }

        fn restic_ok(&self, password: &str, args: &[&str]) -> Output {
            let out = self.restic(password, args);
            assert!(out.status.success(), "restic {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            out
        }

        /// The old program writes its repository: two keys, one snapshot of the home.
        fn written_by_the_old_program(&mut self) {
            self.restic_ok(OLD, &["init"]);
            let third = self.mac.root.join("third-password");
            write_mode(&third, THIRD, 0o600);
            self.restic_ok(OLD, &["key", "add", "--new-password-file", third.to_str().unwrap()]);
            self.restic_ok(OLD, &["backup", self.mac.root.join("home").to_str().unwrap()]);
            let listed: Value = serde_json::from_slice(&self.restic_ok(OLD, &["snapshots", "--json"]).stdout).unwrap();
            self.snapshot = listed[0]["id"].as_str().unwrap().to_owned();
        }

        /// The ids of the repository's keys.
        fn keys(&self) -> BTreeSet<String> {
            let listed: Value = serde_json::from_slice(&self.restic_ok(OLD, &["key", "list", "--json"]).stdout)
                .or_else(|_| serde_json::from_slice(&self.restic_ok(THIRD, &["key", "list", "--json"]).stdout))
                .unwrap();
            listed.as_array().unwrap().iter().map(|k| k["id"].as_str().unwrap().to_owned()).collect()
        }

        /// The id of the key that `password` opens, as restic says it.
        fn key_of(&self, password: &str) -> String {
            let listed: Value =
                serde_json::from_slice(&self.restic_ok(password, &["key", "list", "--json"]).stdout).unwrap();
            let current: Vec<&Value> = listed.as_array().unwrap().iter().filter(|k| k["current"] == true).collect();
            assert_eq!(current.len(), 1, "{listed}");
            current[0]["id"].as_str().unwrap().to_owned()
        }

        /// The files of the repository, with their sizes, for "changed nothing".
        fn files(&self) -> BTreeSet<(String, u64)> {
            let mut found = BTreeSet::new();
            let mut stack = vec![self.repo.clone()];
            while let Some(dir) = stack.pop() {
                for entry in fs::read_dir(&dir).unwrap() {
                    let entry = entry.unwrap();
                    if entry.file_type().unwrap().is_dir() {
                        stack.push(entry.path());
                    } else {
                        let name = entry.path().strip_prefix(&self.repo).unwrap().display().to_string();
                        found.insert((name, entry.metadata().unwrap().len()));
                    }
                }
            }
            found
        }

        /// `preserve adopt site` with `flags`, its exit code, its JSON records and stderr.
        fn adopt(&self, reading: &Reading, flags: &[&str], old: &Typed) -> (u8, Vec<Value>, String) {
            let config = self.mac.config.to_str().unwrap();
            let args: Vec<&str> = [&["site"][..], flags, &["--config", config, "--format", "json"]].concat();
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = verb::run_on(&args, &self.mac.targets, reading, old, &mut out, &mut err);
            let records = String::from_utf8(out)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
                .collect();
            let err = String::from_utf8(err).unwrap();
            eprintln!("adopt {flags:?}: {code}: {err}");
            (code, records, err)
        }
    }

    #[test]
    fn adopt_never_initialises_never_replaces_the_password_and_deletes_only_the_key_the_old_password_opened() {
        let Some(mut world) = World::start() else { return };
        let own_before = fs::read(&world.own_file).unwrap();
        let free = Reading::Free;

        // Nothing is there to adopt: nothing is made, and the password file stays.
        let (code, records, _) = world.adopt(&free, &["--retire"], &Typed::new(OLD));
        assert_eq!((code, records[0]["outcome"].as_str()), (3, Some("no-repository")), "{records:?}");
        assert!(!world.repo.exists(), "adopt made a repository");

        world.written_by_the_old_program();
        let (old_key, third_key) = (world.key_of(OLD), world.key_of(THIRD));
        let keys = world.keys();
        let files = world.files();
        assert_eq!(keys.len(), 2);

        // The person's yes comes first: with a no the old password is not even read, and nothing changes.
        let person = std::sync::Arc::new(Person::default());
        person.say(Some(false));
        let asks = Reading::Asks(std::sync::Arc::clone(&person) as std::sync::Arc<dyn owner::Owner>);
        let typed = Typed::new(OLD);
        let (code, _, _) = world.adopt(&asks, &["--retire"], &typed);
        assert_eq!((code, typed.reads.load(Ordering::SeqCst), person.prompts()), (3, 0, 1));
        assert_eq!(world.files(), files);

        // A password that opens no key: refused, nothing written.
        let (code, records, _) = world.adopt(&free, &["--retire"], &Typed::new("not-any-key-of-this-repository"));
        assert_eq!((code, records[0]["outcome"].as_str()), (3, Some("wrong-password")), "{records:?}");
        assert_eq!(world.files(), files);

        // Without --retire preserve's key is added, and every key that was there stays: restic opens with all three.
        let (code, records, _) = world.adopt(&free, &[], &Typed::new(OLD));
        assert_eq!(code, 0, "{records:?}");
        let added = records[0]["keys"]["added"].as_str().expect("a key was added").to_owned();
        assert_eq!(records[0]["keys"]["old"], old_key.as_str());
        assert_eq!(records[0]["keys"]["deleted"], Value::Null);
        assert_eq!(world.keys(), keys.iter().cloned().chain([added.clone()]).collect());
        let own = fs::read_to_string(&world.own_file).unwrap();
        for password in [OLD, THIRD, own.trim_end()] {
            world.restic_ok(password, &["snapshots"]);
        }
        // The repository is the one restic wrote, and it holds only what restic wrote and the key.
        assert_eq!(records[0]["snapshots"], 1);
        assert_eq!(records[0]["newest"]["id"], world.snapshot.as_str());
        assert!(records[0]["newest"]["program_version"].as_str().unwrap().starts_with("restic"), "{records:?}");
        // restic's snapshot is of the home at the path preserve backs up: its parent is found
        assert_eq!(records[0]["parent"]["snapshot"], world.snapshot.as_str(), "{records:?}");

        // With --retire only the old key goes: not the third, not preserve's.
        let (code, records, _) = world.adopt(&free, &["--retire"], &Typed::new(OLD));
        assert_eq!(code, 0, "{records:?}");
        assert_eq!(records[0]["keys"]["added"], Value::Null, "a second run adds nothing");
        assert_eq!(records[0]["keys"]["deleted"], old_key.as_str());
        let left: BTreeSet<String> = [third_key, added].into_iter().collect();
        assert_eq!(world.keys_with(THIRD), left);
        // the person's file is the one that was made, byte for byte
        assert_eq!(fs::read(&world.own_file).unwrap(), own_before);
    }

    impl World {
        /// As [`World::keys`], opened with `password` (the old one may be gone).
        fn keys_with(&self, password: &str) -> BTreeSet<String> {
            let listed: Value =
                serde_json::from_slice(&self.restic_ok(password, &["key", "list", "--json"]).stdout).unwrap();
            listed.as_array().unwrap().iter().map(|k| k["id"].as_str().unwrap().to_owned()).collect()
        }
    }

    #[test]
    fn the_old_password_reaches_no_argument_log_or_record() {
        let Some(mut world) = World::start() else { return };
        world.written_by_the_old_program();
        let free = Reading::Free;
        let wrong = "wrong-password-typed-by-mistake-9Hj-sentinel";
        let mut shown = String::new();

        // Every way the verb ends: a refused password, a takeover that keeps the old key, one that deletes it, and the
        // arguments that would carry a password. What it said, in either format, is read for both words.
        let (_, _, err) = world.adopt(&free, &[], &Typed::new(wrong));
        shown.push_str(&err);
        for flags in [&[][..], &["--retire"]] {
            let (code, records, err) = world.adopt(&free, flags, &Typed::new(OLD));
            assert_eq!(code, 0, "{records:?}");
            shown.push_str(&format!("{records:?}{err}"));
        }
        let config = world.mac.config.to_str().unwrap();
        let mut text = Vec::new();
        assert_eq!(
            verb::run_on(
                &["site", "--config", config],
                &world.mac.targets,
                &free,
                &Typed::new(OLD),
                &mut text,
                &mut Vec::new()
            ),
            3,
            "the old key is gone, so a text run ends wrong-password"
        );
        shown.push_str(&String::from_utf8(text).unwrap());
        for args in
            [vec!["site", "--old-password", OLD], vec!["site", &format!("--old-password={OLD}")], vec!["site", OLD]]
        {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = verb::run_on(&args, &world.mac.targets, &free, &Typed::new(OLD), &mut out, &mut err);
            assert_eq!(code, 4, "{args:?}");
            shown.push_str(&format!("{}{}", String::from_utf8_lossy(&out), String::from_utf8_lossy(&err)));
        }
        for word in [OLD, wrong] {
            assert!(!shown.contains(word), "{word} was shown");
        }

        // Nor is it in any file this run made: preserve's state, the ledger, the repository, the account.
        let mut stack = vec![world.mac.root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let entry = entry.unwrap();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    stack.push(entry.path());
                } else if kind.is_file() {
                    let bytes = fs::read(entry.path()).unwrap();
                    for word in [OLD, wrong] {
                        assert!(
                            !bytes.windows(word.len()).any(|w| w == word.as_bytes()),
                            "{word} is in {}",
                            entry.path().display()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn after_retire_the_old_password_opens_nothing_and_preserves_does() {
        let Some(mut world) = World::start() else { return };
        world.written_by_the_old_program();
        let (code, records, _) = world.adopt(&Reading::Free, &["--retire"], &Typed::new(OLD));
        assert_eq!(code, 0, "{records:?}");
        assert!(records[0]["keys"]["deleted"].is_string(), "{records:?}");

        // restic with the old password is refused, and the refusal changes nothing
        let files = world.files();
        let refused = world.restic(OLD, &["snapshots"]);
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("wrong password"), "{refused:?}");
        assert_eq!(world.files(), files);
        // preserve's own opens it: for restic, and for preserve, which lists the snapshot restic wrote
        let own = fs::read_to_string(&world.own_file).unwrap();
        let listed: Value =
            serde_json::from_slice(&world.restic_ok(own.trim_end(), &["snapshots", "--json"]).stdout).unwrap();
        assert_eq!(listed[0]["id"], world.snapshot.as_str());
        world.restic_ok(own.trim_end(), &["check"]);
        let (code, records) = world.mac.verb(&["snapshots", "site"]);
        assert_eq!(code, 0, "{records:?}");
        assert_eq!(records[0]["snapshots"][0]["id"], world.snapshot.as_str());
        // and the old password still opens nothing when it is typed again
        let (code, records, _) = world.adopt(&Reading::Free, &["--retire"], &Typed::new(OLD));
        assert_eq!((code, records[0]["outcome"].as_str()), (3, Some("wrong-password")), "{records:?}");
        assert_eq!(world.files(), files);
    }
}
