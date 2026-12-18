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
