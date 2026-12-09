//! The services' entries from the connection to their use, with the broker's side played by the tests: real signatures
//! and certificates by `ssh-keygen`, under a throwaway SSH CA of the site.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::broker::{Secret32, Signed, ToPledge};
use p_act::exchange::{Answer, Cancel, ClearancePolicy, Message, PledgeReason, Submit};
use p_act::pact::bundle::Bundle;
use p_act::rating::Rating;
use p_act::sign::{ApprovalKind, PublicKey, Signer, sign_call, sign_request};
use p_act::{Call, CallContent, CallId, Document, Request, ServiceEntry, ServiceId, Timestamp};
use serde_json::{Value, json};

use crate::agents::StartArgs;
use crate::approvals_tests::{Agent, INTERNAL, Lab, approval, keygen, now, refusal, settle, words, yes};
use crate::broker_link::{Session, SessionConfig, Transport};
use crate::broker_tests::{BINDING, NONCE, W, wait_for_line};
use crate::cli::known_services;
use crate::control::{Client, Code};
use crate::error::Error;
use crate::holder::KeyType;
use crate::known_services::{FILE_NAME, HostKey, KnownServices, MAX_OFFERED, MAX_PER_HOST, MAX_SERVICES, NotOffered};
use crate::testing::{Gate, TestDir, write_settings};

const URL: &str = "https://a.home.example:8444/mcp";
const TLS_ROOT: &str = include_str!("../testdata/tls_root.pem");

/// A pledge of `jan` at the site `home`, with the site's SSH CA, and `hosts` (each with the key file it has) in
/// `config.json`.
pub(crate) fn lab(hosts: &[(&str, &str)]) -> Lab {
    Lab::build_with(
        |m| {
            let path = |name: &str| m.dir.path().join(name).to_string_lossy().into_owned();
            for key in ["ssh-ca", "other-ssh-ca", "other", "other-rogue"] {
                keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", &path(key)]);
            }
            // The service `other` of a.example, under each of the two hosts' keys.
            for (ca, key) in [("host", "other.pub"), ("other-host", "other-rogue.pub")] {
                let (ca, key) = (path(ca), path(key));
                let for_whom = ["-I", "o", "-n", "other@a.example", "-V", "20200101Z:20990101Z", "-O", "clear", &key];
                keygen(&[&["-q", "-s", &ca][..], &for_whom].concat());
            }
            let line = |name: &str| std::fs::read_to_string(path(&format!("{name}.pub"))).expect("pub");
            let hosts: Vec<Value> =
                hosts.iter().map(|(host, key)| json!({"host": host, "key": line(key).trim()})).collect();
            json!({"hosts": hosts, "broker": {
                "address": "broker.test:8443", "server_name": "broker.test", "tls_root": TLS_ROOT,
                "site_ca": m.ca_line(), "ssh_ca": line("ssh-ca").trim(), "site": "home",
            }})
        },
        KeyType::Ed25519,
    )
}

pub(crate) fn world(hosts: &[(&str, &str)]) -> W {
    W::of(lab(hosts))
}

/// How an entry is made.
#[derive(Clone, Copy)]
pub(crate) struct Made<'a> {
    pub(crate) ca: &'a str,
    pub(crate) key: &'a str,
    pub(crate) names: &'a [&'a str],
    pub(crate) valid: &'a str,
    pub(crate) option: Option<&'a str>,
    pub(crate) signer: &'a str,
    pub(crate) host: &'a str,
    pub(crate) name: &'a str,
    pub(crate) plus: i64,
    /// What the entry marks narrowable: action, position name, place.
    pub(crate) narrowable: &'a [(&'a str, &'a str, usize)],
}

/// probe on a.example, good in every point.
pub(crate) const GOOD: Made<'static> = Made {
    ca: "ssh-ca",
    key: "host",
    names: &["-n", "player,a.example,a.home.example"],
    valid: "-1h:+1h",
    option: None,
    signer: "svc",
    host: "a.example",
    name: "probe",
    plus: -60,
    narrowable: &[],
};

fn file(lab: &Lab, name: &str) -> PathBuf {
    lab.material.dir.path().join(name)
}

fn public(w: &W, name: &str) -> PublicKey {
    PublicKey::read(&file(&w.lab, &format!("{name}.pub"))).expect("public key")
}

/// A certificate by `made.ca` for `made.key`, `<type> <base64>`.
fn certificate(lab: &Lab, made: &Made<'_>, host: bool) -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!("cert{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let copy = file(lab, &format!("{name}.pub"));
    std::fs::copy(file(lab, &format!("{}.pub", made.key)), &copy).expect("copy");
    let ca = file(lab, made.ca).to_string_lossy().into_owned();
    let copy = copy.to_string_lossy().into_owned();
    let mut args = vec!["-q", "-s", &ca, "-I", "host", "-V", made.valid];
    args.extend(made.names);
    if host {
        args.push("-h");
    }
    if let Some(option) = made.option {
        args.extend(["-O", option]);
    }
    args.push(&copy);
    keygen(&args);
    let line = std::fs::read_to_string(file(lab, &format!("{name}-cert.pub"))).expect("certificate");
    line.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
}

pub(crate) fn made(lab: &Lab, made: &Made<'_>) -> ServiceEntry {
    let service = ServiceId { host: made.host.into(), name: made.name.into() };
    let at = Timestamp::from_unix(now() + made.plus).expect("time");
    let signer = Signer::certified(file(lab, made.signer)).expect("signer");
    let mut narrowable = p_act::Narrowable::new();
    for (action, position, place) in made.narrowable {
        narrowable.entry((*action).to_owned()).or_default().insert((*position).to_owned(), *place);
    }
    ServiceEntry::compose(&signer, &service, URL, at, &certificate(lab, made, true), &narrowable).expect("entry")
}

fn entry(w: &W, made: &Made<'_>) -> ServiceEntry {
    self::made(&w.lab, made)
}

fn services(w: &W) -> &KnownServices {
    &w.lab.rig.shared.services
}

