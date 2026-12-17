//! `pledge setup` and `pledge status` over `control.sock`, and what the command line does with them: in temporary
//! directories, with bundles made here, against stand-ins.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::rand::SystemRandom;
use ring::signature::{
    ECDSA_P256_SHA256_ASN1_SIGNING, ECDSA_P384_SHA384_ASN1_SIGNING, EcdsaKeyPair, EcdsaSigningAlgorithm, KeyPair as _,
};
use serde_json::{Value, json};

use crate::broker_state::Applied;
use crate::cli::Failure;
use crate::config::Config;
use crate::control::{Client, Code};
use crate::dialog::{Answer, Outcome, Wait};
use crate::enrolment::Enrolment;
use crate::holder::{Ask, KeyType};
use crate::holder_double::{Script, ScriptedHolder, Step};
use crate::record::Record;
use crate::setup::PURPOSES;
use crate::setup_client::{Surroundings, with_code};
use crate::setup_code::{SetupCode, Tagged};
use crate::shared::KeyMeta;
use crate::site_bundle::SiteBundle;
use crate::terminal::Typed;
use crate::testing::guard::{HANG_GUARD, holds};
use crate::testing::{Rig, TestDir, write_settings};
use crate::vpn::VpnRequest;
use crate::vpn_profile::Host;

const CODE: &str = "TEST-CODE-ONLY-2345";
const EXAMPLE: &[u8] = include_bytes!("../contrib/kim-harbor.pledge");
const TLS_ROOT: &str = include_str!("../testdata/tls_root.pem");
const OTHER_KEY: &str = include_str!("../testdata/other_key.pub");
// The example bundle's anchors, as `openssl x509 -fingerprint -sha256` and `ssh-keygen -l` print them.
const FINGERPRINTS: [&str; 3] = [
    "TLS root: CC:D6:71:97:64:67:5F:AB:F9:13:8F:C6:46:95:F4:2C:07:21:FF:D6:B5:C4:5A:BC:C7:74:A3:29:8E:D0:96:5F",
    "approvals CA: SHA256:9yZrV32hcySsDjcxxPflrjN+dSVFdX4OJY4BRi1xCXM",
    "SSH CA: SHA256:y1054pQV/92oJHyxC0+CV/lY6ubjfeAiSN0ItuUgNtQ",
];

const YES: Outcome<Answer> = Outcome::Answer(Answer::Yes(true));
const NO: Outcome<Answer> = Outcome::Answer(Answer::Yes(false));

fn code() -> SetupCode {
    SetupCode::parse(CODE).expect("code")
}

/// The example's document, on a broker's address where nothing listens, good for a day by the rig's clock.
fn doc() -> Value {
    let envelope: Value = serde_json::from_slice(EXAMPLE).expect("json");
    let doc = STANDARD.decode(envelope["doc"].as_str().expect("doc")).expect("base64");
    let mut doc: Value = serde_json::from_slice(&doc).expect("json");
    doc["broker"]["address"] = "127.0.0.1:1".into();
    doc["expires"] = at(86_400);
    doc
}

/// The `vpn` of the example bundle that has one. Its other anchors are those of [`doc`].
fn vpn() -> Value {
    let envelope: Value = serde_json::from_slice(include_bytes!("../contrib/eva-lab.pledge")).expect("json");
    let doc = STANDARD.decode(envelope["doc"].as_str().expect("doc")).expect("base64");
    let doc: Value = serde_json::from_slice(&doc).expect("json");
    assert!(doc["vpn"].is_object());
    doc["vpn"].clone()
}

/// The time `seconds` after the rig's clock.
fn at(seconds: i64) -> Value {
    p_act::Timestamp::from_unix(1_800_000_000 + seconds).expect("time").to_string().into()
}

fn seal(doc: &Value) -> Vec<u8> {
    let doc = doc.to_string();
    let mac = code().tag(Tagged::PledgeSetup, doc.as_bytes());
    json!({"doc": STANDARD.encode(&doc), "mac": STANDARD.encode(mac)}).to_string().into_bytes()
}

fn bundle() -> Vec<u8> {
    seal(&doc())
}

fn connect(rig: &Rig) -> UnixStream {
    let (client, server) = UnixStream::pair().expect("pair");
    let shared = Arc::clone(&rig.shared);
    thread::spawn(move || crate::control::serve(&shared, server));
    client
}

fn call(rig: &Rig, name: &str, args: &Value) -> Value {
    let mut stream = connect(rig);
    let line = json!({"schema_version": 1, "type": "command", "ref": "1", "name": name, "args": args});
    stream.write_all(format!("{line}\n").as_bytes()).expect("write");
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).expect("read");
    serde_json::from_str(&reply).expect("json")
}

fn setup_with(rig: &Rig, bundle: &[u8], code: &str) -> Value {
    call(rig, "setup", &json!({"bundle": STANDARD.encode(bundle), "code": code}))
}

fn setup(rig: &Rig, bundle: &[u8]) -> Value {
    setup_with(rig, bundle, CODE)
}

fn error(reply: &Value) -> &str {
    reply["error"].as_str().unwrap_or("none")
}

/// A rig with `config` as its `config.json`.
fn rig_with(answers: impl IntoIterator<Item = Outcome<Answer>>, config: &Value) -> Rig {
    Rig::configured(answers, |dir| write_settings(&dir.join("config.json"), &config.to_string()))
}

/// Files, each with its mode and content.
type Files = BTreeMap<PathBuf, (u32, Vec<u8>)>;

/// Every file below `dir`.
fn files(dir: &Path) -> Files {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(dir).expect("dir") {
        let path = entry.expect("entry").path();
        let meta = fs::symlink_metadata(&path).expect("meta");
        if meta.is_dir() {
            found.extend(files(&path));
        } else {
            let content = fs::read(&path).unwrap_or_default();
            found.insert(path, (meta.permissions().mode(), content));
        }
    }
    found
}

/// What a test compares: the files, the record among them, and what pledge has in memory.
fn state(rig: &Rig) -> (Files, usize, bool, Option<String>) {
    let config = rig.shared.approvals.config();
    (
        files(rig.dir.path()),
        rig.shared.keys.read().expect("keys").len(),
        rig.shared.link().is_some(),
        config.person.clone(),
    )
}

fn stop(rig: &Rig) {
    if let Some(link) = rig.shared.link() {
        link.stop();
    }
}

#[track_caller]
fn eventually(what: &str, f: impl FnMut() -> bool) {
    holds(what, f);
}

/// Whether `text` holds the code, in any form a person or a program writes it.
fn has_code(text: &str) -> bool {
    let upper = text.to_ascii_uppercase();
    upper.contains(CODE) || upper.contains(&CODE.replace('-', "")) || upper.contains(&CODE.replace('-', " "))
}

#[test]
fn a_setup_makes_four_keys_the_configuration_and_a_request_that_answers_the_bundle() {
    let own = json!({
        "hosts": [{"host": "a.example", "key": OTHER_KEY.trim()}],
        "services": [{"host": "a.example", "name": "probe", "url": "http://127.0.0.1:8443/mcp"}],
        "tls_root": TLS_ROOT, "deadline_seconds": 90, "max_waiting": 3,
    });
    let rig = rig_with([YES], &own);
    let bundle = bundle();
    let reply = setup(&rig, &bundle);
    assert_eq!(reply["result"], "ok", "{reply}");

    // The request opens under the same code and answers the bundle with the keys there are.
    let file = STANDARD.decode(reply["data"]["enrolment"].as_str().expect("enrolment")).expect("base64");
    let request = Enrolment::open(&file, &code()).expect("opens under the same code");
    let opened = SiteBundle::open(&bundle, &code()).expect("bundle");
    assert!(request.answers(&opened), "{request:?}");
    assert_eq!(request.at.unix(), 1_800_000_000, "by pledge's own clock");
    let line = |purpose: &str| {
        let line = rig.shared.key_with_purpose(purpose).expect("key").public_line();
        line.rsplit_once(" pledge ").expect("comment").0.to_owned()
    };
    assert_eq!(
        [&request.keys.confirmed, &request.keys.automatic, &request.keys.delegation, &request.keys.connection]
            .map(ToString::to_string),
        PURPOSES.map(line)
    );
    assert_eq!(rig.shared.keys.read().expect("keys").len(), 4);

    // config.json: the person's own members as they were, the person and the broker from the bundle.
    let path = rig.dir.path().join("config.json");
    assert_eq!(fs::metadata(&path).expect("meta").permissions().mode() & 0o7777, 0o600);
    let mut written: Value = serde_json::from_slice(&fs::read(&path).expect("read")).expect("json");
    let expected = json!({
        "address": "127.0.0.1:1", "server_name": "page.example", "tls_root": TLS_ROOT,
        "site_ca": doc()["approvals_ca"], "ssh_ca": doc()["ssh_ca"], "site": "harbor",
    });
    assert_eq!(written["broker"], expected);
    assert_eq!(written["person"], "kim");
    for member in ["person", "broker"] {
        written.as_object_mut().expect("object").remove(member);
    }
    assert_eq!(written, own);
    assert!(!rig.dir.path().join("config.json.new").exists());
    Config::load(&path).expect("pledge starts on it");

    // One question, which names everything; one entry, without the code and without the tag.
    let shown = rig.shown();
    let questions: Vec<&String> = shown.iter().filter(|text| text.starts_with("confirm ")).collect();
    assert_eq!(questions.len(), 1, "{shown:?}");
    for words in ["site: harbor", "person: kim", "broker: 127.0.0.1:1 (TLS name page.example)"]
        .into_iter()
        .chain(PURPOSES)
        .chain(FINGERPRINTS)
    {
        assert!(questions[0].contains(words), "{words} is not in {}", questions[0]);
    }
    let record = rig.record();
    let events: Vec<&str> = record.iter().filter_map(|e| e["event"].as_str()).collect();
    assert_eq!(events[..5], ["key-created", "key-created", "key-created", "key-created", "setup"]);
    let entry = record.iter().find(|e| e["event"] == "setup").expect("setup");
    assert_eq!(entry["keys"]["connection"], rig.shared.key_with_purpose("connection").expect("key").fingerprint);
    assert_eq!(entry["bundle"], opened.hash().to_string());
    let kept = format!("{record:?}{shown:?}{}", String::from_utf8_lossy(&file));
    assert!(!has_code(&kept), "{kept}");
    let mac: Value = serde_json::from_slice(&bundle).expect("json");
    assert!(!format!("{record:?}{shown:?}").contains(mac["mac"].as_str().expect("mac")));

    // The broker link runs, without a restart.
    let link = rig.shared.link().expect("started");
    eventually("it tries the broker", || link.status().last_failure.is_some());
    assert_eq!(link.status().last_failure.expect("failure").0.as_str(), "unreachable");
    assert_eq!(rig.shared.approvals.config().max_waiting(), 3, "what was read at the start stays");
    stop(&rig);
}

#[test]
fn a_bundle_or_a_code_that_is_not_good_makes_nothing_and_asks_nobody() {
    let expired = seal(&{
        let mut doc = doc();
        doc["expires"] = at(0);
        doc
    });
    let with = |member: &str, value: Value| {
        let mut doc = doc();
        doc[member] = value;
        seal(&doc)
    };
    let changed = {
        let mut envelope: Value = serde_json::from_slice(&bundle()).expect("json");
        let mut doc = doc();
        doc["person"] = "eve".into();
        envelope["doc"] = STANDARD.encode(doc.to_string()).into();
        envelope.to_string().into_bytes()
    };
    for (what, file, typed, expected) in [
        ("another code", bundle(), "TEST-CODE-ONLY-2346", "tag-mismatch"),
        ("a document changed on its way", changed, CODE, "tag-mismatch"),
        ("a code with a 0", bundle(), "TEST-C0DE-ONLY-2345", "bad-code"),
        ("a code that is too short", bundle(), "TEST-CODE-ONLY", "bad-code"),
        ("no code", bundle(), "", "bad-code"),
        ("no envelope", b"{}".to_vec(), CODE, "bad-bundle"),
        ("no JSON", b"PK\x03\x04".to_vec(), CODE, "bad-bundle"),
        ("an unknown member under a good tag", with("extra", json!(1)), CODE, "bad-bundle"),
        ("the SSH CA is the approvals CA", with("ssh_ca", doc()["approvals_ca"].clone()), CODE, "bad-bundle"),
        ("expired this second", expired, CODE, "expired"),
        ("a VPN that is a string", with("vpn", STANDARD.encode("x").into()), CODE, "bad-bundle"),
        (
            "a VPN without its CA",
            with("vpn", json!({"server": "a.example", "remote_id": "a.example"})),
            CODE,
            "bad-bundle",
        ),
    ] {
        let rig = Rig::new([YES]);
        let before = state(&rig);
        let reply = setup_with(&rig, &file, typed);
        assert_eq!(error(&reply), expected, "{what}");
        assert_eq!(state(&rig), before, "{what}");
        assert_eq!(rig.shown(), Vec::<String>::new(), "{what}");
        assert!(!has_code(&reply.to_string()), "{what}: {reply}");
    }
    let rig = Rig::new([YES]);
    for args in [json!({}), json!({"bundle": "?", "code": CODE}), json!({"bundle": "", "code": CODE, "path": "/x"})] {
        assert_eq!(error(&call(&rig, "setup", &args)), "bad-arguments", "{args}");
    }
}

