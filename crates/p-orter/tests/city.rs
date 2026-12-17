//! The check of the mail catalogue: the service's perform, through a `sudo` that is a shell script (it holds the sudo
//! rule's command line and gives the settings file), to the built runner, to the real `gc mail`, on a city of its own
//! in a new temporary directory, with a store of bd and dolt as a city in service has it. Never another city: gc is
//! always given `--city` and a `HOME` inside that directory. gc starts a dolt server for that store; every process
//! that names the directory is ended with the test (found in `/proc`: Linux only). Elsewhere, and without `gc`, `bd`
//! and `dolt` on the `PATH`, the test says SKIPPED, and fails when PORTER_TESTS_STRICT is set.
//!
//! Not run through this: sudo itself and a second account.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use p_act::rating::Rating;
use p_act::service::outcome::{Outcome, Why};
use p_act::service::{Actions, Approved, Caller};
use p_ermit::probe::{PROBE_ALL, assert_clean};
use p_orter::commands::actions;
use p_orter::service::PorterActions;
use p_orter::settings::Settings;
use serde_json::{Value, json};

const PERSON: &str = "jan";

fn find(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(program)).find(|p| p.is_file())
}

/// The processes whose command line names `dir`: what gc and bd started for the store in it.
fn naming(dir: &Path) -> Vec<i32> {
    let dir = dir.as_os_str().as_encoded_bytes();
    let Ok(all) = fs::read_dir("/proc") else { return Vec::new() };
    all.filter_map(|entry| {
        let entry = entry.ok()?;
        let pid: i32 = entry.file_name().to_str()?.parse().ok()?;
        let line = fs::read(entry.path().join("cmdline")).ok()?;
        line.windows(dir.len()).any(|w| w == dir).then_some(pid)
    })
    .collect()
}