pub(crate) fn carry(w: &mut W, entry: &ServiceEntry) {
    w.sign_in();
    w.feed(&ToPledge::carrying(entry)).expect("carried");
}

pub(crate) fn verified(w: &W) {
    let end = Instant::now() + Duration::from_secs(20);
    assert!(services(w).wait(services(w).came(), &|| Instant::now() >= end), "verified within 20 s");
}

pub(crate) fn take(w: &mut W, made: &Made<'_>) -> ServiceEntry {
    let entry = entry(w, made);
    carry(w, &entry);
    verified(w);
    entry
}

fn service(name: &str) -> ServiceId {
    ServiceId { host: "a.example".into(), name: name.into() }
}

fn host_key(w: &W, name: &str) -> HostKey {
    let shared = &w.lab.rig.shared;
    shared.services.host_key(&shared.approvals.config(), &service(name), shared.now())
}

fn offered(w: &W, named: &[&str]) -> Result<Vec<String>, NotOffered> {
    let shared = &w.lab.rig.shared;
    let named: Vec<String> = named.iter().map(|n| (*n).to_owned()).collect();
    let services = shared.services.offered(&shared.approvals.config(), &named, shared.now())?;
    Ok(services.into_iter().map(|s| format!("{}@{} {}", s.name, s.host, s.url)).collect())
}

fn assert_unused(w: &W, what: &str) {
    assert_eq!(host_key(w, "probe"), HostKey::Unknown, "{what}");
    assert_eq!(offered(w, &[]), Err(NotOffered::None), "{what}");
    assert_eq!(offered(w, &["probe@a.example"]), Err(NotOffered::NotKnown), "{what}");
}

fn refusals(w: &W) -> Vec<String> {
    w.events("service-entry-refused").iter().map(|e| e["code"].as_str().expect("code").to_owned()).collect()
}

/// A request of `service` on a.example under `agent`'s delegation, signed by the key `signer`.
fn request(w: &mut W, agent: &Agent, service: &str, rating: Rating, signer: &str) -> (Request, String) {
    let content = CallContent {
        id: CallId::parse(&crate::approvals_tests::uuid(w.lab.next_call)).expect("uuid"),
        deadline: Timestamp::from_unix(now() + 120).expect("time"),
        service: self::service(service),
        action: "rt procs".into(),
        params: vec![],
        claim: None,
    };
    w.lab.next_call += 1;
    let call = Call::compose(&content).expect("call");
    let sig = sign_call(&agent.signer, &call).expect("call's signature");
    let request = Request::compose(&call, &sig, rating, false).expect("request");
    let sig = sign_request(&Signer::certified(file(&w.lab, signer)).expect("signer"), &request).expect("signature");
    (request, sig)
}

/// pledge's answer to a harmless request of `service`, over `service.sock`.
fn ask(w: &mut W, agent: &Agent, service: &str, signer: &str) -> Answer {
    let (request, sig) = request(w, agent, service, Rating::HARMLESS, signer);
    w.lab.connect().ask(&request, &sig)
}

/// The answer pledge gives the broker.
fn answered(w: &W) -> Answer {
    let line = wait_for_line(w);
    match Message::parse(line.trim_ascii_end(), ClearancePolicy::Refused) {
        Ok(Message::Answer(answer)) => answer,
        other => panic!("an answer, not {other:?}"),
    }
}

fn submit(w: &mut W, request: &Request, sig: &str) {
    let submit = Submit::new(request.clone(), sig).expect("submit");
    w.feed(&ToPledge::Exchange(Box::new(Message::Submit(submit)))).expect("submit");
}

/// An agent for `services` on a.example, with the approval keys' certificates there.
fn agent(w: &mut W, services: &[&str]) -> Agent {
    w.ready();
    let mut args = Lab::start_args(&[], Some(words("open", "none", "none")), None, Some(3600));
    let url = args.services.remove(0).url;
    args.services = services
        .iter()
        .map(|name| crate::config::ServiceEntry { host: "a.example".into(), name: (*name).into(), url: url.clone() })
        .collect();
    let (_, agent) = w.start(args);
    agent
}

pub(crate) fn from_entries(named: &[&str]) -> StartArgs {
    StartArgs {
        services: vec![],
        entries: Some(named.iter().map(|n| (*n).to_owned()).collect()),
        ..Lab::start_args(&[], Some(words("open", "none", "none")), None, Some(3600))
    }
}

fn start_refused(w: &W, args: StartArgs) -> Option<Code> {
    crate::agents::start(&w.lab.rig.shared, args).err()
}

fn gate(w: &W) -> Gate {
    let gate = Gate::default();
    gate.close();
    *services(w).gate.lock().expect("gate") = gate.clone();
    gate
}

// ---------------------------------------------------------------------------
// The whole way
// ---------------------------------------------------------------------------

#[test]
fn a_carried_entry_that_verifies_is_what_an_agent_gets_and_what_its_requests_are_verified_with() {
    let mut w = world(&[]);
    w.ready();
    let made = take(&mut w, &GOOD);
    // Taken, and recorded: the fields, and nothing of the entry's bytes.
    let events = w.events("service-entry-taken");
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    for (member, value) in [
        ("host", "a.example".to_owned()),
        ("name", "probe".to_owned()),
        ("url", URL.to_owned()),
        ("host_key", public(&w, "host").fingerprint().to_string()),
        ("service_key", public(&w, "svc").fingerprint().to_string()),
        ("at", made.at.to_string()),
        ("hash", made.hash().to_string()),
    ] {
        assert_eq!(event[member], value.as_str(), "{member}");
    }
    let members: Vec<&String> = event.as_object().expect("object").keys().collect();
    assert_eq!(members.len(), 7 + 6, "schema_version, seq, time, prev, type, event and these: {members:?}");
    // An agent with neither own services nor options: the entry's URL and the broker's TLS root.
    let (data, agent) = w.start(from_entries(&[]));
    let bundle = STANDARD.decode(data["bundle"].as_str().expect("bundle")).expect("base64");
    let bundle = Bundle::parse(&bundle, w.lab.rig.shared.now()).expect("pact reads it");
    assert_eq!(bundle.config.services.len(), 1);
    assert_eq!(bundle.config.services[0].url, URL);
    assert_eq!(bundle.config.tls_root.as_deref(), Some(TLS_ROOT));
    let question = w.lab.rig.shown().into_iter().find(|s| s.contains("start an agent")).expect("question");
    assert!(
        question.ends_with("for probe on a.example; reached: probe@a.example at a.home.example:8444"),
        "{question}"
    );
    // A request from the broker, signed by the service's key: verified with the entry's host key, approved.
    let (request, sig) = request(&mut w, &agent, "probe", Rating::HARMLESS, "svc");
    submit(&mut w, &request, &sig);
    let answer = answered(&w);
    assert_eq!(w.verifies_with_ca(&request, approval(&answer)), ApprovalKind::Automatic);
    // A delegation is bound to host and name as before.
    let answer = ask(&mut w, &agent, "other", "other");
    assert_eq!(refusal(&answer), PledgeReason::ServiceNotDelegated);
}