/// The `config.json` a setup from [`bundle`] leaves.
fn configured() -> Value {
    let doc = doc();
    json!({"person": "kim", "broker": {
        "address": "127.0.0.1:1", "server_name": "page.example", "tls_root": TLS_ROOT,
        "site_ca": doc["approvals_ca"], "ssh_ca": doc["ssh_ca"], "site": "harbor",
    }})
}

/// [`configured`] with one member that is not the bundle's, and what a setup is refused with.
fn other_configurations() -> Vec<(&'static str, Value, &'static str)> {
    let other_root = TLS_ROOT.replacen("MIIB", "MIIC", 1);
    let with = |member: &str, value: Value| {
        let mut config = configured();
        *config.pointer_mut(member).expect("member") = value;
        config
    };
    vec![
        ("person", with("/person", json!("eve")), "other-person"),
        ("site", with("/broker/site", json!("lab")), "other-site"),
        ("address", with("/broker/address", json!("127.0.0.1:2")), "other-broker"),
        ("TLS name", with("/broker/server_name", json!("other.example")), "other-broker"),
        ("TLS root", with("/broker/tls_root", json!(other_root)), "other-anchor"),
        ("approvals CA", with("/broker/site_ca", json!(OTHER_KEY.trim())), "other-anchor"),
        ("SSH CA", with("/broker/ssh_ca", json!(OTHER_KEY.trim())), "other-anchor"),
    ]
}

#[test]
fn another_person_site_broker_or_anchor_makes_nothing_and_changes_no_file() {
    for (what, config, expected) in other_configurations() {
        // As it was read at the start, though it lies there no more, and as it lies there when the setup comes.
        let running = rig_with([YES], &config);
        fs::remove_file(running.dir.path().join("config.json")).expect("removed");
        let on_disk = rig_with([YES], &json!({}));
        write_settings(&on_disk.dir.path().join("config.json"), &config.to_string());
        for (when, rig) in [("running", running), ("on disk", on_disk)] {
            let before = state(&rig);
            assert_eq!(error(&setup(&rig, &bundle())), expected, "{what}, {when}");
            assert_eq!(state(&rig), before, "{what}, {when}");
            assert_eq!(rig.shown(), Vec::<String>::new(), "{what}, {when}");
        }
    }
    // The same person and site, and no key: what a failure in the middle and the retiring of its keys leave.
    let rig = rig_with([YES], &configured());
    assert_eq!(setup(&rig, &bundle())["result"], "ok");
    stop(&rig);
    // A configuration nobody can vouch for is not written over.
    for spoil in ["link", "garbage"] {
        let rig = rig_with([YES], &json!({}));
        let path = rig.dir.path().join("config.json");
        if spoil == "link" {
            fs::rename(&path, rig.dir.path().join("elsewhere.json")).expect("rename");
            std::os::unix::fs::symlink("elsewhere.json", &path).expect("symlink");
        } else {
            write_settings(&path, "garbage");
        }
        let before = state(&rig);
        assert_eq!(error(&setup(&rig, &bundle())), "bad-config", "{spoil}");
        assert_eq!(state(&rig), before, "{spoil}");
    }
}

#[test]
fn setup_again_refuses_another_vpn_client_ca() {
    let (pki, other) = (Pki::new(), Pki::new());
    let rig = Rig::new([YES, YES, YES]);
    assert_eq!(setup(&rig, &vpn_bundle_of(&pki))["result"], "ok");
    stop(&rig);
    // Both questions show the VPN client CA, as the other anchors are shown.
    let shown = rig.shown();
    let line = |pem: &str| format!("VPN client CA: {}", crate::setup::certificate_fingerprint(pem));
    assert!(shown[0].contains(&line(&pki.root)), "{shown:?}");

    let site = rig.dir.path().join("vpn/site.json");
    let kept = fs::read(&site).expect("kept");
    let before = state(&rig);
    // Another CA, before the question: nothing is asked and nothing is written.
    assert_eq!(error(&setup(&rig, &vpn_bundle_of(&other))), "other-anchor");
    assert_eq!((state(&rig), rig.shown()), (before, shown));
    // A bundle without a VPN compares nothing and leaves the file; the same CA is answered and shown.
    for (what, file) in [("no vpn", bundle()), ("the same CA", vpn_bundle_of(&pki))] {
        let reply = setup(&rig, &file);
        assert_eq!(reply["result"], "ok", "{what}: {reply}");
        stop(&rig);
        assert_eq!(fs::read(&site).expect("kept"), kept, "{what}");
    }
    let shown = rig.shown();
    let question = shown.iter().rfind(|shown| shown.starts_with("confirm")).expect("question");
    assert!(question.contains(&line(&pki.root)), "{question}");
}

#[test]
fn a_purpose_that_has_a_key_makes_nothing() {
    for purpose in PURPOSES {
        let rig = Rig::new([YES]);
        rig.key(KeyMeta::of_purpose(purpose));
        let before = state(&rig);
        assert_eq!(error(&setup(&rig, &bundle())), "already-exists", "{purpose}");
        assert_eq!(state(&rig), before, "{purpose}");
        assert_eq!(rig.shown(), Vec::<String>::new(), "{purpose}");
    }
    // A shared key is none of the four.
    let rig = Rig::new([YES]);
    rig.shared_key();
    assert_eq!(setup(&rig, &bundle())["result"], "ok");
    stop(&rig);
}

#[test]
fn without_the_persons_yes_nothing_is_made() {
    for (answer, expected) in
        [(NO, "presence-denied"), (Outcome::Timeout, "presence-denied"), (Outcome::Unavailable, "unavailable")]
    {
        let rig = Rig::new([answer]);
        let before = state(&rig);
        assert_eq!(error(&setup(&rig, &bundle())), expected);
        assert_eq!(state(&rig), before, "{answer:?}");
    }
    // Where the holder asks: no in the question, or no, no finger and a locked screen at the presence check.
    for (answer, step, expected) in [
        (NO, Step::Yes, "presence-denied"),
        (YES, Step::Cancel, "presence-denied"),
        (YES, Step::NotRecognised, "unavailable"),
        (YES, Step::Locked, "unavailable"),
        (YES, Step::Die, "unavailable"),
    ] {
        let (holder, script) = ScriptedHolder::new();
        let rig = Rig::with_holder([answer], Box::new(holder));
        script.push(step);
        let before = state(&rig);
        assert_eq!(error(&setup(&rig, &bundle())), expected, "{step:?}");
        assert_eq!(state(&rig), before, "{step:?}");
        assert_eq!(rig.shared.keys.read().expect("keys").len(), 0);
    }
}

#[test]
fn a_holder_that_asks_is_asked_once_with_words_that_always_fit() {
    let (holder, script) = ScriptedHolder::new();
    let rig = Rig::with_holder([YES], Box::new(holder));
    script.push(Step::Yes);
    let reply = setup(&rig, &bundle());
    assert_eq!(reply["result"], "ok", "{reply}");
    stop(&rig);
    let words =
        "set up pledge for kim at the site harbor: make the keys confirmed, automatic, delegation and connection";
    assert_eq!(script.prompts(), [words], "one presence check for the four keys and the request's signature");
    assert_eq!(rig.shown().iter().filter(|text| text.starts_with("confirm ")).count(), 1);
    let longest = crate::setup::words(&"j".repeat(32), &"s".repeat(32));
    assert!(crate::holder::words_fit(&longest), "{} characters", longest.chars().count());
}

#[test]
fn a_question_whose_asker_has_gone_closes_and_makes_nothing() {
    let rig = Rig::new([Outcome::Answer(Answer::Hold)]);
    let before = state(&rig);
    let done = Arc::new(AtomicBool::new(false));
    let (client, server) = UnixStream::pair().expect("pair");
    let (shared, over) = (Arc::clone(&rig.shared), Arc::clone(&done));
    thread::spawn(move || {
        crate::control::serve(&shared, server);
        over.store(true, Ordering::SeqCst);
    });
    let args = json!({"bundle": STANDARD.encode(bundle()), "code": CODE});
    let line = json!({"schema_version": 1, "type": "command", "ref": "1", "name": "setup", "args": args});
    (&client).write_all(format!("{line}\n").as_bytes()).expect("write");
    eventually("the question is open", || !rig.shown().is_empty());
    assert!(!done.load(Ordering::SeqCst), "it waits while the asker is there");
    drop(client);
    eventually("the question closes", || done.load(Ordering::SeqCst));
    assert_eq!(state(&rig), before);
}

/// Sends one command on `stream` and reads the line that answers it: for a connection no events are read from.
fn say(stream: &mut UnixStream, name: &str, args: &Value) -> Value {
    let line = json!({"schema_version": 1, "type": "command", "ref": "1", "name": name, "args": args});
    stream.write_all(format!("{line}\n").as_bytes()).expect("write");
    stream.set_read_timeout(Some(HANG_GUARD)).expect("timeout");
    let mut reply = String::new();
    BufReader::new(&*stream).read_line(&mut reply).expect("a line");
    serde_json::from_str(&reply).expect("json")
}

/// The lines of a connection that events come on, read as they come.
struct Events(BufReader<UnixStream>);

impl Events {
    fn next(&mut self) -> Value {
        let mut line = String::new();
        self.0.read_line(&mut line).expect("a line");
        serde_json::from_str(&line).expect("json")
    }
}

#[test]
fn a_setup_bound_to_its_connection_has_a_job_that_jobs_list_says_ended() {
    let own = json!({
        "hosts": [{"host": "a.example", "key": OTHER_KEY.trim()}],
        "services": [{"host": "a.example", "name": "probe", "url": "http://127.0.0.1:8443/mcp"}],
        "tls_root": TLS_ROOT, "deadline_seconds": 90, "max_waiting": 3,
    });
    let rig = rig_with([YES], &own);
    let reply = setup(&rig, &bundle());
    assert_eq!(reply["result"], "ok", "{reply}");
    assert_eq!(reply["data"]["job"], "j1", "the identifier comes beside what the reply always held");
    assert!(reply["data"]["enrolment"].is_string());
    let jobs = call(&rig, "jobs.list", &json!({}));
    let list = jobs["data"]["jobs"].as_array().expect("jobs");
    assert_eq!(list.len(), 1, "{jobs}");
    assert_eq!(
        (list[0]["job"].as_str(), list[0]["kind"].as_str(), list[0]["state"].as_str()),
        (Some("j1"), Some("setup"), Some("done"))
    );
    assert_eq!(list[0]["data"]["enrolment"], reply["data"]["enrolment"], "how it ended is not only an event");
    // A job that ended cannot be cancelled, and nothing else can.
    assert_eq!(error(&call(&rig, "jobs.cancel", &json!({"job": "j1"}))), "not-found");
    assert_eq!(error(&call(&rig, "jobs.cancel", &json!({"job": "j99"}))), "not-found");
}

#[test]
fn a_setup_as_a_job_goes_on_without_its_connection_reports_progress_and_is_cancelled_by_its_identifier() {
    let rig = Rig::new([Outcome::Answer(Answer::Hold)]);
    let before = state(&rig);
    // A front end that listens.
    let mut subscriber = connect(&rig);
    assert_eq!(say(&mut subscriber, "events.subscribe", &json!({}))["result"], "ok");
    subscriber.set_read_timeout(Some(HANG_GUARD)).expect("timeout");
    let mut listener = Events(BufReader::new(subscriber));
    // Another that asks for the setup as a job and leaves.
    let (mut asker, server) = UnixStream::pair().expect("pair");
    let (shared, gone) = (Arc::clone(&rig.shared), Arc::new(AtomicBool::new(false)));
    let over = Arc::clone(&gone);
    thread::spawn(move || {
        crate::control::serve(&shared, server);
        over.store(true, Ordering::SeqCst);
    });
    let reply = say(&mut asker, "setup", &json!({"bundle": STANDARD.encode(bundle()), "code": CODE, "job": true}));
    assert_eq!(reply["data"], json!({"job": "j1"}), "{reply}");
    drop(asker);
    // Progress reaches the listener: running, then where it is, until it asks.
    let mut steps = Vec::new();
    while steps.last().map(String::as_str) != Some("asking") {
        let event = listener.next();
        assert_eq!((event["type"].as_str(), event["name"].as_str()), (Some("event"), Some("job")), "{event}");
        assert_eq!((event["data"]["job"].as_str(), event["data"]["state"].as_str()), (Some("j1"), Some("running")));
        steps.push(event["data"]["step"].as_str().expect("step").to_owned());
    }
    assert_eq!(steps, ["starting", "checking", "asking"]);
    eventually("the question is open", || !rig.shown().is_empty());
    // The asker is gone, and pledge has finished with its connection; the job is not gone.
    eventually("pledge ends the asker's connection", || gone.load(Ordering::SeqCst));
    let jobs = say(&mut connect(&rig), "jobs.list", &json!({}));
    assert_eq!(jobs["data"]["jobs"][0]["state"], "running", "{jobs}");
    assert_eq!(jobs["data"]["jobs"][0]["step"], "asking");
    assert_eq!(call(&rig, "jobs.cancel", &json!({"job": "j1"}))["result"], "ok");
    let ended = listener.next();
    assert_eq!(
        (ended["data"]["state"].as_str(), ended["data"]["job"].as_str()),
        (Some("cancelled"), Some("j1")),
        "{ended}"
    );
    assert_eq!(state(&rig), before, "a cancelled setup made nothing");
}