fn put(path: &Path, content: &str, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

struct City {
    dir: tempfile::TempDir,
    gc: PathBuf,
    bd: PathBuf,
    actions: PorterActions,
}

impl Drop for City {
    fn drop(&mut self) {
        // The watchdog of gc and the server it watches both name the directory: ask all, then kill what stays.
        for (signal, wait) in [(libc::SIGTERM, 100), (libc::SIGKILL, 50)] {
            for _ in 0..wait {
                let left = naming(self.dir.path());
                if left.is_empty() {
                    return;
                }
                for pid in left {
                    // SAFETY: a signal to a process whose command line names this test's own new directory.
                    unsafe { libc::kill(pid, signal) };
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        eprintln!("processes of the throwaway city are left: {:?}", naming(self.dir.path()));
    }
}

/// Runs `program` in `dir` with an environment of the throwaway city's own.
fn run(program: &Path, dir: &Path, home: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new(program)
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("GC_DISABLE_USAGE_METRICS", "1")
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{program:?} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

impl City {
    fn new(gc: PathBuf, bd: &Path, dolt: &Path, account: &str) -> City {
        let dir = tempfile::Builder::new().prefix("porter-city").tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let at = |p: &str| dir.path().join(p);
        fs::create_dir_all(at("home")).unwrap();
        fs::create_dir_all(at("city/.gc")).unwrap();
        for (key, value) in [("user.name", "throwaway"), ("user.email", "throwaway@example.invalid")] {
            run(dolt, &at("home"), &at("home"), &["config", "--global", "--add", key, value]);
        }
        put(
            &at("city/city.toml"),
            "[workspace]\nname = \"throwaway\"\n\n[beads]\nprovider = \"bd\"\n\n\
             [[agent]]\nname = \"mayor\"\nstart_command = \"true\"\n\n[[named_session]]\ntemplate = \"mayor\"\n",
            0o644,
        );
        let settings = json!({
            "host": "city.test",
            "person": PERSON,
            "broker":
                {"address": "page.test:8443", "tls_root": "/nonexistent/ca.pem", "site_ca": "/nonexistent/ca.pub"},
            "sudo": at("sudo"),
            "runner": env!("CARGO_BIN_EXE_porter"),
            "catalogues": {"mail": {"account": account, "home": at("home"), "city": at("city"), "gc": gc}},
        });
        put(&at("porter.json"), &settings.to_string(), 0o600);
        // Only the rule's command line passes. It also sets a variable of gc, which the runner must not hand on.
        p_ermit::spawn::stand_in::write(
            &at("sudo"),
            &format!(
                "#!/bin/sh\n[ \"$1 $2 $3 $4 $6 $7\" = \"-n -u {account} -- run mail\" ] || exit 1\n\
                 shift 4; runner=$1; shift\nGC_ALIAS=mayor GC_AGENT=mayor exec \"$runner\" --config '{}' \"$@\"\n",
                at("porter.json").display()
            ),
            0o755,
        );
        let actions = actions(&Settings::load(&at("porter.json")).unwrap());
        // From here on there may be processes to end.
        let city = City { dir, gc, bd: bd.to_owned(), actions };
        run(bd, &city.path("city"), &city.path("home"), &["init", "--prefix", "th", "--quiet"]);
        city
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// `gc mail ...` on this city, as its own agents use it.
    fn gc(&self, args: &[&str]) -> Value {
        let city = self.path("city");
        let words = [&["--city", city.to_str().unwrap(), "mail"], args, &["--json"]].concat();
        serde_json::from_slice(&run(&self.gc, &city, &self.path("home"), &words)).unwrap()
    }

    fn mail(&self, from: &str, to: &str, subject: &str, body: &str) -> String {
        let sent = self.gc(&["send", to, "--from", from, "-s", subject, "-m", body]);
        sent["id"].as_str().unwrap().to_owned()
    }

    fn message(&self, id: &str) -> Value {
        self.gc(&["peek", id])["message"].clone()
    }

    /// How many mails the city holds, of anyone to anyone, counted in its store: `gc mail inbox` of a name that is a
    /// session of the city takes gc about four seconds (it looks the session up in the store some twenty times).
    fn mails(&self) -> usize {
        let city = self.path("city");
        let listed =
            run(&self.bd, &city, &self.path("home"), &["list", "--json", "--type=message", "--all", "--limit", "0"]);
        serde_json::from_slice::<Vec<Value>>(&listed).unwrap().len()
    }

    /// An approved call of `person`'s agent, as the core performs it.
    fn perform_for(&self, person: &str, action: &str, params: &[&str]) -> (Outcome, String) {
        let params: Vec<String> = params.iter().map(|p| (*p).to_owned()).collect();
        let approved = Approved { rating: Rating::HARMLESS, host_text: true };
        self.actions.perform(&Caller::new(person, Vec::new()), approved, "call", i64::MAX, action, &params)
    }

    fn done(&self, action: &str, params: &[&str]) -> Vec<Value> {
        match self.perform_for(PERSON, action, params) {
            (Outcome::Done { rc: 0, answer }, _) => answer
                .lines()
                .map(|line| {
                    assert_clean(line);
                    serde_json::from_str(line).unwrap()
                })
                .collect(),
            other => panic!("{action} {params:?}: {other:?}"),
        }
    }

    fn refused(&self, action: &str, params: &[&str]) {
        let (outcome, why) = self.perform_for(PERSON, action, params);
        assert_eq!(outcome, Outcome::Refused(Why::NotAllowed), "{action} {params:?}: {why}");
    }
}

/// A city of its own, or None where the test cannot run (it has said so, and fails in strict mode).
fn throwaway_city() -> Option<City> {
    // SAFETY: `geteuid` has no preconditions.
    let euid = unsafe { libc::geteuid() };
    let account = p_ermit::peer::account_of(euid);
    let programs = (find("gc"), find("bd"), find("dolt"));
    let here = cfg!(target_os = "linux") && euid != 0;
    let ((Some(gc), Some(bd), Some(dolt)), Some(account), true) = (programs, account, here) else {
        eprintln!(
            "SKIPPED: not Linux, gc, bd or dolt not on the PATH, or running as root or as an account without a name"
        );
        assert!(std::env::var_os("PORTER_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
        return None;
    };
    Some(City::new(gc, &bd, &dolt, &account))
}

// The two tests are one check in two cities, which run beside each other: a call of gc that names a session of the
// city (mayor) takes it two to four seconds, since it looks the session up in the store some twenty times.

#[test]
fn the_service_reads_only_the_mail_of_human_in_a_city_with_real_gc_mail() {
    let Some(city) = throwaway_city() else { return };
    let dirty = format!("subject {PROBE_ALL}");
    let first = format!("first {PROBE_ALL}\nsecond");
    // The three sends go together, so the order of the inbox below is not the order they were made in.
    let (incoming, other, foreign) = std::thread::scope(|scope| {
        let incoming = scope.spawn(|| city.mail("mayor", "human", &dirty, &first));
        let other = scope.spawn(|| city.mail("mayor", "human", "another", "text"));
        let foreign = scope.spawn(|| city.mail("human", "mayor", "for the mayor", "text"));
        (incoming.join().unwrap(), other.join().unwrap(), foreign.join().unwrap())
    });

    // The inbox is human's, and what others wrote comes out by the rule for strings.
    let inbox = city.done("mail inbox", &[]);
    let mut ids: Vec<&str> =
        inbox.iter().filter(|r| r["type"] == "message").map(|r| r["id"].as_str().unwrap()).collect();
    ids.sort_unstable();
    let mut both = [incoming.as_str(), other.as_str()];
    both.sort_unstable();
    assert_eq!(ids, both);
    assert_eq!(inbox.last().unwrap()["messages"], 2);
    let shown = inbox.iter().find(|r| r["id"] == incoming.as_str()).unwrap();
    assert!(shown["subject"].as_str().unwrap().contains("\\u{202e}"), "{shown}");

    // Peek leaves a mail unread, read and mark read do not.
    let peeked = city.done("mail peek", &[&incoming]);
    assert_eq!((peeked[0]["from"].as_str(), peeked[0]["body"][1].as_str()), (Some("mayor"), Some("second")));
    assert_eq!(city.message(&incoming)["read"], false);
    assert_eq!(city.done("mail read", &[&incoming])[0]["read"], true);
    assert_eq!(city.message(&incoming)["read"], true);
    assert_eq!(city.done("mail mark read", &[&other])[0]["id"], other.as_str());
    assert_eq!(city.message(&other)["read"], true);

    // A mail that is not to human is not shown, marked or replied to, though gc takes its identifier.
    for action in ["mail peek", "mail read", "mail mark read"] {
        city.refused(action, &[&foreign]);
    }
    city.refused("mail reply", &[&foreign, "human", "s"]);
    assert_eq!(city.message(&foreign)["read"], false);

    // An identifier gc does not know is no success.
    assert_eq!(city.perform_for(PERSON, "mail read", &["th-wisp-none"]).0, Outcome::Unavailable);
}

#[test]
fn the_service_writes_only_as_human_to_one_recipient_in_a_city_with_real_gc_mail() {
    let Some(city) = throwaway_city() else { return };
    let incoming = city.mail("mayor", "human", "to human", "text");

    // Send is from human to one recipient, and every parameter is a value, whatever it looks like.
    let sent = city.done("mail send", &["mayor", "a subject --priority=0", "--notify", "@/etc/hostname"]);
    let made = city.message(sent[0]["id"].as_str().unwrap());
    assert_eq!(
        [&made["from"], &made["to"], &made["subject"], &made["body"]],
        ["human", "mayor", "a subject --priority=0", "--notify\n\n@/etc/hostname"]
    );
    // The runner holds the parameters to the catalogue itself: it does not rely on the service that calls it. A subject
    // that begins with `-` would be a flag of bd.
    let mails = city.mails();
    assert_eq!(mails, 2, "the count must see the two mails made so far");
    city.refused("mail send", &["--all", "s"]);
    city.refused("mail send", &["mayor,human", "s"]);
    city.refused("mail send", &["mayor", "--title=other"]);
    city.refused("mail reply", &[&incoming, "mayor", "--title=other"]);
    city.refused("mail peek", &["--help"]);

    // Reply goes to the sender and only if `to` names the sender; it is from human although sudo's side had set the
    // variables gc takes a sender from.
    city.refused("mail reply", &[&incoming, "human", "s"]);
    assert_eq!(city.mails(), mails, "a refused call has made a mail");
    let replied = city.done("mail reply", &[&incoming, "mayor", "re", "a paragraph"]);
    let reply = city.message(replied[0]["id"].as_str().unwrap());
    assert_eq!([&reply["from"], &reply["to"], &reply["reply_to"]], ["human", "mayor", incoming.as_str()]);
    // A reply with no paragraph.
    city.done("mail reply", &[&incoming, "mayor", "subject only"]);

    // Another person's agent is performed nothing, approved or not.
    let mails = city.mails();
    let (outcome, _) = city.perform_for("eva", "mail send", &["mayor", "s"]);
    assert_eq!(outcome, Outcome::Refused(Why::NotAllowed));
    assert_eq!(city.mails(), mails);
}