// ---------------------------------------------------------------------------
// What is never used
// ---------------------------------------------------------------------------

#[test]
fn an_entry_that_fails_one_point_is_used_for_no_request_offered_to_no_agent_and_recorded_by_its_code() {
    let mut w = world(&[]);
    let agent = agent(&mut w, &["probe"]);
    let long = "p".repeat(65);
    for (what, made, code) in [
        ("another SSH CA", Made { ca: "other-ssh-ca", ..GOOD }, "host-certificate-issuer"),
        ("the approvals CA", Made { ca: "site-ca", ..GOOD }, "host-certificate-issuer"),
        ("the host's own key as the CA", Made { ca: "host", ..GOOD }, "host-certificate-issuer"),
        ("another host's certificate", Made { names: &["-n", "b.example"], ..GOOD }, "host-certificate-name"),
        ("a pattern", Made { names: &["-n", "*.example"], ..GOOD }, "host-certificate-name"),
        ("no principals", Made { names: &[], ..GOOD }, "host-certificate-name"),
        ("lapsed", Made { valid: "-2h:-1h", ..GOOD }, "host-certificate-expired"),
        ("not valid yet", Made { valid: "+1h:+2h", ..GOOD }, "host-certificate-not-yet-valid"),
        ("a critical option", Made { option: Some("critical:x=y"), ..GOOD }, "host-certificate-option"),
        ("ahead of the clock", Made { plus: 120, ..GOOD }, "at-ahead"),
        ("a service another host certified", Made { signer: "rogue", ..GOOD }, "signature"),
        ("another service of the host", Made { signer: "other", ..GOOD }, "signature"),
        ("the key of another host", Made { key: "other-host", ..GOOD }, "signature"),
        ("a name too long to be shown", Made { name: &long, ..GOOD }, "name-too-long"),
    ] {
        let before = refusals(&w).len();
        take(&mut w, &made);
        assert_eq!(refusals(&w)[before..], [code], "{what}");
        assert_unused(&w, what);
        assert_eq!(refusal(&ask(&mut w, &agent, "probe", "svc")), PledgeReason::ServiceMismatch, "{what}");
        assert_eq!(start_refused(&w, from_entries(&[])), Some(Code::NoServices), "{what}");
    }
    // A user certificate in the place of a host's is no entry at all.
    let good = entry(&w, &GOOD);
    let host_cert = certificate(&w.lab, &GOOD, false);
    let signed = Signed { doc: good.doc.clone(), sig: good.doc_sig.clone() };
    let carried = ToPledge::Carried { namespace: "service-v1@procession".into(), signed, host_cert: Some(host_cert) };
    w.feed(&carried).expect("ignored");
    verified(&w);
    assert_eq!(refusals(&w).last().map(String::as_str), Some("malformed"));
    assert_unused(&w, "a user certificate");
    assert!(w.events("service-entry-taken").is_empty());
    assert!(!w.lab.rig.dir.path().join(FILE_NAME).exists(), "nothing was kept");
    let events = format!("{:?}", w.events("service-entry-refused"));
    assert!(!events.contains("a.home.example") && !events.contains("SSH SIGNATURE"), "{events}");
}

#[test]
fn a_host_key_that_only_the_brokers_word_supports_verifies_no_request() {
    let mut w = world(&[]);
    let agent = agent(&mut w, &["probe"]);
    // The broker's own CA certified its own host key; the request is signed under that key, and all of it fits.
    take(&mut w, &Made { ca: "other-ssh-ca", key: "other-host", signer: "rogue", ..GOOD });
    assert_eq!(refusal(&ask(&mut w, &agent, "probe", "rogue")), PledgeReason::ServiceMismatch);
}

#[test]
fn an_entry_that_is_only_parsed_is_used_for_nothing() {
    let mut w = world(&[]);
    let agent = agent(&mut w, &["probe"]);
    let gate = gate(&w);
    let entry = entry(&w, &GOOD);
    carry(&mut w, &entry);
    gate.wait_for(1);
    assert_unused(&w, "waiting to be verified");
    // Over service.sock, where nothing is waited for.
    assert_eq!(refusal(&ask(&mut w, &agent, "probe", "svc")), PledgeReason::ServiceMismatch);
    assert_eq!(start_refused(&w, from_entries(&[])), Some(Code::Unavailable), "not the part that is verified by now");
    gate.open();
    verified(&w);
    assert!(matches!(host_key(&w, "probe"), HostKey::Is(_)));
}

#[test]
fn without_the_sites_ssh_ca_an_entry_is_ignored() {
    let w = world(&[]);
    let config = w.lab.rig.dir.path().join("config.json");
    let mut text: Value = serde_json::from_slice(&std::fs::read(&config).expect("read")).expect("json");
    text["broker"].as_object_mut().expect("broker").remove("ssh_ca");
    write_settings(&config, &text.to_string());
    let mut w = w.restart();
    take(&mut w, &GOOD);
    assert_unused(&w, "no ssh_ca");
    assert_eq!(services(&w).came(), 0);
    assert!(refusals(&w).is_empty());
}