#[test]
fn what_changes_while_the_question_is_open_is_looked_at_again() {
    // A key of one of the purposes.
    let rig = Rig::new([YES]);
    let shared = Arc::clone(&rig.shared);
    rig.dialogs.meanwhile(move || {
        shared.create_key(KeyType::Ed25519, KeyMeta::of_purpose("automatic")).expect("key");
    });
    assert_eq!(error(&setup(&rig, &bundle())), "already-exists");
    assert_eq!(rig.shared.keys.read().expect("keys").len(), 1);
    assert!(!rig.dir.path().join("config.json").exists());
    // The configuration.
    let rig = Rig::new([YES]);
    let path = rig.dir.path().join("config.json");
    rig.dialogs.meanwhile(move || write_settings(&path, r#"{"person":"eve"}"#));
    assert_eq!(error(&setup(&rig, &bundle())), "other-person");
    assert_eq!(rig.shared.keys.read().expect("keys").len(), 0);
    // And `keys create` itself makes no second key of a purpose.
    let rig = Rig::new([YES]);
    let shared = Arc::clone(&rig.shared);
    rig.dialogs.meanwhile(move || {
        shared.create_key(KeyType::Ed25519, KeyMeta::of_purpose("automatic")).expect("key");
    });
    assert_eq!(error(&call(&rig, "keys.create", &json!({"purpose": "automatic"}))), "already-exists");
    assert_eq!(rig.shared.keys.read().expect("keys").len(), 1);
}

#[test]
fn a_failure_after_the_keys_configures_nothing_and_a_second_setup_says_what_there_is() {
    // Nothing can be prepared: not one key.
    let rig = Rig::new([YES]);
    let mode = |m: u32| fs::set_permissions(rig.dir.path(), fs::Permissions::from_mode(m)).expect("chmod");
    mode(0o500);
    let reply = setup(&rig, &bundle());
    mode(0o700);
    assert_eq!(error(&reply), "unavailable");
    assert_eq!(rig.shared.keys.read().expect("keys").len(), 0);
    // The record cannot be written: the keys are there, and nothing names the broker.
    let rig = Rig::new([YES, YES]);
    *rig.shared.record.lock().expect("lock") = Record::failing();
    assert_eq!(error(&setup(&rig, &bundle())), "unfinished");
    assert_eq!(rig.shared.keys.read().expect("keys").len(), 4);
    assert!(!rig.dir.path().join("config.json").exists() && !rig.dir.path().join("config.json.new").exists());
    assert!(rig.shared.link().is_none() && rig.shared.approvals.config().broker.is_none());
    assert_eq!(error(&setup(&rig, &bundle())), "already-exists");
    let status = call(&rig, "status", &json!({}));
    assert!(
        status["data"]["purposes"].as_array().expect("purposes").iter().all(|p| p["fingerprint"].is_string()),
        "{status}"
    );
}

/// Another bundle of the same site, as an administrator makes one after an expiry.
fn new_bundle() -> Vec<u8> {
    let mut doc = doc();
    doc["invite"] = "6f1c2a34-5b6d-4e7f-8a90-b1c2d3e4f506".into();
    doc["expires"] = at(172_800);
    seal(&doc)
}

/// A pledge that is set up as the bundle says, and read its configuration at the start.
fn set_up(answers: impl IntoIterator<Item = Outcome<Answer>>) -> Rig {
    let rig = rig_with(answers, &configured());
    make_keys(&rig);
    rig
}

fn make_keys(rig: &Rig) {
    for purpose in PURPOSES {
        rig.key(KeyMeta::of_purpose(purpose));
    }
}

/// [`set_up`] with a holder that asks: one that was set up by a setup.
fn set_up_asking() -> (Rig, Script) {
    let (holder, script) = ScriptedHolder::new();
    let rig = Rig::with_holder([YES], Box::new(holder));
    script.push(Step::Yes);
    assert_eq!(setup(&rig, &bundle())["result"], "ok");
    stop(&rig);
    (rig, script)
}

fn fingerprint(rig: &Rig, purpose: &str) -> String {
    rig.shared.key_with_purpose(purpose).expect("key").fingerprint
}

fn retire(shared: &crate::shared::Shared, purpose: &str) {
    let fingerprint = shared.key_with_purpose(purpose).expect("key").fingerprint;
    let wait = Wait::up_to(HANG_GUARD);
    shared.retire_key(&fingerprint, &Ask { words: "retire", wait: &wait }).expect("retired");
}

/// How many requests were made, by the record.
fn requests(rig: &Rig) -> usize {
    rig.record().iter().filter(|entry| entry["event"] == "setup-again").count()
}

#[test]
fn a_pledge_that_is_set_up_answers_a_new_bundle_with_the_keys_it_has_and_makes_none() {
    let mut rig = Rig::new([YES, YES, YES]);
    assert_eq!(setup(&rig, &bundle())["data"]["again"], false);
    stop(&rig);
    rig.restart();
    let before = files(&rig.dir.path().join("keys"));
    let config = files(rig.dir.path()).remove(&rig.dir.path().join("config.json")).expect("config.json");
    let (entries, told) = (rig.record().len(), rig.shown().len());

    let new = new_bundle();
    let reply = setup(&rig, &new);
    assert_eq!((&reply["result"], &reply["data"]["again"]), (&json!("ok"), &json!(true)), "{reply}");
    assert_eq!(files(&rig.dir.path().join("keys")), before);
    let after = files(rig.dir.path());
    assert_eq!(after[&rig.dir.path().join("config.json")], config);
    assert!(!rig.dir.path().join("config.json.new").exists() && rig.shared.link().is_none());

    // The request answers the new bundle, and names the keys there are.
    let file = STANDARD.decode(reply["data"]["enrolment"].as_str().expect("enrolment")).expect("base64");
    let request = Enrolment::open(&file, &code()).expect("opens under the code");
    let opened = SiteBundle::open(&new, &code()).expect("bundle");
    assert!(request.answers(&opened));
    let named = [&request.keys.confirmed, &request.keys.automatic, &request.keys.delegation, &request.keys.connection];
    let lines = PURPOSES.map(|purpose| rig.shared.key_with_purpose(purpose).expect("key").public_line());
    assert_eq!(named.map(ToString::to_string), lines.map(|l| l.rsplit_once(" pledge ").expect("comment").0.to_owned()));

    // One question, which cannot be taken for a first setup's; what is told after it.
    let shown = rig.shown().split_off(told);
    let [question, said] = shown.as_slice() else { panic!("{shown:?}") };
    let fingerprints = PURPOSES.map(|purpose| format!("{purpose} key: {}", fingerprint(&rig, purpose)));
    for words in ["confirm name the four existing keys of kim to the site harbor again", "site: harbor", "person: kim"]
        .into_iter()
        .chain(["broker: 127.0.0.1:1 (TLS name page.example)", "none is made"])
        .chain(FINGERPRINTS)
        .chain(fingerprints.iter().map(String::as_str))
    {
        assert!(question.contains(words), "{words} is not in {question}");
    }
    assert!(!question.contains("set up pledge"), "{question}");
    assert!(said.starts_with("tell ") && said.contains("Nothing was made; the administrator enrols"), "{said}");

    // One entry, of its own event, without the code and without a tag.
    let record = rig.record().split_off(entries);
    let [entry] = record.as_slice() else { panic!("{record:?}") };
    assert_eq!((&entry["event"], &entry["person"]), (&json!("setup-again"), &json!("kim")));
    assert_eq!(entry["bundle"], opened.hash().to_string());
    assert_eq!(entry["keys"]["delegation"], fingerprint(&rig, "delegation"));
    let envelope: Value = serde_json::from_slice(&file).expect("json");
    let kept = format!("{record:?}{shown:?}");
    assert!(!has_code(&format!("{kept}{reply}")) && !kept.contains(envelope["mac"].as_str().expect("mac")), "{kept}");

    // The bundle that was answered before is answered again too: a lost file costs no key.
    assert_eq!(setup(&rig, &new)["data"]["again"], true);
    assert_eq!(files(&rig.dir.path().join("keys")), before);
}

#[test]
fn a_set_up_pledge_names_its_keys_only_where_everything_is_the_bundles() {
    let without = |member: &str| {
        let mut config = configured();
        let (of, name) = member.rsplit_once('/').expect("pointer");
        config.pointer_mut(of).and_then(Value::as_object_mut).expect("object").remove(name).expect("member");
        config
    };
    let mut cases = other_configurations();
    cases.extend([
        ("no person", without("/person"), "already-exists"),
        ("no broker", without("/broker"), "already-exists"),
        ("no site", without("/broker/site"), "incomplete-config"),
        ("no SSH CA", without("/broker/ssh_ca"), "incomplete-config"),
    ]);
    for (what, config, expected) in cases {
        let file = |rig: &Rig| rig.dir.path().join("config.json");
        let running = rig_with([YES], &config);
        write_settings(&file(&running), &configured().to_string());
        let on_disk = rig_with([YES], &configured());
        write_settings(&file(&on_disk), &config.to_string());
        for (when, rig) in [("running", running), ("on disk", on_disk)] {
            make_keys(&rig);
            let before = state(&rig);
            assert_eq!(error(&setup(&rig, &new_bundle())), expected, "{what}, {when}");
            assert_eq!(state(&rig), before, "{what}, {when}");
            assert_eq!(rig.shown(), Vec::<String>::new(), "{what}, {when}");
        }
    }
    let rig = set_up([YES]);
    fs::remove_file(rig.dir.path().join("config.json")).expect("removed");
    assert_eq!(error(&setup(&rig, &new_bundle())), "already-exists");
    // A bundle that is not good, as in a first setup.
    let with = |member: &str, value: Value| {
        let mut doc = doc();
        doc[member] = value;
        seal(&doc)
    };
    let rig = set_up([YES]);
    let before = state(&rig);
    assert_eq!(error(&setup(&rig, &with("expires", at(0)))), "expired");
    assert_eq!(error(&setup_with(&rig, &new_bundle(), "TEST-CODE-ONLY-2346")), "tag-mismatch");
    assert_eq!(state(&rig), before);
    assert_eq!(rig.shown(), Vec::<String>::new());
}

#[test]
fn a_purpose_without_a_key_or_with_two_or_with_one_that_is_over_names_none() {
    for purpose in PURPOSES {
        let three = set_up([YES]);
        retire(&three.shared, purpose);
        let five = set_up([YES]);
        five.key(KeyMeta::of_purpose(purpose));
        let blocked = set_up([YES]);
        let applied = Applied {
            blocked: false,
            blocked_keys: &[fingerprint(&blocked, purpose)],
            withdrawn: &[],
            certificates: &[],
            groups: &[],
            now: 1,
            at: None,
        };
        blocked.shared.broker_state.apply(&applied, &|_| None).expect("applied");
        for (rig, expected) in [(three, "already-exists"), (five, "already-exists"), (blocked, "key-ended")] {
            let before = state(&rig);
            assert_eq!(error(&setup(&rig, &new_bundle())), expected, "{purpose}");
            assert_eq!(state(&rig), before, "{purpose}");
            assert_eq!(rig.shown(), Vec::<String>::new(), "{purpose}");
        }
    }
    // A key the hardware no longer signs with, known only to the holder when the question is asked.
    let (rig, script) = set_up_asking();
    let key = rig.shared.key_with_purpose("confirmed").expect("key");
    for step in [Step::KeyGone, Step::Yes] {
        script.push(step);
    }
    rig.dialogs.push(YES);
    let wait = Wait::up_to(HANG_GUARD);
    let holder = rig.shared.holders.of(key.protection);
    holder.lock().expect("holder").sign(&key.blob, b"x", &Ask { words: "sign", wait: &wait });
    assert_eq!(error(&setup(&rig, &new_bundle())), "key-ended");
    assert_eq!(requests(&rig), 0);
}

#[test]
fn without_the_persons_yes_the_keys_are_not_named() {
    for (answer, expected) in
        [(NO, "presence-denied"), (Outcome::Timeout, "presence-denied"), (Outcome::Unavailable, "unavailable")]
    {
        let rig = set_up([answer]);
        let before = state(&rig);
        let reply = setup(&rig, &new_bundle());
        assert_eq!((error(&reply), &reply["data"]), (expected, &Value::Null));
        assert_eq!(state(&rig), before, "{answer:?}");
    }
    for (answer, step, expected) in [
        (NO, Step::Yes, "presence-denied"),
        (YES, Step::Cancel, "presence-denied"),
        (YES, Step::NotRecognised, "unavailable"),
        (YES, Step::Locked, "unavailable"),
    ] {
        let (rig, script) = set_up_asking();
        rig.dialogs.push(answer);
        script.push(step);
        let reply = setup(&rig, &new_bundle());
        assert_eq!((error(&reply), &reply["data"]), (expected, &Value::Null), "{step:?}");
        assert_eq!(requests(&rig), 0, "{step:?}");
    }
}

#[test]
fn a_holder_that_asks_is_asked_once_with_the_words_for_the_keys_there_are() {
    let (rig, script) = set_up_asking();
    rig.dialogs.push(YES);
    script.push(Step::Yes);
    let reply = setup(&rig, &new_bundle());
    assert_eq!(reply["data"]["again"], true, "{reply}");
    let words = "name the four existing keys of kim to the site harbor again: confirmed, automatic, delegation and connection; none is made";
    assert_eq!(script.prompts()[1..], [words]);
    let (j, s) = ("j".repeat(32), "s".repeat(32));
    let (first, again) = (crate::setup::words(&j, &s), crate::setup::words_again(&j, &s));
    assert!(crate::holder::words_fit(&again), "{} characters", again.chars().count());
    assert_ne!(first.split_once(' ').expect("words").0, again.split_once(' ').expect("words").0);
}

#[test]
fn what_changes_while_a_set_up_pledge_asks_is_looked_at_again() {
    type Change = fn(&crate::shared::Shared);
    let changes: [(&str, Change, &str, usize); 5] = [
        ("one is retired", |s| retire(s, "automatic"), "already-exists", 3),
        (
            "one is replaced",
            |s| {
                retire(s, "automatic");
                s.create_key(KeyType::Ed25519, KeyMeta::of_purpose("automatic")).expect("key");
            },
            "changed",
            4,
        ),
        ("all are retired", |s| PURPOSES.into_iter().for_each(|purpose| retire(s, purpose)), "changed", 0),
        (
            "the holder has one no more",
            |s| {
                let key = s.key_with_purpose("automatic").expect("key");
                let wait = Wait::up_to(HANG_GUARD);
                let holder = s.holders.of(key.protection);
                holder.lock().expect("holder").retire(&key.blob, &Ask { words: "retire", wait: &wait });
            },
            "already-exists",
            3,
        ),
        (
            "the configuration is another person's",
            |s| write_settings(&s.config_file(), r#"{"person":"eve"}"#),
            "other-person",
            4,
        ),
    ];
    for (what, change, expected, left) in changes {
        let rig = set_up([YES]);
        let shared = Arc::clone(&rig.shared);
        rig.dialogs.meanwhile(move || change(&shared));
        assert_eq!(error(&setup(&rig, &new_bundle())), expected, "{what}");
        assert_eq!((rig.shared.keys.read().expect("keys").len(), requests(&rig)), (left, 0), "{what}");
    }
    // Asked whether to make keys, and set up meanwhile: none is named unasked.
    let rig = Rig::new([YES]);
    let shared = Arc::clone(&rig.shared);
    rig.dialogs.meanwhile(move || {
        for purpose in PURPOSES {
            shared.create_key(KeyType::Ed25519, KeyMeta::of_purpose(purpose)).expect("key");
        }
        write_settings(&shared.config_file(), &configured().to_string());
        let bundle = SiteBundle::open(&bundle(), &code()).expect("bundle");
        shared.approvals.adopt("kim", &bundle.content().broker);
    });
    assert_eq!(error(&setup(&rig, &new_bundle())), "changed");
    assert_eq!(requests(&rig), 0);
}

#[test]
fn a_key_is_retired_and_named_under_the_lock_keys_are_made_under() {
    // A retiring waits for it.
    let rig = set_up([YES]);
    let key = fingerprint(&rig, "automatic");
    let held = rig.shared.making.lock().expect("making");
    thread::scope(|scope| {
        let retired = scope.spawn(|| call(&rig, "keys.retire", &json!({"fingerprint": key})));
        let waited = &rig.shared.making_waited;
        eventually("it waits for the lock", || waited.load(Ordering::SeqCst) == 1 || retired.is_finished());
        assert!(rig.shared.key_by_fingerprint(&key).is_some(), "retired while the lock was held");
        drop(held);
        assert_eq!(retired.join().expect("thread")["result"], "ok");
    });
    assert!(rig.shared.key_by_fingerprint(&key).is_none());
    // So does a setup, and looks only then.
    let rig = set_up([YES]);
    let held = rig.shared.making.lock().expect("making");
    thread::scope(|scope| {
        let named = scope.spawn(|| setup(&rig, &new_bundle()));
        let waited = &rig.shared.making_waited;
        eventually("it waits for the lock", || waited.load(Ordering::SeqCst) == 1 || named.is_finished());
        retire(&rig.shared, "automatic");
        drop(held);
        assert_eq!(error(&named.join().expect("thread")), "already-exists");
    });
    assert_eq!(requests(&rig), 0);
}

#[test]
fn without_the_entry_no_request_goes_out() {
    let rig = set_up([YES]);
    *rig.shared.record.lock().expect("lock") = Record::failing();
    let before = files(rig.dir.path());
    let reply = setup(&rig, &new_bundle());
    assert_eq!((error(&reply), &reply["data"]), ("unavailable", &Value::Null));
    assert_eq!(files(rig.dir.path()), before);
    assert_eq!(rig.shown().len(), 1, "nothing is told of a request there is not: {:?}", rig.shown());
}

#[test]
fn whoever_goes_with_the_answer_on_its_way_gets_nothing_made_and_nothing_named() {
    for rig in [Rig::new([YES]), set_up([YES])] {
        let before = state(&rig);
        let (mut client, server) = UnixStream::pair().expect("pair");
        let args = json!({"bundle": STANDARD.encode(new_bundle()), "code": CODE});
        let line = json!({"schema_version": 1, "type": "command", "ref": "1", "name": "setup", "args": args});
        client.write_all(format!("{line}\n").as_bytes()).expect("write");
        // A shutdown, not only a drop: a child another test forked holds a copy of the descriptor until its exec.
        rig.dialogs.meanwhile(move || {
            client.shutdown(Shutdown::Write).expect("shutdown");
            drop(client);
        });
        crate::control::serve(&rig.shared, server);
        assert_eq!(rig.shown().len(), 1, "it was asked and told nothing");
        assert_eq!(state(&rig), before);
    }
}

/// The command line against `rig`, with `CODE` typed, the bundle in a directory of its own and a `PATH` of stand-ins.
struct Desk {
    rig: Rig,
    dir: TestDir,
}

impl Desk {
    fn new(answers: impl IntoIterator<Item = Outcome<Answer>>) -> Self {
        let dir = TestDir::new("setup-desk");
        fs::create_dir(dir.path().join("bin")).expect("bin");
        fs::create_dir(dir.path().join("home")).expect("home");
        Self { rig: Rig::new(answers), dir }
    }

    /// A stand-in for `claude` that writes its arguments, one a line, and ends with `exit`.
    fn claude(&self, exit: u8) {
        let path = self.dir.path().join("bin/claude");
        let args = self.dir.path().join("args");
        let text = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nexit {exit}\n", args.display());
        p_ermit::spawn::stand_in::write(&path, &text, 0o700);
    }

    fn claude_args(&self) -> Option<Vec<String>> {
        let text = fs::read_to_string(self.dir.path().join("args")).ok()?;
        Some(text.lines().map(str::to_owned).collect())
    }

    fn run_on(&self, path: OsString, bundle: &[u8], typed: &str) -> (Result<u8, Failure>, String) {
        let file = self.dir.path().join("a bundle.pledge");
        fs::write(&file, bundle).expect("bundle");
        let around = Surroundings { home: Some(self.dir.path().join("home").into()), path: Some(path) };
        let mut client = Client::from_stream(connect(&self.rig));
        let mut out = Vec::new();
        let done = with_code(&mut client, &file, bundle, Typed::of(typed), &around, &mut out);
        stop(&self.rig);
        (done, String::from_utf8(out).expect("UTF-8"))
    }

    fn run(&self, bundle: &[u8], typed: &str) -> (Result<u8, Failure>, String) {
        self.run_on(self.dir.path().join("bin").into(), bundle, typed)
    }

    fn enrolment(&self) -> PathBuf {
        self.dir.path().join("kim-harbor.enrolment")
    }

    /// The line about SSH, for the socket of this pledge: its path has a space.
    fn ssh_line(&self) -> String {
        format!(
            "To have SSH ask pledge for its keys, put this line into ~/.ssh/config, under the hosts pledge is for (pledge writes nothing there): IdentityAgent \"{}/a run/agent.sock\"",
            self.rig.dir.path().display()
        )
    }
}

fn message(done: &Result<u8, Failure>) -> (&'static str, &str) {
    match done {
        Ok(0) => ("done", ""),
        Ok(_) => ("ended with another code", ""),
        Err(Failure::Usage(m)) => ("usage", m),
        Err(Failure::Refused(m)) => ("refused", m),
        Err(Failure::Failed(m)) => ("failed", m),
    }
}

#[test]
fn the_command_writes_the_request_beside_the_bundle_and_says_what_it_runs() {
    let desk = Desk::new([YES]);
    desk.claude(0);
    let (done, out) = desk.run(&bundle(), "test code only 2345");
    assert_eq!(message(&done), ("done", ""), "{out}");
    let path = desk.enrolment();
    assert_eq!(fs::metadata(&path).expect("written").permissions().mode() & 0o7777, 0o600);
    Enrolment::open(&fs::read(&path).expect("read"), &code()).expect("opens under the same code");
    let socket = desk.dir.path().join("home/.pact/work.sock").display().to_string();
    let expected = ["mcp", "add", "--scope", "user", "approvals", "--", "pact", "stdio", "--socket", &socket];
    assert_eq!(desk.claude_args().expect("claude ran"), expected);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "pledge is set up for kim at the site harbor.");
    assert_eq!(lines[1], format!("Send this file to the administrator: {}", path.display()));
    assert!(lines[2].contains("pinned the release release-2026-12-01") && lines[2].contains("no release"), "{out}");
    let program = desk.dir.path().join("bin/claude");
    assert_eq!(lines[3], desk.ssh_line());
    assert_eq!(
        lines[4],
        format!("Registering pact with Claude Code, running: {} {}", program.display(), expected.join(" "))
    );
    assert!(!has_code(&out), "{out}");
    assert_eq!(files(&desk.dir.path().join("home")), Files::new(), "nothing is written into a file of the person's");
}

#[test]
fn the_line_about_ssh_holds_the_path_as_ssh_config_reads_it() {
    let shown = |path: &str| {
        let line = crate::setup_client::identity_agent(path);
        line.split_once("IdentityAgent ").expect("the line").1.to_owned()
    };
    assert_eq!(shown("/a run/it's/agent.sock"), r#""/a run/it's/agent.sock""#);
    // `ssh -G` gives these back as they were.
    assert_eq!(shown(r#"/a "b"/c\d/100%/agent.sock"#), r#""/a \"b\"/c\\d/100%%/agent.sock""#);
    for probe in crate::outside::PROBES {
        crate::outside::assert_clean(&crate::setup_client::identity_agent(probe), "the line about SSH");
    }
}

#[test]
fn a_pledge_serve_that_does_not_name_its_socket_fails_no_setup() {
    let dir = TestDir::new("setup-no-socket");
    let (client, server) = UnixStream::pair().expect("pair");
    // Answers `setup`, and whatever comes next with the end of the connection.
    let serve = thread::spawn(move || {
        let mut lines = BufReader::new(&server).lines();
        let asked = lines.next().expect("a command").expect("read");
        let data = json!({"enrolment": STANDARD.encode("a request\n"), "again": true});
        let reply = json!({"schema_version": 1, "type": "reply", "ref": "1", "result": "ok", "data": data});
        (&server).write_all(format!("{reply}\n").as_bytes()).expect("write");
        (asked, lines.next().expect("another command").expect("read"))
    });
    let around = Surroundings { home: None, path: None };
    let mut out = Vec::new();
    let path = dir.path().join("b.pledge");
    let done = with_code(&mut Client::from_stream(client), &path, &bundle(), Typed::of(CODE), &around, &mut out);
    let (first, second) = serve.join().expect("the other end");
    assert!(first.contains(r#""name":"setup""#) && second.contains(r#""name":"status""#), "{second}");
    let out = String::from_utf8(out).expect("UTF-8");
    assert_eq!(message(&done), ("done", ""), "{out}");
    assert!(
        out.contains("Send this file") && !out.contains("IdentityAgent") && out.contains("claude mcp add"),
        "{out}"
    );
}

#[test]
fn without_claude_or_with_one_that_fails_the_setup_is_done_and_the_line_is_printed() {
    let line = "claude mcp add --scope user approvals -- pact stdio --socket ~/.pact/work.sock";
    let failing = Desk::new([YES]);
    failing.claude(1);
    let absent = Desk::new([YES]);
    // Not looked at: an entry that is relative to the directory pledge runs in, though a `claude` is there.
    let relative = Desk::new([YES]);
    relative.claude(0);
    let up = format!("{}{}", "../".repeat(40), relative.dir.path().join("bin").display());
    assert!(Path::new(&up).join("claude").exists());
    for (desk, path) in [
        (&failing, failing.dir.path().join("bin").into_os_string()),
        (&absent, absent.dir.path().join("bin").into_os_string()),
        (&relative, OsString::from(format!(":.:{up}"))),
    ] {
        let (done, out) = desk.run_on(path, &bundle(), CODE);
        assert_eq!(message(&done), ("done", ""), "{out}");
        assert!(desk.enrolment().exists());
        assert!(out.lines().last().is_some_and(|last| last.ends_with(line)), "{out}");
    }
    assert!(failing.claude_args().is_some() && absent.claude_args().is_none() && relative.claude_args().is_none());
}

#[test]
fn the_command_says_that_nothing_was_made_and_registers_nothing_again() {
    let desk = Desk::new([YES, YES]);
    desk.claude(0);
    assert_eq!(message(&desk.run(&bundle(), CODE).0), ("done", ""));
    fs::remove_file(desk.dir.path().join("args")).expect("claude ran once");
    // The first request's file is there: not replaced, and nobody is asked.
    let first = fs::read(desk.enrolment()).expect("written");
    let (before, shown) = (state(&desk.rig), desk.rig.shown().len());
    let (done, _) = desk.run(&new_bundle(), CODE);
    let (kind, text) = message(&done);
    assert!(kind == "failed" && text.contains("is not replaced"), "{kind} {text}");
    assert_eq!((fs::read(desk.enrolment()).expect("read"), desk.rig.shown().len()), (first.clone(), shown));
    assert_eq!(state(&desk.rig), before);

    fs::rename(desk.enrolment(), desk.dir.path().join("moved")).expect("moved");
    let (done, out) = desk.run(&new_bundle(), CODE);
    assert_eq!(message(&done), ("done", ""), "{out}");
    let path = desk.enrolment();
    assert_eq!(fs::metadata(&path).expect("written").permissions().mode() & 0o7777, 0o600);
    let request = Enrolment::open(&fs::read(&path).expect("read"), &code()).expect("opens under the code");
    assert_eq!(request.keys, Enrolment::open(&first, &code()).expect("opens").keys);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0],
        "Nothing was made: pledge is set up for kim at the site harbor already, and the request names the four keys there are."
    );
    assert_eq!(lines[1], format!("Send this file to the administrator, who enrols you again: {}", path.display()));
    assert!(lines[2].contains("pinned the release"), "{out}");
    assert_eq!(lines[3], desk.ssh_line());
    assert_eq!(files(&desk.dir.path().join("home")), Files::new());
    assert_eq!(
        lines[4],
        "pact was not registered with Claude Code again. If it has to be, run: claude mcp add --scope user approvals -- pact stdio --socket ~/.pact/work.sock"
    );
    assert!(desk.claude_args().is_none() && !has_code(&out), "{out}");
}

#[test]
fn a_request_file_that_is_there_is_never_replaced_and_then_nothing_is_made() {
    let desk = Desk::new([YES]);
    desk.claude(0);
    fs::write(desk.enrolment(), "somebody's").expect("write");
    let before = state(&desk.rig);
    let (done, out) = desk.run(&bundle(), CODE);
    let (kind, text) = message(&done);
    assert!(kind == "failed" && text.contains("is not replaced"), "{kind} {text}");
    assert_eq!(fs::read_to_string(desk.enrolment()).expect("read"), "somebody's");
    assert_eq!(state(&desk.rig), before);
    assert!(desk.rig.shown().is_empty() && desk.claude_args().is_none() && out.is_empty(), "{out}");
}

#[test]
fn a_refusal_leaves_no_file_runs_nothing_and_says_what_to_do_without_the_code() {
    let mut expired = doc();
    expired["expires"] = at(-1);
    for (what, file, typed, answers, told) in [
        ("a wrong code", bundle(), "TEST-CODE-ONLY-2346", vec![YES], "do not belong together"),
        ("no code", bundle(), "TEST-CODE-0NLY-2345", vec![YES], "not a one-time code"),
        ("expired", seal(&expired), CODE, vec![YES], "has expired"),
        ("declined", bundle(), CODE, vec![NO], "did not say yes"),
    ] {
        let desk = Desk::new(answers);
        desk.claude(0);
        let before = state(&desk.rig);
        let (done, out) = desk.run(&file, typed);
        let (kind, text) = message(&done);
        assert!(kind == "refused" && text.contains(told), "{what}: {kind} {text}");
        assert!(text.contains("Nothing was made"), "{what}: {text}");
        assert!(!has_code(text) && out.is_empty(), "{what}: {text}{out}");
        assert!(!desk.enrolment().exists() && desk.claude_args().is_none(), "{what}");
        assert_eq!(state(&desk.rig), before, "{what}");
    }
    let desk = Desk::new([YES]);
    desk.rig.key(KeyMeta::of_purpose("confirmed"));
    let (done, _) = desk.run(&bundle(), CODE);
    let (kind, text) = message(&done);
    assert!(kind == "refused" && text.contains("retire each of these keys"), "{kind} {text}");
    assert!(!desk.enrolment().exists());
}

#[test]
fn what_cannot_be_set_up_is_not_sent_to_pledge_serve() {
    // Blank lines a PEM may end with: a good bundle, and longer than a line of control.sock.
    let mut long = doc();
    long["tls_root"] = format!("{TLS_ROOT}{}", "\n".repeat(80_000)).into();
    let dir = TestDir::new("setup-unsent");
    // Nobody is at the other end: a command that was sent would end otherwise.
    let mut nobody = Client::from_stream(UnixStream::pair().expect("pair").0);
    let around = Surroundings { home: None, path: None };
    let path = dir.path().join("b.pledge");
    let done = with_code(&mut nobody, &path, &seal(&long), Typed::of(CODE), &around, &mut Vec::new());
    let (found, text) = message(&done);
    assert!(found == "failed" && text.contains("too large to be sent"), "{found} {text}");
    assert_eq!(files(dir.path()), Files::new());
}

#[test]
fn every_code_a_setup_is_refused_with_has_words_that_are_shown_whole() {
    for code in [
        Code::BadCode,
        Code::TagMismatch,
        Code::BadBundle,
        Code::Expired,
        Code::OtherPerson,
        Code::OtherSite,
        Code::OtherBroker,
        Code::OtherAnchor,
        Code::BadVpnKey,
        Code::BadConfig,
        Code::PresenceDenied,
        Code::Unavailable,
        Code::Unfinished,
        Code::IncompleteConfig,
        Code::KeyEnded,
        Code::Changed,
    ] {
        let words = crate::setup_client::words(code.as_str()).unwrap_or_else(|| panic!("{code:?} has no words"));
        assert_eq!(crate::outside::bounded(words, 300), words, "{code:?}");
    }
}

/// [`bundle`] with a VPN.
fn vpn_bundle() -> Vec<u8> {
    let mut doc = doc();
    doc["vpn"] = vpn();
    seal(&doc)
}

/// The VPN key's point in the request `file`, as the enrolment reader and the request's reader take it.
fn requested(file: &[u8]) -> Vec<u8> {
    let request = Enrolment::open(file, &code()).expect("the enrolment reader");
    assert!(request.answers(&SiteBundle::open(&vpn_bundle(), &code()).expect("bundle")), "{request:?}");
    let vpn = request.vpn_request.expect("a signing request");
    VpnRequest::read(vpn.der().to_vec(), "kim").expect("the request's reader").point().to_vec()
}

/// The point of the key in `file`, which is a P-256 key in PKCS#8.
fn point_of(file: &Path) -> Vec<u8> {
    let bytes = fs::read(file).expect("the key's file");
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &bytes, &SystemRandom::new());
    pair.expect("P-256 in PKCS#8").public_key().as_ref().to_vec()
}

#[test]
fn a_vpn_request_is_over_the_one_vpn_key_pledge_keeps_and_a_setup_again_makes_one_only_where_it_holds_none() {
    let mut desk = Desk::new([YES, YES, YES]);
    let (done, out) = desk.run(&vpn_bundle(), CODE);
    assert_eq!(message(&done), ("done", ""), "{out}");
    let first = requested(&fs::read(desk.enrolment()).expect("written"));
    let (dir, file) = (desk.rig.dir.path().join("vpn"), desk.rig.dir.path().join("vpn/key.pk8"));
    let mode = |path: &Path| fs::metadata(path).expect("meta").permissions().mode() & 0o7777;
    assert_eq!((mode(&dir), mode(&file)), (0o700, 0o600));
    assert_eq!(point_of(&file), first);
    // None of pledge's keys: not listed, not offered, not among those pledge wrote down.
    assert_eq!(desk.rig.shared.keys.read().expect("keys").len(), 4);
    let own: Value =
        serde_json::from_slice(&fs::read(desk.rig.dir.path().join("own-keys.json")).expect("read")).expect("json");
    assert_eq!(own["keys"].as_array().expect("keys").len(), 4);
    assert!(desk.rig.shown()[0].contains("connection, and the VPN key"), "{:?}", desk.rig.shown());

    desk.rig.restart();
    let kept = fs::read(&file).expect("read");
    let again = |rig: &Rig, made: bool| {
        let reply = setup(rig, &vpn_bundle());
        assert_eq!((&reply["result"], &reply["data"]["vpn_key_made"]), (&json!("ok"), &json!(made)), "{reply}");
        requested(&STANDARD.decode(reply["data"]["enrolment"].as_str().expect("enrolment")).expect("base64"))
    };
    assert_eq!(again(&desk.rig, false), first);
    assert_eq!(fs::read(&file).expect("read"), kept);
    // Where it holds none, as where the site added its VPN later, a setup again makes it, and no other key.
    fs::remove_file(&file).expect("removed");
    let keys = files(&desk.rig.dir.path().join("keys"));
    let made = again(&desk.rig, true);
    assert!(made != first && made == point_of(&file));
    assert_eq!(files(&desk.rig.dir.path().join("keys")), keys);
}

#[test]
fn a_vpn_key_file_that_is_not_what_pledge_wrote_refuses_the_setup_and_stays() {
    fn key(alg: &'static EcdsaSigningAlgorithm) -> Vec<u8> {
        EcdsaKeyPair::generate_pkcs8(alg, &SystemRandom::new()).expect("a key").as_ref().to_vec()
    }
    fn put(path: &Path, bytes: &[u8], mode: u32) {
        fs::write(path, bytes).expect("write");
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
    }
    let good = || key(&ECDSA_P256_SHA256_ASN1_SIGNING);
    type Damage<'a> = &'a dyn Fn(&Path);
    let cases: [(&str, Damage<'_>); 5] = [
        ("no key", &|file| put(file, b"not a key", 0o600)),
        ("a key on P-384", &|file| put(file, &key(&ECDSA_P384_SHA384_ASN1_SIGNING), 0o600)),
        ("a symlink to a good key", &|file| {
            let elsewhere = file.with_extension("elsewhere");
            put(&elsewhere, &good(), 0o600);
            symlink(&elsewhere, file).expect("symlink");
        }),
        ("a mode the group reads", &|file| put(file, &good(), 0o640)),
        ("a mode that is not 0600", &|file| put(file, &good(), 0o400)),
    ];
    for (what, damage) in cases {
        // A first setup is refused for a file there before it asks whether it can be used.
        for (rig, refused) in [(Rig::new([YES]), "already-exists"), (set_up([YES]), "bad-vpn-key")] {
            let dir = rig.dir.path().join("vpn");
            fs::create_dir(&dir).expect("dir");
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("chmod");
            damage(&dir.join("key.pk8"));
            let before = state(&rig);
            assert_eq!(error(&setup(&rig, &vpn_bundle())), refused, "{what}");
            assert_eq!(state(&rig), before, "{what}");
            assert_eq!(rig.shown(), Vec::<String>::new(), "{what}");
        }
    }
}

#[test]
fn with_a_key_holder_the_vpn_key_lies_in_its_file_and_the_holder_is_asked_about_the_four_keys_only() {
    let (holder, script) = ScriptedHolder::new();
    let asking = Rig::with_holder([YES], Box::new(holder));
    script.push(Step::Yes);
    // Keys in files at the start, and since then a holder named in the file: pledge serve runs as it started.
    let named = Rig::new([YES]);
    write_settings(&named.dir.path().join("config.json"), r#"{"key_holder":"/opt/p/holder"}"#);
    for rig in [&asking, &named] {
        let reply = setup(rig, &vpn_bundle());
        assert_eq!(reply["result"], "ok", "{reply}");
        stop(rig);
        let file = rig.dir.path().join("vpn/key.pk8");
        let meta = fs::metadata(&file).expect("the VPN key lies in its file");
        assert_eq!(meta.permissions().mode() & 0o7777, 0o600);
        let request = STANDARD.decode(reply["data"]["enrolment"].as_str().expect("enrolment")).expect("base64");
        assert_eq!(requested(&request), point_of(&file), "the request is over the key in the file");
        assert!(rig.shown().iter().any(|text| text.contains("and the VPN key")), "{:?}", rig.shown());
        assert!(rig.record().iter().any(|entry| entry["event"] == "vpn-key-created"));
    }
    // The holder made the four keys and none other, and its own check names the four keys.
    assert_eq!(asking.shared.keys.read().expect("keys").len(), 4);
    let words =
        "set up pledge for kim at the site harbor: make the keys confirmed, automatic, delegation and connection";
    assert_eq!(script.prompts(), [words]);
}

#[test]
fn status_shows_what_there_is_and_asks_nobody() {
    let rig = Rig::new([]);
    let status = call(&rig, "status", &json!({}))["data"].clone();
    for member in ["person", "site", "broker", "release"] {
        assert!(status[member].is_null(), "{member}: {status}");
    }
    assert_eq!(
        status["purposes"],
        json!([
            {"purpose": "confirmed", "fingerprint": null, "certificate": false, "ended": false, "blocked": false},
            {"purpose": "automatic", "fingerprint": null, "certificate": false, "ended": false, "blocked": false},
            {"purpose": "delegation", "fingerprint": null, "certificate": null, "ended": false, "blocked": false},
            {"purpose": "connection", "fingerprint": null, "certificate": null, "ended": false, "blocked": false},
        ])
    );
    assert_eq!(status["delegations"], json!({"active": 0, "all": 0}));
    assert_eq!(status["commit"], env!("BUILT_FROM"));
    assert!(rig.shown().is_empty());

    let rig = Rig::new([YES]);
    assert_eq!(setup(&rig, &bundle())["result"], "ok");
    stop(&rig);
    let asked = rig.shown().len();
    let status = call(&rig, "status", &json!({}))["data"].clone();
    assert_eq!((&status["person"], &status["site"]), (&json!("kim"), &json!("harbor")));
    let broker = &status["broker"];
    assert_eq!(
        (&broker["address"], &broker["server_name"], &broker["connected"]),
        (&json!("127.0.0.1:1"), &json!("page.example"), &json!(false))
    );
    assert_eq!(broker["since"], at(0));
    let text = crate::status::text(&status);
    let fingerprint = rig.shared.key_with_purpose("confirmed").expect("key").fingerprint;
    for line in [
        "person: kim",
        "site: harbor",
        "broker: 127.0.0.1:1 (page.example), not connected since ",
        &format!("SSH agent socket: {}/a run/agent.sock", rig.dir.path().display()),
        &format!("  confirmed  {fingerprint}  no certificate from the broker"),
        "delegations: 0 active of 0",
    ] {
        assert!(text.lines().any(|l| l.starts_with(line)), "{line:?} is not in\n{text}");
    }
    assert!(!has_code(&status.to_string()));
    assert_eq!(rig.shown().len(), asked, "nobody is asked");
}

/// The four keys an enrolment request names, as public key lines, in the order of [`PURPOSES`].
fn named(reply: &Value) -> [String; 4] {
    let file = STANDARD.decode(reply["data"]["enrolment"].as_str().expect("enrolment")).expect("base64");
    let keys = Enrolment::open(&file, &code()).expect("the request reads and its signature verifies").keys;
    [keys.confirmed, keys.automatic, keys.delegation, keys.connection].map(|key| key.to_string())
}

#[test]
fn a_key_the_holder_lists_that_pledge_did_not_make_is_never_named_to_a_site_and_never_used() {
    use crate::holder::{Ending, KeyHolder as _, KeyPurpose};
    // Before pledge's first start another program put four keys where the holder keeps its own: they read as its own.
    let (mut holder, script) = ScriptedHolder::new();
    let mut planted = Vec::new();
    for purpose in PURPOSES {
        let kept = KeyPurpose::from_name(purpose).expect("purpose");
        let meta = serde_json::to_vec(&KeyMeta::of_purpose(purpose)).expect("meta");
        planted.push(holder.create(KeyType::EcdsaP256, &meta, kept.fitting(), kept).expect("planted"));
    }
    let rig = Rig::with_holder([YES], Box::new(holder));
    let listed = rig.shared.keys.read().expect("keys").clone();
    assert_eq!(listed.len(), 4, "shown");
    assert!(listed.iter().all(|key| !key.own && !key.usable()), "and not pledge's");
    assert!(PURPOSES.iter().all(|purpose| rig.shared.key_with_purpose(purpose).is_none()));
    // Never used: the holder does not hear of the signature.
    script.push(Step::Yes);
    let wait = Wait::up_to(HANG_GUARD);
    let ending = rig.shared.sign(&planted[0], b"data", &Ask { words: "sign", wait: &wait });
    assert!(matches!(ending, Ending::Failed(_)), "{ending:?}");
    assert_eq!(script.take_unasked(), 1, "the holder was asked to sign with a key pledge did not make");
    // A setup makes its own four and names exactly the ones `create` returned.
    script.push(Step::Yes);
    let reply = setup(&rig, &bundle());
    assert_eq!(reply["result"], "ok", "{reply}");
    stop(&rig);
    let first = named(&reply);
    for blob in &planted {
        let half = STANDARD.encode(blob);
        assert!(first.iter().all(|line| !line.contains(&half)), "a planted key was named to the site");
    }
    for (purpose, line) in PURPOSES.iter().zip(&first) {
        let made = rig.shared.key_with_purpose(purpose).expect("made");
        assert!(made.own && made.public_line().starts_with(line.as_str()), "{purpose}: {line}");
    }
    // Named again, they are the same four: from what pledge wrote down, with the planted ones still listed.
    assert_eq!(rig.shared.keys.read().expect("keys").len(), 8);
    rig.dialogs.push(YES);
    script.push(Step::Yes);
    let again = setup(&rig, &new_bundle());
    assert_eq!(again["data"]["again"], true, "{again}");
    assert_eq!(named(&again), first);
}

#[test]
fn a_missing_own_keys_json_is_not_made_from_a_record_that_shows_keys() {
    let mut rig = Rig::new([YES]);
    // Made on the person's word, with its event in the record.
    assert_eq!(call(&rig, "keys.create", &json!({"purpose": "confirmed"}))["result"], "ok");
    let written = rig.dir.path().join(crate::own_keys::FILE_NAME);
    fs::remove_file(&written).expect("the file");
    let told = rig.shown().len();
    rig.restart();
    assert!(rig.shared.keys.read().expect("keys").iter().all(|key| !key.own), "a key counts without the file");
    assert!(!written.exists(), "the start made the file");
    let said = rig.shown().split_off(told);
    assert!(matches!(said.as_slice(), [text] if text.contains("pledge keys retire")), "{said:?}");
}

/// The key holder for a Mac, built with its fake, as the two processes `pledge serve` starts.
#[cfg(target_os = "macos")]
#[test]
fn a_setup_through_the_swift_holders_makes_four_p256_keys_and_names_exactly_those() {
    use crate::holder::{ChildHolder, KeyHolder, Protection};
    let Some(program) = crate::holder::mac_tests::program() else { return };
    let sockets = crate::testing::TestDir::new("swift-setup");
    let start =
        || -> Box<dyn KeyHolder> { Box::new(ChildHolder::start(&program, sockets.path()).expect("the holder starts")) };
    let holders = crate::holders::Holders::two(start(), start());
    let rig = Rig::with_holders(holders, |scripted| scripted, false, |_| {});
    // The question on the terminal, then the holder's check, which the fake answers with yes.
    rig.dialogs.push(YES);
    let reply = setup(&rig, &bundle());
    assert_eq!(reply["result"], "ok", "{reply}");
    stop(&rig);
    let asks = [Protection::Presence, Protection::None, Protection::Presence, Protection::None];
    for ((purpose, line), protection) in PURPOSES.iter().zip(named(&reply)).zip(asks) {
        let made = rig.shared.key_with_purpose(purpose).expect("made");
        assert!(line.starts_with("ecdsa-sha2-nistp256 "), "{purpose}: {line}");
        assert!(made.public_line().starts_with(&line), "{purpose}: the request names another key");
        assert_eq!((made.protection, made.own), (protection, true), "{purpose}");
    }
}

#[test]
fn the_version_names_the_release_only_if_it_is_one() {
    use crate::version::words;
    assert_eq!(words("0.0.0", Some("release-1"), "0123456789ab"), "0.0.0 (release release-1, built from 0123456789ab)");
    assert_eq!(words("0.0.0", None, "0123456789ab"), "0.0.0 (no release, built from 0123456789ab)");
}

/// The VPN's PKI for a test: a root that is the bundle's `client_ca`, and an intermediate under it, which issues
/// certificates over the VPN key pledge made.
struct Pki {
    root: String,
    intermediate: rcgen::Issuer<'static, rcgen::KeyPair>,
    intermediate_pem: String,
}

impl Pki {
    fn new() -> Self {
        use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
        let ca = |depth: BasicConstraints| {
            let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
            params.is_ca = IsCa::Ca(depth);
            params.not_before = rcgen::date_time_ymd(2026, 1, 1);
            params.not_after = rcgen::date_time_ymd(2030, 1, 1);
            params
        };
        let (root_key, root_params) = (KeyPair::generate().expect("key"), ca(BasicConstraints::Constrained(1)));
        let root = root_params.self_signed(&root_key).expect("root");
        let (key, params) = (KeyPair::generate().expect("key"), ca(BasicConstraints::Constrained(0)));
        let certificate = params.clone().signed_by(&key, &Issuer::new(root_params, &root_key)).expect("intermediate");
        Self { root: root.pem(), intermediate: Issuer::new(params, key), intermediate_pem: certificate.pem() }
    }

    /// The certificate document `file` for `person` at `site`: over the VPN key in `key_file`, starting at `from` (a
    /// day of January 2027, the rig's clock being the 15th), with the e-mail names `names`.
    fn file(&self, key_file: &Path, site: &str, from: u8, names: &[&str]) -> Vec<u8> {
        use rcgen::{CertificateParams, KeyPair, SanType};
        let der = fs::read(key_file).expect("the VPN key");
        let key = KeyPair::try_from(der.as_slice()).expect("a P-256 key in PKCS#8");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        params.not_before = rcgen::date_time_ymd(2027, 1, from);
        params.not_after = rcgen::date_time_ymd(2027, 3, 1);
        for name in names {
            params.subject_alt_names.push(SanType::Rfc822Name((*name).try_into().expect("a name")));
        }
        let certificate = params.signed_by(&key, &self.intermediate).expect("certificate");
        json!({"v": 1, "type": "vpn-certificate", "site": site, "person": "kim",
               "chain": [certificate.pem(), self.intermediate_pem]})
        .to_string()
        .into_bytes()
    }
}

/// A bundle of harbor with a VPN whose CA is `pki`'s root.
fn vpn_bundle_of(pki: &Pki) -> Vec<u8> {
    let mut doc = doc();
    doc["vpn"] = vpn();
    doc["vpn"]["client_ca"] = pki.root.clone().into();
    doc["vpn"]["domain"] = "vpn.harbor.example".into();
    seal(&doc)
}

fn take(rig: &Rig, file: &[u8]) -> Value {
    call(rig, "vpn.certificate", &json!({"file": STANDARD.encode(file)}))
}

/// The machine of a test, which logs what pledge asks of it.
#[derive(Clone, Default)]
struct FakeMac {
    mac: bool,
    refuse_trust: bool,
    fail_open: bool,
    log: Arc<Mutex<Vec<String>>>,
    trusted: Arc<AtomicBool>,
}

impl FakeMac {
    fn a_mac() -> Self {
        Self { mac: true, ..Self::default() }
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().expect("log").clone()
    }
}

impl Host for FakeMac {
    fn writes_profiles(&self) -> bool {
        self.mac
    }

    fn ipsec_trusts(&self, _root: &Path) -> Result<bool, String> {
        self.log.lock().expect("log").push("verify".into());
        Ok(self.trusted.load(Ordering::SeqCst))
    }

    fn trust_for_ipsec(&self, root: &Path) -> Result<(), String> {
        let file = fs::read_to_string(root).expect("the root's file");
        self.log.lock().expect("log").push(format!("trust {file}"));
        if self.refuse_trust {
            return Err("authorization was denied".into());
        }
        self.trusted.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn open(&self, profile: &Path) -> Result<(), String> {
        self.log.lock().expect("log").push(format!("open {}", profile.display()));
        if self.fail_open { Err("no such application".into()) } else { Ok(()) }
    }

    fn macos_major(&self) -> Option<u32> {
        self.mac.then_some(26)
    }
}

/// A pledge set up from a bundle with a VPN, on a machine that is no Mac: its key made, its bundle kept.
fn with_vpn() -> (Rig, Pki, PathBuf) {
    with_vpn_on(FakeMac::default())
}

/// [`with_vpn`] on `host`.
fn with_vpn_on(host: FakeMac) -> (Rig, Pki, PathBuf) {
    let pki = Pki::new();
    let mut rig = Rig::new([YES]);
    Arc::get_mut(&mut rig.shared).expect("not shared yet").host = Box::new(host);
    assert_eq!(setup(&rig, &vpn_bundle_of(&pki))["result"], "ok");
    stop(&rig);
    let key = rig.dir.path().join("vpn/key.pk8");
    (rig, pki, key)
}

mod backup_tests;
mod vpn_renew_tests;
mod vpn_retire_tests;
mod vpn_take_tests;

const ADMINS: &str = "kim@admins.vpn.harbor.example";
const USERS: &str = "kim@users.vpn.harbor.example";

#[test]
fn a_bundle_without_vpn_key_exchange_reads_classical_and_an_unknown_value_refuses_the_bundle() {
    use crate::vpn::KeyExchange;
    let pki = Pki::new();
    let read = |member: Option<Value>| {
        let mut doc = doc();
        doc["vpn"] = vpn();
        doc["vpn"]["client_ca"] = pki.root.clone().into();
        match member {
            Some(value) => doc["vpn"]["key_exchange"] = value,
            None => assert!(doc["vpn"].get("key_exchange").is_none(), "the example has no key_exchange"),
        }
        SiteBundle::open(&seal(&doc), &code()).map(|bundle| bundle.content().vpn.as_ref().map(|vpn| vpn.key_exchange))
    };
    assert_eq!(read(None).expect("a bundle of today"), Some(KeyExchange::Classical));
    assert_eq!(read(Some("classical".into())).expect("classical"), Some(KeyExchange::Classical));
    assert_eq!(read(Some("hybrid".into())).expect("hybrid"), Some(KeyExchange::Hybrid));
    for unknown in [json!("Hybrid"), json!("hybrid-required"), json!(""), json!(1), json!(null), json!(true)] {
        assert!(read(Some(unknown.clone())).is_err(), "{unknown} is read");
    }
}

#[test]
fn a_vpn_certificate_that_passes_the_checks_is_kept_recorded_and_answered_without_profiles() {
    let (rig, pki, key) = with_vpn();
    let dir = rig.dir.path().join("vpn");
    let mode = |name: &str| fs::metadata(dir.join(name)).expect("meta").permissions().mode() & 0o7777;
    // What the setup kept of the bundle: the anchor and the domain the checks need.
    assert_eq!(mode("site.json"), 0o600);
    let site: Value = serde_json::from_slice(&fs::read(dir.join("site.json")).expect("read")).expect("json");
    assert_eq!(
        (&site["site"], &site["vpn"]["domain"], &site["vpn"]["client_ca"]),
        (&json!("harbor"), &json!("vpn.harbor.example"), &json!(pki.root))
    );
    let records = rig.record().len();

    // A name that is not under the VPN's domain is read for nothing.
    let file = pki.file(&key, "harbor", 10, &[ADMINS, USERS, "kim@mail.example"]);
    let reply = take(&rig, &file);
    assert_eq!(reply["result"], "ok", "{reply}");
    let data = &reply["data"];
    assert_eq!(data["identities"], json!([ADMINS, USERS]));
    assert_eq!(
        (&data["profiles"], &data["not_before"], &data["not_after"]),
        (&json!("not-built"), &json!("2027-01-10T00:00:00Z"), &json!("2027-03-01T00:00:00Z"))
    );
    assert_eq!((mode("certificate.json"), mode("key.pk8")), (0o600, 0o600));
    let record = rig.record();
    assert_eq!(record.len(), records + 1);
    let entry = &record[records];
    assert_eq!(
        (&entry["event"], &entry["site"], &entry["person"]),
        (&json!("vpn-certificate-taken"), &json!("harbor"), &json!("kim"))
    );
    assert_eq!(entry["identities"], json!([ADMINS, USERS]));
    assert_eq!(
        (&entry["not_before"], &entry["not_after"]),
        (&json!("2027-01-10T00:00:00Z"), &json!("2027-03-01T00:00:00Z"))
    );
    assert!(entry["fingerprint"].as_str().is_some_and(|f| f.len() == 95 && f.matches(':').count() == 31), "{entry}");
    // No certificate and no key in the record.
    assert!(!entry.to_string().contains("MII") && !entry.to_string().contains("BEGIN"), "{entry}");
}

#[test]
fn an_older_certificate_is_not_taken_back_also_after_a_restart_and_a_failure_changes_nothing() {
    let (mut rig, pki, key) = with_vpn();
    assert_eq!(take(&rig, &pki.file(&key, "harbor", 10, &[ADMINS]))["result"], "ok");
    let before = state(&rig);
    let records = rig.record().len();

    rig.restart();
    let refused: Vec<(&str, Vec<u8>, &str)> = vec![
        ("older", pki.file(&key, "harbor", 5, &[ADMINS]), "not-newer"),
        ("as old", pki.file(&key, "harbor", 10, &[USERS]), "not-newer"),
        ("another site", pki.file(&key, "lab", 12, &[ADMINS]), "other-site"),
        ("no identity", pki.file(&key, "harbor", 12, &["kim@mail.example"]), "bad-vpn-certificate"),
        ("another login", pki.file(&key, "harbor", 12, &["eva@admins.vpn.harbor.example"]), "bad-vpn-certificate"),
        ("not a certificate", b"{\"v\":1}".to_vec(), "bad-vpn-certificate"),
        ("a certificate of another CA", Pki::new().file(&key, "harbor", 12, &[ADMINS]), "bad-vpn-certificate"),
    ];
    for (what, file, code) in refused {
        let reply = take(&rig, &file);
        assert_eq!((&reply["result"], error(&reply)), (&json!("error"), code), "{what}");
        assert_eq!(files(rig.dir.path()), before.0, "{what}");
    }
    assert_eq!(rig.record().len(), records);

    // A certificate over another key is no certificate for the key pledge holds.
    let other = rig.dir.path().join("other.pk8");
    fs::write(
        &other,
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &SystemRandom::new()).expect("key").as_ref(),
    )
    .expect("write");
    assert_eq!(error(&take(&rig, &pki.file(&other, "harbor", 12, &[ADMINS]))), "bad-vpn-certificate");
    fs::remove_file(&other).expect("removed");

    // A later one replaces it.
    assert_eq!(take(&rig, &pki.file(&key, "harbor", 12, &[ADMINS]))["result"], "ok");
    assert_ne!(files(rig.dir.path()), before.0);
    assert_eq!(error(&take(&rig, &pki.file(&key, "harbor", 11, &[ADMINS]))), "not-newer");
}

#[test]
fn without_a_vpn_of_a_bundle_the_command_takes_nothing() {
    let file = br#"{"v":1,"type":"vpn-certificate","site":"harbor","person":"kim","chain":[]}"#.to_vec();
    let rig = Rig::new([YES]);
    assert_eq!(setup(&rig, &bundle())["result"], "ok");
    stop(&rig);
    let before = state(&rig);
    assert_eq!(error(&take(&rig, &file)), "no-vpn");
    assert_eq!(state(&rig), before);
}

#[test]
fn with_a_key_holder_the_command_takes_the_certificate_for_the_key_in_the_file_and_writes_the_profile() {
    let (holder, script) = ScriptedHolder::new();
    let pki = Pki::new();
    let host = FakeMac::a_mac();
    let mut rig = Rig::with_holder([YES], Box::new(holder));
    Arc::get_mut(&mut rig.shared).expect("not shared yet").host = Box::new(host.clone());
    script.push(Step::Yes);
    assert_eq!(setup(&rig, &vpn_bundle_of(&pki))["result"], "ok");
    stop(&rig);
    let key = rig.dir.path().join("vpn/key.pk8");
    let reply = take(&rig, &pki.file(&key, "harbor", 10, &[ADMINS, USERS]));
    assert_eq!(reply["result"], "ok", "{reply}");
    assert_eq!(
        (&reply["data"]["profiles"], &reply["data"]["identities"]),
        (&json!("written"), &json!([ADMINS, USERS]))
    );
    let profile = rig.dir.path().join("vpn/harbor.mobileconfig");
    assert_eq!(fs::metadata(&profile).expect("the profile").permissions().mode() & 0o7777, 0o600);
    assert!(rig.dir.path().join("vpn/certificate.json").exists());
    assert!(host.log().iter().any(|line| line.starts_with("open ")), "{:?}", host.log());
}

/// A property list as pledge writes it, read back.
#[derive(Debug, Clone, PartialEq)]
enum Plist {
    Text(String),
    Integer(i64),
    Flag(bool),
    Data(String),
    Dict(Vec<(String, Plist)>),
    Array(Vec<Plist>),
}

impl Plist {
    fn get(&self, key: &str) -> &Plist {
        let Self::Dict(members) = self else { panic!("not a dict: {self:?}") };
        let found: Vec<&Plist> = members.iter().filter(|(name, _)| name == key).map(|(_, value)| value).collect();
        assert_eq!(found.len(), 1, "{key} is there {} times in {self:?}", found.len());
        found[0]
    }

    fn has(&self, key: &str) -> bool {
        matches!(self, Self::Dict(members) if members.iter().any(|(name, _)| name == key))
    }

    fn text(&self) -> &str {
        let Self::Text(text) = self else { panic!("not a string: {self:?}") };
        text
    }

    fn items(&self) -> &[Plist] {
        let Self::Array(items) = self else { panic!("not an array: {self:?}") };
        items
    }
}

/// Reads the property list in `text`: an error of its XML is a failure of the test.
fn parse_plist(text: &str) -> Plist {
    use quick_xml::events::Event;
    enum Frame {
        Dict(Vec<(String, Plist)>, Option<String>),
        Array(Vec<Plist>),
    }
    let (mut reader, mut stack, mut root) = (quick_xml::Reader::from_str(text), Vec::<Frame>::new(), None);
    let mut buffer = String::new();
    let mut add = |stack: &mut Vec<Frame>, value: Plist| match stack.last_mut() {
        Some(Frame::Dict(members, key)) => members.push((key.take().expect("a key before its value"), value)),
        Some(Frame::Array(items)) => items.push(value),
        None => root = Some(value),
    };
    loop {
        match reader.read_event().expect("well-formed XML") {
            Event::Eof => break,
            Event::Start(e) => {
                buffer.clear();
                match e.name().into_inner() {
                    "dict" => stack.push(Frame::Dict(Vec::new(), None)),
                    "array" => stack.push(Frame::Array(Vec::new())),
                    _ => {}
                }
            }
            Event::Empty(e) => {
                let flag = match e.name().into_inner() {
                    "true" => true,
                    "false" => false,
                    other => panic!("an empty element {other:?}"),
                };
                add(&mut stack, Plist::Flag(flag));
            }
            Event::Text(t) => buffer.push_str(&t.into_inner()),
            Event::End(e) => {
                let name = e.name().into_inner().to_owned();
                match name.as_str() {
                    "key" => match stack.last_mut() {
                        Some(Frame::Dict(_, key)) => *key = Some(buffer.clone()),
                        _ => panic!("a key outside a dict"),
                    },
                    "string" => add(&mut stack, Plist::Text(buffer.clone())),
                    "integer" => add(&mut stack, Plist::Integer(buffer.trim().parse().expect("an integer"))),
                    "data" => add(&mut stack, Plist::Data(buffer.split_whitespace().collect())),
                    "dict" => match stack.pop() {
                        Some(Frame::Dict(members, None)) => add(&mut stack, Plist::Dict(members)),
                        _ => panic!("a dict that does not end"),
                    },
                    "array" => match stack.pop() {
                        Some(Frame::Array(items)) => add(&mut stack, Plist::Array(items)),
                        _ => panic!("an array that does not end"),
                    },
                    _ => {}
                }
                buffer.clear();
            }
            _ => {}
        }
    }
    assert!(stack.is_empty());
    root.expect("a property list")
}

fn profile_of(rig: &Rig) -> (Plist, String) {
    let text = fs::read_to_string(rig.dir.path().join("vpn/harbor.mobileconfig")).expect("the profile");
    (parse_plist(&text), text)
}

#[test]
fn on_a_mac_the_certificate_gets_one_profile_with_a_payload_per_identity_and_is_handed_over() {
    let host = FakeMac::a_mac();
    let (rig, pki, key) = with_vpn_on(host.clone());
    let records = rig.record().len();
    let reply = take(&rig, &pki.file(&key, "harbor", 10, &[ADMINS, USERS]));
    assert_eq!(reply["result"], "ok", "{reply}");
    let data = &reply["data"];
    let profile_file = rig.dir.path().join("vpn/harbor.mobileconfig");
    assert_eq!(
        (&data["profiles"], &data["profile_file"], &data["opened"], &data["trusted"]),
        (&json!("written"), &json!(profile_file.to_str()), &json!(true), &json!(true))
    );
    let told = data["told"].as_array().expect("told").iter().map(|l| l.as_str().expect("line")).collect::<Vec<_>>();
    assert!(told.iter().any(|line| line.contains("not verified")), "{told:?}");
    assert!(told.iter().all(|line| !line.contains('\u{2014}')), "{told:?}");

    // The server's root is trusted for the IPsec policy, once, before the person is shown the profile.
    assert_eq!(
        host.log(),
        ["verify".to_owned(), format!("trust {TLS_ROOT}"), format!("open {}", profile_file.display())]
    );

    // What the profile says: the profile of the site, its identity, then a service per identity in the certificate's
    // order, each of which names the identity and sends its own local identifier.
    let (profile, text) = profile_of(&rig);
    assert_eq!(fs::metadata(&profile_file).expect("meta").permissions().mode() & 0o7777, 0o600);
    assert_eq!(
        [
            profile.get("PayloadType").text(),
            profile.get("PayloadIdentifier").text(),
            profile.get("PayloadScope").text(),
            profile.get("PayloadDisplayName").text(),
            profile.get("PayloadDescription").text()
        ],
        ["Configuration", "pledge.vpn.harbor", "User", "harbor VPN", "Written by pledge for kim at harbor."]
    );
    assert_eq!(profile.get("PayloadRemovalDisallowed"), &Plist::Flag(false));
    let payloads = profile.get("PayloadContent").items();
    assert_eq!(payloads.len(), 3);
    let identity = &payloads[0];
    assert_eq!(identity.get("PayloadType").text(), "com.apple.security.pkcs12");
    assert_eq!(identity.get("PayloadIdentifier").text(), "pledge.vpn.harbor.identity");
    assert_eq!(identity.get("PayloadCertificateFileName").text(), "kim-harbor.p12");
    let password = identity.get("Password").text().to_owned();
    assert!(password.len() == 32 && password.bytes().all(|b| b.is_ascii_alphanumeric()), "{password}");
    let mut uuids = vec![profile.get("PayloadUUID").text().to_owned(), identity.get("PayloadUUID").text().to_owned()];
    for (service, (name, segment)) in payloads[1..].iter().zip([(ADMINS, "admins"), (USERS, "users")]) {
        let ike = service.get("IKEv2");
        assert_eq!(
            [
                service.get("PayloadType").text(),
                service.get("PayloadIdentifier").text(),
                service.get("UserDefinedName").text(),
                service.get("VPNType").text(),
                ike.get("LocalIdentifier").text(),
                ike.get("RemoteAddress").text(),
                ike.get("RemoteIdentifier").text(),
                ike.get("AuthenticationMethod").text(),
                ike.get("CertificateType").text(),
                ike.get("PayloadCertificateUUID").text(),
            ],
            [
                "com.apple.vpn.managed",
                &format!("pledge.vpn.harbor.segment.{segment}"),
                &format!("harbor {segment}"),
                "IKEv2",
                name,
                vpn()["server"].as_str().expect("server"),
                vpn()["remote_id"].as_str().expect("remote_id"),
                "Certificate",
                "ECDSA256",
                identity.get("PayloadUUID").text(),
            ]
        );
        assert_eq!(ike.get("ExtendedAuthEnabled"), &Plist::Integer(0));
        // A bundle that says nothing of the key exchange is classical: X25519 and AES-256-GCM, no post-quantum key.
        for name in ["IKESecurityAssociationParameters", "ChildSecurityAssociationParameters"] {
            let parameters = ike.get(name);
            assert_eq!(parameters.get("DiffieHellmanGroup"), &Plist::Integer(31));
            assert_eq!(parameters.get("EncryptionAlgorithm").text(), "AES-256-GCM");
            assert!(!parameters.has("PostQuantumKeyExchangeMethods"));
        }
        assert!(!ike.has("AllowPostQuantumKeyExchangeFallback"));
        // No root is made trusted for everything.
        assert!(!ike.has("ServerCertificateCommonName"));
        uuids.push(service.get("PayloadUUID").text().to_owned());
    }
    assert!(!text.contains("com.apple.security.root") && !text.contains("BEGIN CERTIFICATE"), "{text}");
    let distinct: std::collections::BTreeSet<_> = uuids.iter().collect();
    assert_eq!(distinct.len(), 4, "{uuids:?}");

    // The password is in the profile and nowhere else: not in the record, not in what status reads, not in the answer.
    let record = rig.record();
    assert_eq!(record.len(), records + 2);
    assert_eq!(
        (&record[records]["event"], &record[records + 1]["event"], &record[records + 1]["identities"]),
        (&json!("vpn-certificate-taken"), &json!("vpn-profile-written"), &json!([ADMINS, USERS]))
    );
    let dir = rig.dir.path().join("vpn");
    for name in ["profile.json", "certificate.json", "site.json", "tls-root.pem"] {
        let kept = fs::read_to_string(dir.join(name)).expect("file");
        assert!(!kept.contains(&password), "{name}");
        assert_eq!(fs::metadata(dir.join(name)).expect("meta").permissions().mode() & 0o7777, 0o600, "{name}");
    }
    assert!(!record.iter().any(|entry| entry.to_string().contains(&password)));
    assert!(!reply.to_string().contains(&password));
    let mut names: Vec<String> = fs::read_dir(&dir)
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["certificate.json", "harbor.mobileconfig", "key.pk8", "profile.json", "site.json", "tls-root.pem"]
    );

    // A later certificate replaces the profile whole, with new UUIDs and a new password; the root is trusted already.
    let again = take(&rig, &pki.file(&key, "harbor", 12, &[USERS]));
    assert_eq!(again["result"], "ok", "{again}");
    let (second, _) = profile_of(&rig);
    let services = second.get("PayloadContent").items();
    assert_eq!(services.len(), 2, "the segment the certificate no longer names has no payload");
    assert_eq!(services[1].get("PayloadIdentifier").text(), "pledge.vpn.harbor.segment.users");
    assert_ne!(services[0].get("Password").text(), password);
    assert_ne!(second.get("PayloadUUID").text(), uuids[0]);
    assert_eq!(second.get("PayloadIdentifier").text(), "pledge.vpn.harbor");
    assert_eq!(host.log().iter().filter(|call| call.starts_with("trust")).count(), 1);
    assert_eq!(host.log().iter().filter(|call| call.starts_with("open")).count(), 2);

    // What `pledge status` says: when it was written and for which certificate.
    let status = call(&rig, "status", &json!({}))["data"].clone();
    assert_eq!(status["vpn"]["profile"]["certificate_from"], json!("2027-01-12T00:00:00Z"), "{}", status["vpn"]);
    assert_eq!(status["vpn"]["profile"]["identities"], json!([USERS]));
    assert_eq!(status["vpn"]["certificate_from"], status["vpn"]["profile"]["certificate_from"]);
    let line = crate::status::text(&status);
    assert!(
        line.lines().any(|l| l.starts_with("vpn: harbor: profile written ")
            && l.ends_with("for the certificate from 2027-01-12T00:00:00Z: kim@users.vpn.harbor.example")),
        "{line}"
    );
}

/// The PKCS#12 in the profile opens with the password written beside it, and holds the key that the certificate is over.
/// `PLEDGE_REQUIRE_OPENSSL=1` makes a missing `openssl` a failure.
#[test]
fn the_pkcs12_of_the_profile_opens_with_its_password_and_its_key_is_the_certificates() {
    use std::process::{Command, Stdio};
    let (rig, pki, key) = with_vpn_on(FakeMac::a_mac());
    assert_eq!(take(&rig, &pki.file(&key, "harbor", 10, &[ADMINS]))["result"], "ok");
    let (profile, _) = profile_of(&rig);
    let identity = &profile.get("PayloadContent").items()[0];
    let (Plist::Data(encoded), password) = (identity.get("PayloadContent"), identity.get("Password").text()) else {
        panic!("no data")
    };
    let work = rig.dir.path().join("p12");
    fs::create_dir(&work).expect("dir");
    fs::write(work.join("identity.p12"), STANDARD.decode(encoded).expect("base64")).expect("write");
    let openssl = |args: &[&str]| {
        Command::new("openssl")
            .args(args)
            .current_dir(&work)
            .stdin(Stdio::null())
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| out.stdout)
    };
    let pass = format!("pass:{password}");
    let Some(keys) = openssl(&["pkcs12", "-in", "identity.p12", "-passin", &pass, "-nodes", "-nocerts"]) else {
        assert!(std::env::var_os("PLEDGE_REQUIRE_OPENSSL").is_none(), "openssl is required and does not work");
        eprintln!("SKIPPED: openssl is not there");
        return;
    };
    fs::write(work.join("key.pem"), keys).expect("write");
    let leaf = openssl(&["pkcs12", "-in", "identity.p12", "-passin", &pass, "-clcerts", "-nokeys"]).expect("the leaf");
    fs::write(work.join("leaf.pem"), leaf).expect("write");
    let all = openssl(&["pkcs12", "-in", "identity.p12", "-passin", &pass, "-nokeys"]).expect("the certificates");
    assert_eq!(String::from_utf8_lossy(&all).matches("BEGIN CERTIFICATE").count(), 2, "the leaf and the intermediate");
    let from_key = openssl(&["pkey", "-in", "key.pem", "-pubout"]).expect("the key's public half");
    let from_certificate = openssl(&["x509", "-in", "leaf.pem", "-pubkey", "-noout"]).expect("the certificate's key");
    assert_eq!(String::from_utf8_lossy(&from_key), String::from_utf8_lossy(&from_certificate));
    // And that is the VPN key pledge holds.
    let held = openssl(&["pkey", "-inform", "DER", "-in", key.to_str().expect("path"), "-pubout"]).expect("held");
    assert_eq!(String::from_utf8_lossy(&held), String::from_utf8_lossy(&from_key));
    // Another password opens nothing.
    assert!(openssl(&["pkcs12", "-in", "identity.p12", "-passin", "pass:wrong", "-nodes"]).is_none());
}

#[test]
fn a_profile_that_cannot_be_opened_or_trusted_is_told_to_the_person_and_the_certificate_stays_taken() {
    let host = FakeMac { refuse_trust: true, fail_open: true, ..FakeMac::a_mac() };
    let (rig, pki, key) = with_vpn_on(host.clone());
    let reply = take(&rig, &pki.file(&key, "harbor", 10, &[ADMINS]));
    assert_eq!(reply["result"], "ok", "{reply}");
    let data = &reply["data"];
    assert_eq!(
        (&data["profiles"], &data["opened"], &data["trusted"]),
        (&json!("written"), &json!(false), &json!(false))
    );
    let told = data["told"].as_array().expect("told").iter().map(|l| l.as_str().expect("line")).collect::<Vec<_>>();
    let path = rig.dir.path().join("vpn/harbor.mobileconfig");
    assert!(told.iter().any(|l| l.contains("no such application") && l.contains("could not open")), "{told:?}");
    assert!(told.iter().any(|l| l.contains(path.to_str().expect("path"))), "{told:?}");
    assert!(told.iter().any(|l| l.contains("not trusted yet") && l.contains("authorization was denied")), "{told:?}");
    // The profile and the certificate are there all the same.
    assert!(path.exists());
    assert_eq!(error(&take(&rig, &pki.file(&key, "harbor", 10, &[ADMINS]))), "not-newer");
}

#[test]
fn a_profile_that_cannot_be_written_leaves_the_certificate_untaken_so_that_the_same_file_can_be_taken_again() {
    let (rig, pki, key) = with_vpn_on(FakeMac::a_mac());
    let file = pki.file(&key, "harbor", 10, &[ADMINS]);
    // A directory where the profile goes: the file cannot replace it.
    let blocker = rig.dir.path().join("vpn/harbor.mobileconfig");
    fs::create_dir(&blocker).expect("dir");
    let before = files(&rig.dir.path().join("vpn"));
    assert_eq!(error(&take(&rig, &file)), "unavailable");
    assert_eq!(files(&rig.dir.path().join("vpn")), before);
    assert!(!rig.dir.path().join("vpn/certificate.json").exists());
    fs::remove_dir(&blocker).expect("removed");
    assert_eq!(take(&rig, &file)["result"], "ok");
    assert!(rig.dir.path().join("vpn/certificate.json").exists());
}

#[test]
fn where_no_profile_is_written_the_certificate_is_kept_and_status_says_so() {
    let host = FakeMac::default();
    let (rig, pki, key) = with_vpn_on(host.clone());
    let reply = take(&rig, &pki.file(&key, "harbor", 10, &[ADMINS]));
    assert_eq!((&reply["result"], &reply["data"]["profiles"]), (&json!("ok"), &json!("not-built")));
    assert!(host.log().is_empty(), "nothing was asked of the machine: {:?}", host.log());
    let names: Vec<String> = fs::read_dir(rig.dir.path().join("vpn"))
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().all(|name| !name.ends_with(".mobileconfig") && name != "profile.json"), "{names:?}");
    let line = crate::status::text(&call(&rig, "status", &json!({}))["data"]);
    assert!(line.contains("vpn: harbor: profiles are written on a Mac only\n"), "{line}");
}

#[test]
fn status_has_no_vpn_line_for_a_pledge_set_up_without_one_and_says_none_written_on_a_mac() {
    let rig = Rig::new([YES]);
    assert_eq!(setup(&rig, &bundle())["result"], "ok");
    stop(&rig);
    let data = call(&rig, "status", &json!({}))["data"].clone();
    assert!(data["vpn"].is_null());
    assert!(!crate::status::text(&data).contains("vpn:"));
    let (rig, ..) = with_vpn_on(FakeMac::a_mac());
    let line = crate::status::text(&call(&rig, "status", &json!({}))["data"]);
    assert!(line.contains("vpn: harbor: no certificate taken yet\n"), "{line}");
}