// ---------------------------------------------------------------------------
// The latest, also across restarts
// ---------------------------------------------------------------------------

#[test]
fn an_older_entry_never_takes_the_place_of_a_newer_one_also_not_after_a_restart() {
    let mut w = world(&[]);
    let older = entry(&w, &Made { plus: -120, key: "other-host", signer: "rogue", ..GOOD });
    let newer = take(&mut w, &GOOD);
    for restarted in [false, true] {
        if restarted {
            w = w.restart();
        }
        assert_eq!(host_key(&w, "probe"), HostKey::Is(public(&w, "host")), "kept across a restart: {restarted}");
        for entry in [&older, &newer] {
            carry(&mut w, entry);
            verified(&w);
        }
        assert_eq!(host_key(&w, "probe"), HostKey::Is(public(&w, "host")));
        assert_eq!(w.events("service-entry-taken").len(), 1, "every sign-in brings the list again: no event for it");
        assert!(refusals(&w).is_empty());
    }
    take(&mut w, &Made { plus: 0, key: "other-host", signer: "rogue", ..GOOD });
    assert_eq!(host_key(&w, "probe"), HostKey::Is(public(&w, "other-host")), "a later one does");
}

#[test]
fn a_held_entry_whose_certificate_lapsed_is_not_used_and_still_keeps_an_older_one_out() {
    let mut w = world(&[]);
    take(&mut w, &GOOD);
    edit_store(&w, |store| store["services"][0]["valid_before"] = (now() - 1).into());
    let mut w = w.restart();
    assert_unused(&w, "lapsed");
    take(&mut w, &Made { plus: -120, ..GOOD });
    assert_unused(&w, "an older one");
    assert_eq!(w.events("service-entry-taken").len(), 1);
    let listed = list(&w);
    assert_eq!((&listed[0]["lapsed"], &listed[0]["usable"]), (&json!(true), &json!(false)));
    // So is one that the clock, set back, has not reached.
    edit_store(&w, |store| {
        store["services"][0]["valid_before"] = (now() + 3600).into();
        store["services"][0]["at"] = Timestamp::from_unix(now() + 120).expect("time").to_string().into();
    });
    assert_unused(&w.restart(), "ahead of the clock");
}

fn edit_store(w: &W, edit: impl FnOnce(&mut Value)) {
    let path = w.lab.rig.dir.path().join(FILE_NAME);
    let mut store = std::fs::read(&path).map_or_else(
        |_| {
            let ca = public(w, "ssh-ca").to_string();
            json!({"v": 1, "for": {"ssh_ca": ca, "person": "jan", "site": "home"}, "services": []})
        },
        |bytes| serde_json::from_slice(&bytes).expect("json"),
    );
    edit(&mut store);
    write_settings(&path, &store.to_string());
}

/// A row of the store for `name` on `host`.
fn row(w: &W, host: &str, name: &str, url: &str) -> Value {
    json!({
        "host": host, "name": name, "url": url, "at": "2026-11-30T10:00:00Z",
        "host_key": public(w, "host").to_string(), "service_key": public(w, "svc").fingerprint().as_str(),
        "valid_after": 0, "valid_before": 4_000_000_000_u64, "hash": p_act::DocumentHash::of(b"x").to_string(),
    })
}

#[test]
fn nothing_of_a_store_made_for_another_ssh_ca_person_or_site_is_used_and_the_first_new_entry_replaces_it() {
    for member in ["ssh_ca", "person", "site"] {
        let mut w = world(&[]);
        take(&mut w, &GOOD);
        let other = public(&w, "other-ssh-ca").to_string();
        edit_store(&w, |store| {
            store["for"][member] = if member == "ssh_ca" { other.as_str() } else { "eva" }.into();
            // Later than anything that comes: it would keep out what is this site's own.
            store["services"][0]["at"] = "2098-01-01T00:00:00Z".into();
            store["services"][0]["valid_before"] = u64::MAX.into();
        });
        let mut w = w.restart();
        assert_unused(&w, member);
        assert!(list(&w).is_empty(), "{member}");
        take(&mut w, &Made { name: "other", signer: "other", ..GOOD });
        assert_eq!(host_key(&w, "other"), HostKey::Is(public(&w, "host")));
        assert_unused_probe(&w, member);
        let w = w.restart();
        assert_unused_probe(&w, member);
        assert_eq!(list(&w).len(), 1, "{member}");
    }
}

fn assert_unused_probe(w: &W, what: &str) {
    assert_eq!(host_key(w, "probe"), HostKey::Unknown, "{what}");
    assert_eq!(offered(w, &["probe@a.example"]), Err(NotOffered::NotKnown), "{what}");
}

#[test]
fn the_store_is_0600_refused_whole_and_one_that_is_full_reads_back() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut w = world(&[]);
    take(&mut w, &GOOD);
    let path = w.lab.rig.dir.path().join(FILE_NAME);
    assert_eq!(std::fs::metadata(&path).expect("meta").permissions().mode() & 0o7777, 0o600);
    assert!(!path.with_extension("json.new").exists());
    let good: Value = serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");

    let dir = TestDir::new("services");
    let path = dir.path().join(FILE_NAME);
    assert!(KnownServices::open(path.clone()).is_ok(), "a missing file is empty");
    let refused = |text: &str, what: &str| {
        write_settings(&path, text);
        assert!(matches!(KnownServices::open(path.clone()), Err(Error::Corrupt { .. })), "{what}");
    };
    let edited = |edit: &dyn Fn(&mut Value)| {
        let mut store = good.clone();
        edit(&mut store);
        store.to_string()
    };
    refused("", "empty");
    refused("[]", "not an object");
    refused(&format!("{} {{}}", good), "more than one");
    refused(&good.to_string().replacen("\"v\":1", "\"v\":1,\"v\":1", 1), "a member twice");
    refused(&edited(&|s| s["v"] = 2.into()), "another version");
    refused(&edited(&|s| s["x"] = 1.into()), "an unknown member");
    refused(&edited(&|s| s["services"][0]["x"] = 1.into()), "an unknown member of a row");
    for (member, value) in [
        ("host", "a b"),
        ("name", "Probe"),
        ("url", "http://127.0.0.1/mcp"),
        ("at", "yesterday"),
        ("host_key", "ssh-rsa AAAA"),
        ("service_key", "SHA256:x"),
        ("hash", "sha256:x"),
    ] {
        refused(&edited(&|s| s["services"][0][member] = value.into()), member);
    }
    refused(&edited(&|s| s["services"] = vec![s["services"][0].clone(); 2].into()), "a service twice");
    write_settings(&path, &good.to_string());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o620)).expect("chmod");
    assert!(KnownServices::open(path.clone()).is_err(), "a file others can write");

    // The largest rows, in the largest number; and one more.
    let url = format!("https://a.example/{}", "\"".repeat(2048 - 18));
    let name = "p".repeat(64);
    let host = |n: usize| format!("{n:064}");
    let rows = |n: usize| (0..n).map(|n| row(&w, &host(n), &name, &url)).collect::<Vec<_>>();
    write_settings(&path, &edited(&|s| s["services"] = rows(MAX_SERVICES).into()));
    KnownServices::open(path.clone()).expect("a full store reads back");
    refused(&edited(&|s| s["services"] = rows(MAX_SERVICES + 1).into()), "more than pledge keeps");
    let of_one = |n: usize| (0..n).map(|n| row(&w, "a.example", &format!("s{n}"), URL)).collect::<Vec<_>>();
    refused(&edited(&|s| s["services"] = of_one(MAX_PER_HOST + 1).into()), "more of one host than pledge keeps");
}

#[test]
fn an_entry_that_cannot_be_stored_is_not_used() {
    let mut w = world(&[]);
    // Something that is no file lies where the new store is written.
    let blocked = w.lab.rig.dir.path().join(FILE_NAME).with_extension("json.new");
    std::fs::create_dir_all(blocked.join("x")).expect("dir");
    let entry = take(&mut w, &GOOD);
    assert_unused(&w, "not stored");
    assert_eq!(refusals(&w), ["not-stored"]);
    assert!(w.events("service-entry-taken").is_empty());
    std::fs::remove_dir_all(&blocked).expect("removed");
    carry(&mut w, &entry);
    verified(&w);
    assert!(matches!(host_key(&w, "probe"), HostKey::Is(_)), "taken once it can be");
}

#[test]
fn a_host_has_a_bounded_part_of_the_store_and_a_full_store_still_takes_a_renewal() {
    let mut w = world(&[]);
    edit_store(&w, |store| {
        let rows: Vec<Value> = (1..MAX_PER_HOST).map(|n| row(&w, "a.example", &format!("s{n}"), URL)).collect();
        store["services"] = rows.into();
    });
    w = w.restart();
    take(&mut w, &GOOD);
    assert!(matches!(host_key(&w, "probe"), HostKey::Is(_)), "the last place of the host");
    take(&mut w, &Made { name: "other", signer: "other", ..GOOD });
    assert_eq!(refusals(&w), ["list-full-host"]);
    assert_eq!(host_key(&w, "other"), HostKey::Unknown);
    take(&mut w, &Made { plus: 0, ..GOOD });
    assert_eq!(w.events("service-entry-taken").len(), 2, "renewed");
    // The store in all: 512 of other hosts, and probe is none of them.
    edit_store(&w, |store| {
        let rows: Vec<Value> = (0..MAX_SERVICES).map(|n| row(&w, &format!("h{n}"), "probe", URL)).collect();
        store["services"] = rows.into();
    });
    w = w.restart();
    take(&mut w, &Made { plus: 10, ..GOOD });
    assert_eq!(refusals(&w), ["list-full-host", "list-full"]);
    assert_unused_probe(&w, "full");
}

#[test]
fn a_refused_entry_is_recorded_once_and_the_refusals_are_bounded() {
    let mut w = world(&[]);
    let bad = take(&mut w, &Made { ca: "other-ssh-ca", ..GOOD });
    w.disconnect();
    carry(&mut w, &bad);
    verified(&w);
    assert_eq!(refusals(&w), ["host-certificate-issuer"], "not once per sign-in");
    let event = &w.events("service-entry-refused")[0];
    assert_eq!((&event["host"], &event["name"]), (&json!("a.example"), &json!("probe")));
    assert_eq!(event["hash"], bad.hash().to_string());
    take(&mut w, &Made { ca: "other-ssh-ca", plus: 0, ..GOOD });
    assert_eq!(refusals(&w).len(), 2, "another entry is another refusal");
    for n in 0..200 {
        let signed = Signed { doc: format!("no document {n}").into_bytes(), sig: bad.doc_sig.clone() };
        let host_cert = Some(bad.host_cert_line.clone());
        w.feed(&ToPledge::Carried { namespace: "service-v1@procession".into(), signed, host_cert }).expect("ignored");
    }
    let codes = refusals(&w);
    assert_eq!(codes.len(), 128 + 1);
    assert_eq!(codes.last().map(String::as_str), Some("more"));
}

// ---------------------------------------------------------------------------
// Which key a request is verified with
// ---------------------------------------------------------------------------

#[test]
fn the_host_key_of_one_services_entry_is_not_used_for_another_service() {
    let mut w = world(&[]);
    let agent = agent(&mut w, &["probe", "other"]);
    take(&mut w, &Made { name: "other", signer: "other", ..GOOD });
    approval(&ask(&mut w, &agent, "other", "other"));
    assert_eq!(refusal(&ask(&mut w, &agent, "probe", "svc")), PledgeReason::ServiceMismatch, "no entry of its own");
    // A rotation: the two services of the host hold entries with different keys. Each is verified with its own.
    take(&mut w, &Made { key: "other-host", signer: "rogue", ..GOOD });
    approval(&ask(&mut w, &agent, "probe", "rogue"));
    assert_eq!(refusal(&ask(&mut w, &agent, "probe", "svc")), PledgeReason::ServiceMismatch, "the other's key");
    approval(&ask(&mut w, &agent, "other", "other"));
}

#[test]
fn where_the_persons_file_and_the_site_have_different_keys_for_a_host_its_requests_are_refused_and_both_are_told_why() {
    let mut w = world(&[("a.example", "other-host")]);
    let agent = agent(&mut w, &["probe", "other"]);
    approval(&ask(&mut w, &agent, "probe", "rogue"));
    approval(&ask(&mut w, &agent, "other", "other-rogue"));
    take(&mut w, &GOOD);
    for signer in ["svc", "rogue"] {
        assert_eq!(refusal(&ask(&mut w, &agent, "probe", signer)), PledgeReason::ServiceMismatch, "{signer}");
        let last = w.lab.entries().pop().expect("entry");
        assert!(last["why"].as_str().is_some_and(|why| why.contains("different keys")), "{last}");
    }
    let told: Vec<String> = w.lab.rig.shown().into_iter().filter(|s| s.starts_with("tell ")).collect();
    assert_eq!(told.len(), 1, "once: {told:?}");
    for key in ["host", "other-host"] {
        assert!(told[0].contains(public(&w, key).fingerprint().as_str()) && told[0].contains("a.example"), "{told:?}");
    }
    assert_eq!(list(&w)[0]["own_key_differs"], true);
    // A service of the host the site says nothing of: the person's key is in doubt for it too.
    for signer in ["other", "other-rogue"] {
        assert_eq!(refusal(&ask(&mut w, &agent, "other", signer)), PledgeReason::ServiceMismatch, "{signer}");
    }
    // The site's entry lapsed: the person's own key is what there is.
    edit_store(&w, |store| store["services"][0]["valid_before"] = (now() - 1).into());
    let mut w = w.restart();
    assert_eq!(host_key(&w, "probe"), HostKey::Is(public(&w, "other-host")));
    w.ready();
    approval(&ask(&mut w, &agent, "probe", "rogue"));
}

#[test]
fn the_persons_file_and_an_entry_that_agree_and_the_file_alone_verify_a_request() {
    let mut w = world(&[("a.example", "host")]);
    let agent = agent(&mut w, &["probe", "other"]);
    approval(&ask(&mut w, &agent, "probe", "svc"));
    take(&mut w, &GOOD);
    approval(&ask(&mut w, &agent, "probe", "svc"));
    approval(&ask(&mut w, &agent, "other", "other"));
    assert_eq!(list(&w)[0]["own_key_differs"], false);
}

// ---------------------------------------------------------------------------
// Entries before requests, and nothing else waits
// ---------------------------------------------------------------------------

fn no_answer(w: &W, hash: &str) {
    crate::approvals_tests::settle(|| w.lab.rig.shared.approvals.holders(hash) == Some(1));
    thread::sleep(Duration::from_millis(300));
    assert!(w.written().is_empty(), "not judged before the entry");
    assert_eq!(w.lab.rig.shared.approvals.holders(hash), Some(1), "held");
}

#[test]
fn a_request_is_judged_after_the_entries_that_came_before_it_and_can_end_while_it_waits() {
    let mut w = world(&[]);
    let agent = agent(&mut w, &["probe"]);
    let gate = gate(&w);
    let carried = entry(&w, &GOOD);
    let (judged, judged_sig) = request(&mut w, &agent, "probe", Rating::HARMLESS, "svc");
    let (dropped, dropped_sig) = request(&mut w, &agent, "probe", Rating::HARMLESS, "svc");
    let (released, released_sig) = request(&mut w, &agent, "probe", Rating::HARMLESS, "svc");
    carry(&mut w, &carried);
    gate.wait_for(1);
    // Cancelled while it waits: over, not answered, not signed.
    submit(&mut w, &dropped, &dropped_sig);
    no_answer(&w, &dropped.hash().to_string());
    w.feed(&ToPledge::Exchange(Box::new(Message::Cancel(Cancel { request: dropped.hash() })))).expect("cancel");
    settle(|| w.lab.results().iter().any(|(result, _)| result == "cancelled"));
    assert_eq!(w.lab.results(), [("cancelled".to_owned(), None)]);
    // The broker cannot clear: what waits is closed, and comes again.
    submit(&mut w, &released, &released_sig);
    no_answer(&w, &released.hash().to_string());
    w.session.handle(br#"{"schema_version":1,"type":"not-ready","reason":"certificate"}"#).expect("not ready");
    settle(|| w.lab.results().iter().any(|(result, _)| result == "closed"));
    assert_eq!(w.lab.results().last(), Some(&("closed".to_owned(), None)));
    // Blocked while it waits.
    submit(&mut w, &released, &released_sig);
    no_answer(&w, &released.hash().to_string());
    w.lab.rig.shared.approvals.refuse_waiting(|_| true, PledgeReason::Blocked);
    let answer = answered(&w);
    assert_eq!(refusal(&answer), PledgeReason::Blocked);
    // Verified with the entry's key as soon as that is known.
    submit(&mut w, &judged, &judged_sig);
    no_answer(&w, &judged.hash().to_string());
    gate.open();
    let answer = answered(&w);
    approval(&answer);
}

#[test]
fn a_request_submitted_again_while_it_waits_is_judged_after_what_came_before_that_too() {
    let mut w = world(&[]);
    let agent = agent(&mut w, &["probe"]);
    let gate = gate(&w);
    let (first, second) = (entry(&w, &Made { name: "other", signer: "other", ..GOOD }), entry(&w, &GOOD));
    let (request, sig) = request(&mut w, &agent, "probe", Rating::HARMLESS, "svc");
    carry(&mut w, &first);
    gate.wait_for(1);
    submit(&mut w, &request, &sig);
    no_answer(&w, &request.hash().to_string());
    // The thread has taken out the first alone: the second is through some time after it.
    carry(&mut w, &second);
    submit(&mut w, &request, &sig);
    gate.open();
    let answer = answered(&w);
    approval(&answer);
}

#[test]
fn a_request_whose_deadline_passes_while_entries_are_verified_is_expired() {
    let mut w = world(&[]);
    let agent = agent(&mut w, &["probe"]);
    let gate = gate(&w);
    let carried = entry(&w, &GOOD);
    carry(&mut w, &carried);
    gate.wait_for(1);
    let (call, call_sig) = w.lab.call(&agent, &[], 2);
    let (request, sig) = w.lab.request(&call, &call_sig, Rating::HARMLESS, "svc");
    submit(&mut w, &request, &sig);
    settle(|| !w.lab.results().is_empty());
    assert_eq!(w.lab.results(), [("expired".to_owned(), None)]);
    assert!(w.lab.entries()[0]["why"].as_str().is_some_and(|why| why.contains("not verified in time")));
    gate.open();
}

/// A broker that says its lines one after the other and then nothing; what pledge writes is kept.
struct Script {
    lines: std::vec::IntoIter<Vec<u8>>,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Transport for Script {
    fn binding(&mut self) -> std::io::Result<Secret32> {
        Ok(BINDING)
    }
    fn write_line(&mut self, line: &[u8]) -> std::io::Result<()> {
        self.written.lock().expect("written").push(line.to_vec());
        Ok(())
    }
    fn read_line(&mut self, wait: Duration) -> std::io::Result<Option<Vec<u8>>> {
        Ok(self.lines.next().or_else(|| {
            thread::sleep(wait.min(Duration::from_millis(5)));
            None
        }))
    }
}

/// `n` entries of as many hosts, which parse and do not verify.
fn many(w: &W, n: usize) -> Vec<ServiceEntry> {
    let one = entry(w, &GOOD);
    (0..n)
        .map(|n| {
            let doc = String::from_utf8(one.doc.clone()).expect("text").replace("a.example", &format!("h{n}"));
            ServiceEntry::from_parts(doc.into_bytes(), one.doc_sig.clone(), one.host_cert_line.clone()).expect("parses")
        })
        .collect()
}

#[test]
fn a_full_list_stops_neither_the_pings_nor_a_dialog() {
    let mut w = world(&[("a.example", "host")]);
    let agent = agent(&mut w, &["probe"]);
    let gate = gate(&w);
    let mut messages = vec![ToPledge::Challenge(NONCE), ToPledge::Ready];
    messages.extend(many(&w, MAX_SERVICES).iter().map(ToPledge::carrying));
    let lines: Vec<Vec<u8>> = messages.iter().map(|m| m.encode().expect("encodes").trim_ascii_end().to_vec()).collect();
    let written: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let mut transport = Script { lines: lines.into_iter(), written: Arc::clone(&written) };
    let site_ca = PublicKey::parse(&w.lab.material.ca_line()).expect("ca");
    let cfg = Arc::new(SessionConfig { person: "jan".into(), site_ca });
    let mut session = Session::new(Arc::clone(&w.lab.rig.shared), Arc::clone(&w.link), cfg, BINDING);
    session.set_ping(Duration::from_millis(100));
    let (_tx, rx) = mpsc::channel();
    let running = thread::spawn(move || drop(session.run(&mut transport, &rx)));
    // The thread that verifies stands at the first entry; the link has read them all and goes on pinging.
    gate.wait_for(1);
    settle(|| services(&w).came() == MAX_SERVICES as u64);
    assert_eq!(services(&w).came(), MAX_SERVICES as u64);
    let pings = || written.lock().expect("written").iter().filter(|l| l.windows(6).any(|w| w == b"\"ping\"")).count();
    let before = pings();
    settle(|| pings() >= before + 3);
    assert!(pings() >= before + 3, "{} pings, {before} before", pings());
    // A dialog opens and is answered meanwhile.
    for _ in 0..2 {
        w.lab.rig.dialogs.push(yes());
    }
    let (asked, sig) = request(&mut w, &agent, "probe", INTERNAL, "svc");
    let answer = w.lab.connect().ask(&asked, &sig);
    assert_eq!(w.verifies_with_ca(&asked, approval(&answer)), ApprovalKind::Confirmed);
    w.link.stop();
    running.join().expect("link");
    // The gate stays closed: 512 signatures that do not verify are not worth the runs.
}

#[test]
fn the_queue_is_bounded_and_what_waits_in_it_is_not_queued_twice() {
    let mut w = world(&[]);
    let gate = gate(&w);
    let entries = many(&w, 2 * MAX_SERVICES + 64);
    for entry in entries.iter().chain(&entries[100..200]) {
        carry(&mut w, entry);
    }
    gate.wait_for(1);
    // What the thread took out to verify is not in the queue any more.
    let (least, most) = (2 * MAX_SERVICES as u64, 2 * MAX_SERVICES as u64 + 32);
    let came = services(&w).came();
    assert!((least..=most).contains(&came), "{came}");
    let codes = refusals(&w);
    assert_eq!(codes, vec!["queue-full".to_owned(); entries.len() - came as usize], "each that found no place, once");
}

// ---------------------------------------------------------------------------
// The services of an agent
// ---------------------------------------------------------------------------

#[test]
fn an_agent_gets_the_entries_named_or_all_that_are_good_and_never_more_than_a_bundle_takes() {
    let w = world(&[]);
    let fill = |n: usize, url: &str| {
        let rows: Vec<Value> = (0..n).map(|n| row(&w, &format!("h{n:02}"), "probe", url)).collect();
        edit_store(&w, |store| store["services"] = rows.into());
    };
    fill(MAX_OFFERED + 1, URL);
    let mut lapsed = row(&w, "hx", "probe", URL);
    lapsed["valid_before"] = (now() - 1).into();
    edit_store(&w, |store| store["services"].as_array_mut().expect("services").push(lapsed));
    let mut w = w.restart();
    assert_eq!(offered(&w, &[]), Err(NotOffered::TooMany), "all would be more than a bundle takes");
    assert_eq!(offered(&w, &["probe@h01"]), Ok(vec![format!("probe@h01 {URL}")]));
    let all: Vec<String> = (0..=MAX_OFFERED).map(|n| format!("probe@h{n:02}")).collect();
    let named: Vec<&str> = all.iter().map(String::as_str).collect();
    assert_eq!(offered(&w, &named[1..]).map(|s| s.len()), Ok(MAX_OFFERED));
    assert_eq!(offered(&w, &named), Err(NotOffered::TooMany));
    for wrong in ["probe@hx", "other@h01", "probe@h", "h01/probe", "probe"] {
        assert_eq!(offered(&w, &["probe@h01", wrong]), Err(NotOffered::NotKnown), "{wrong}: none, not a part");
    }
    // As codes of `agents.start`, before anybody is asked.
    w.ready();
    for (args, code) in [
        (from_entries(&[]), Code::TooManyServices),
        (from_entries(&["probe@hx"]), Code::UnknownService),
        (from_entries(&["probe@h01", "probe@h01"]), Code::BadArguments),
        (StartArgs { tls_root: Some(TLS_ROOT.into()), ..from_entries(&["probe@h01"]) }, Code::BadArguments),
        (StartArgs { entries: Some(vec![]), ..Lab::start_args(&[], None, None, None) }, Code::BadArguments),
    ] {
        assert_eq!(start_refused(&w, args), Some(code));
    }
    assert!(!w.lab.rig.shown().iter().any(|s| s.contains("start an agent")));
    // The number and the size are what a bundle really takes.
    let (data, _) = w.start(from_entries(&named[1..]));
    assert!(data["bundle"].is_string());
    let fits = |n: usize| {
        let mut args = Lab::start_args(&[], None, None, None);
        args.services = (0..n)
            .map(|n| crate::config::ServiceEntry {
                host: format!("h{n}"),
                name: "probe".into(),
                url: "http://127.0.0.1/mcp".into(),
            })
            .collect();
        let lab = Lab::new();
        lab.rig.dialogs.push(yes());
        crate::agents::start(&lab.rig.shared, args).map(drop)
    };
    assert_eq!((fits(MAX_OFFERED), fits(MAX_OFFERED + 1)), (Ok(()), Err(Code::BadArguments)));
    let w = {
        let rows: Vec<Value> = (0..MAX_OFFERED)
            .map(|n| row(&w, &format!("h{n}"), "probe", &format!("https://a.example/{}", "\"".repeat(2000))))
            .collect();
        edit_store(&w, |store| store["services"] = rows.into());
        w.restart()
    };
    assert_eq!(offered(&w, &[]), Err(NotOffered::TooMany), "more bytes than a bundle takes");
}

#[test]
fn a_page_of_services_list_stays_below_the_line_with_256_services_of_the_largest_rows() {
    let w = world(&[]);
    let url = format!("https://a.example/{}", "\"".repeat(2048 - 18));
    let rows: Vec<Value> = (0..MAX_OFFERED).map(|n| row(&w, &format!("{n:064}"), &"p".repeat(64), &url)).collect();
    edit_store(&w, |store| store["services"] = rows.into());
    let w = w.restart();
    let config = w.lab.rig.shared.approvals.config();
    let page = services(&w).page(&config, None, Timestamp::from_unix(now()).expect("time"));
    assert_eq!(page["services"].as_array().map(Vec::len), Some(16));
    let line = serde_json::to_vec(&json!({"id": 1, "data": page})).expect("json").len();
    assert!(line < crate::control::MAX_LINE, "{line}");
}

// ---------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------

fn client(w: &W) -> Client {
    let (client, server) = std::os::unix::net::UnixStream::pair().expect("pair");
    let shared = Arc::clone(&w.lab.rig.shared);
    thread::spawn(move || crate::control::serve(&shared, server));
    Client::from_stream(client)
}

/// The services as `pledge status` gets them, over `control.sock`.
fn list(w: &W) -> Vec<Value> {
    known_services(&mut client(w)).expect("services")
}

fn status_text(w: &W) -> String {
    let mut data = client(w).call("status", json!({})).expect("status");
    data["services"] = list(w).into();
    crate::status::text(&crate::outside::json(&data))
}

#[test]
fn status_lists_every_service_pledge_knows_whatever_their_number_and_size() {
    let mut w = world(&[]);
    assert!(status_text(&w).contains("services of the site: none known\n"));
    let made = take(&mut w, &GOOD);
    let listed = list(&w);
    assert_eq!(listed.len(), 1);
    for (member, value) in [
        ("host", json!("a.example")),
        ("name", json!("probe")),
        ("url", json!(URL)),
        ("at", json!(made.at.to_string())),
    ] {
        assert_eq!(listed[0][member], value);
    }
    let until = Timestamp::from_unix(i64::try_from(made.host_cert.valid_before).expect("time")).expect("time");
    let line = format!("  probe@a.example  {URL}  entered {}  the host's certificate is good until {until}\n", made.at);
    assert!(status_text(&w).contains(&line), "{}", status_text(&w));
    edit_store(&w, |store| store["services"][0]["valid_before"] = 1_700_000_000_u64.into());
    let w = w.restart();
    let text = status_text(&w);
    assert!(text.contains("the host's certificate lapsed at 2023-11-14T22:13:20Z: not used\n"), "{text}");
    // More than one line of the socket takes.
    let url = format!("https://a.example/{}", "\"".repeat(2000));
    let rows: Vec<Value> = (0..MAX_SERVICES).map(|n| row(&w, &format!("h{n:03}"), "probe", &url)).collect();
    edit_store(&w, |store| store["services"] = rows.into());
    let w = w.restart();
    let hosts: Vec<String> = list(&w).iter().map(|s| s["host"].as_str().expect("host").to_owned()).collect();
    assert_eq!(hosts, (0..MAX_SERVICES).map(|n| format!("h{n:03}")).collect::<Vec<_>>());
}
