//! A service enters itself at the broker, the broker keeps the list and carries it to every pledge: with real signatures
//! from `ssh-keygen`, over in-memory streams.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::*;
use p_act::broker::EntryMessage;
use p_act::sign::{Signer, signature_from_base64};
use p_act::{HostTrust, ServiceEntry, ServiceId, Timestamp};
use p_age::core::{Settings, StateError};
use p_age::services::{FILE_NAME, MAX_PER_HOST, Services};
use p_age::testing::{BrokerSetup, PersonSpec, SiteBuilder};
use serde_json::{Value, json};

/// The site's SSH CA, and what makes entries of the world's host.
struct Entries {
    ssh_ca: PathBuf,
    host_cert: String,
}

/// A host certificate for `key` by `ca`, `<type> <base64>`.
fn host_cert(w: &World, ca: &Path, key: &Path, names: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("host.pub");
    std::fs::copy(format!("{}.pub", key.display()), &copy).unwrap();
    w.keys.keygen(&[
        "-q",
        "-h",
        "-s",
        ca.to_str().unwrap(),
        "-I",
        "host",
        "-n",
        names,
        "-V",
        VALID,
        copy.to_str().unwrap(),
    ]);
    let line = std::fs::read_to_string(dir.path().join("host-cert.pub")).unwrap();
    line.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
}

impl Entries {
    fn new(w: &World) -> Entries {
        let ssh_ca = w.keys.key("ssh-ca");
        let host_cert = host_cert(w, &ssh_ca, &w.host_key, "a.example,a.home.example");
        Entries { ssh_ca, host_cert }
    }

    /// The entry of `name` on the world's host, made `plus` seconds from the world's clock by `key` (a certified key).
    fn of(&self, w: &World, name: &str, key: &Path, plus: i64) -> ServiceEntry {
        let service = ServiceId { host: "a.example".into(), name: name.into() };
        let at = Timestamp::from_unix(w.clock.unix() + plus).unwrap();
        let signer = Signer::certified(key).unwrap();
        ServiceEntry::compose(
            &signer,
            &service,
            "https://a.home.example:8444/mcp",
            at,
            &self.host_cert,
            &Default::default(),
        )
        .unwrap()
    }

    /// The entry of the world's service.
    fn probe(&self, w: &World, plus: i64) -> ServiceEntry {
        self.of(w, "probe", &w.service, plus)
    }
}

/// What the broker answers to `entry`: `kept`, or the reason; checked to be one answer, for this entry, and the end.
async fn send(w: &World, entry: &ServiceEntry) -> String {
    send_to(&w.broker, &EntryMessage::of(entry)).await
}

async fn send_to(broker: &Arc<p_age::net::Broker>, message: &EntryMessage) -> String {
    let mut c = open_service_on(broker);
    c.send(&message.encode().unwrap()).await;
    let answer = c.recv().await;
    assert_eq!(answer["entry"], message.hash().to_string(), "{answer}");
    c.expect_closed().await;
    match answer["type"].as_str().unwrap() {
        "kept" => "kept".to_owned(),
        "not-kept" => answer["reason"].as_str().unwrap().to_owned(),
        other => panic!("{other}"),
    }
}

/// The entry inside a `carried` message, read as a pledge reads it.
fn carried(message: &Value) -> ServiceEntry {
    assert_eq!((&message["type"], &message["namespace"]), (&json!("carried"), &json!("service-v1@procession")));
    let text = |m: &str| message[m].as_str().unwrap().to_owned();
    let sig = signature_from_base64(&text("doc_sig")).unwrap();
    ServiceEntry::from_parts(STANDARD.decode(text("doc")).unwrap(), sig, text("host_cert")).unwrap()
}

/// The results the log has for services' entries, and that each line has the hash and nothing else of the entry.
fn results(w: &World) -> Vec<String> {
    let entries = w.log.entries();
    entries.iter().filter(|e| e.entry.is_some()).map(|e| e.result.clone()).collect()
}

/// The broker again, over the same state directory, with `site` in place of its own.
fn restarted(w: &World, site: p_age::site::Site) -> p_age::testing::TestBroker {
    BrokerSetup::new(site, &w.broker_key, w.keys.dir.path())
        .certificates(w.ca(), &w.certs_dir)
        .clock(w.clock.clone())
        .timeouts(patient())
        .start()
}

async fn sign_in_on(w: &World, broker: &Arc<p_age::net::Broker>) -> (Client, Value) {
    let mut pledge = open_pledge_on(broker, BINDING).await;
    let standing = pledge.connect_as("jan", &w.jan_connection).await;
    (pledge, standing)
}

#[tokio::test]
async fn an_entry_is_carried_to_the_pledges_on_change_and_after_the_standing_before_what_waited() {
    let w = World::new();
    let e = Entries::new(&w);
    let mut jan = open_pledge(&w).await;
    jan.connect_as("jan", &w.jan_connection).await;
    let first = e.probe(&w, 0);
    assert_eq!(send(&w, &first).await, "kept");
    let got = carried(&jan.recv().await);
    assert_eq!(got, first, "byte for byte what the service signed");
    // What pledge does with it: verified to the site's SSH CA, which the broker does not know.
    let now = Timestamp::from_unix(w.clock.unix()).unwrap();
    got.verify(HostTrust::SshCa(&w.keys.public(&e.ssh_ca)), None, now).unwrap();

    // A later entry of the same service takes its place, and is carried as it comes.
    w.clock.advance(61);
    let second = e.probe(&w, 0);
    assert_eq!(send(&w, &second).await, "kept");
    assert_eq!(carried(&jan.recv().await), second);
    assert_eq!(results(&w), ["entry-kept", "entry-kept"]);

    // At a sign-in: the standing, the entries (one per service), then the requests that waited.
    jan.send_json(json!({"schema_version":1,"type":"delegation","cert":w.keys.cert_line(&w.agent)})).await;
    assert_eq!(jan.recv_type().await, "registered");
    let mut service = open_service(&w);
    service.send(&submit_line(&w.submit(1, 120))).await;
    assert_eq!(jan.recv_type().await, "submit");
    let mut again = open_pledge(&w).await;
    again.connect_as("jan", &w.jan_connection).await;
    assert_eq!(carried(&again.recv().await), second);
    assert_eq!(again.recv_type().await, "submit");
}

#[tokio::test]
async fn an_entry_of_another_key_than_the_site_files_or_of_no_host_or_not_signed_as_one_is_refused() {
    let w = World::new();
    let e = Entries::new(&w);
    let mut jan = open_pledge(&w).await;
    jan.connect_as("jan", &w.jan_connection).await;

    // Another machine under the host's name, whole and good in itself: its own key, certified by the site's SSH CA.
    let impostor = w.keys.key("impostor");
    let service = w.keys.certified("impostor-service", &impostor, "probe@a.example", VALID, &[]);
    let theirs = Entries { host_cert: host_cert(&w, &e.ssh_ca, &impostor, "a.example"), ssh_ca: e.ssh_ca.clone() };
    assert_eq!(send(&w, &theirs.probe_by(&w, &service)).await, "bad-entry");
    // A host the site file does not have.
    let mut stranger = e.probe(&w, 0);
    stranger.doc = String::from_utf8(stranger.doc).unwrap().replace("a.example", "b.example").into_bytes();
    assert_eq!(send(&w, &stranger).await, "bad-entry");
    // Not signed by the service: another service's key of the same host.
    let place = w.keys.certified("place", &w.host_key, "place@a.example", VALID, &[]);
    assert_eq!(send(&w, &e.of(&w, "probe", &place, 0)).await, "bad-entry");
    // A host certificate that does not name the host.
    let unnamed = Entries { host_cert: host_cert(&w, &e.ssh_ca, &w.host_key, "b.example"), ssh_ca: e.ssh_ca.clone() };
    assert_eq!(send(&w, &unnamed.probe(&w, 0)).await, "bad-entry");
    // The service's signature over its request is not one over an entry: the same bytes, the other namespace.
    let mut as_request = e.probe(&w, 0);
    let key = PathBuf::from(format!("{}-cert.pub", w.service.display()));
    as_request.doc_sig = raw_sign(&key, p_act::sign::Namespace::Request, &as_request.doc);
    assert_eq!(send(&w, &as_request).await, "bad-entry");
    // Well-formed as a message, and no entry at all.
    let mut nothing = EntryMessage::of(&e.probe(&w, 0));
    nothing.signed.doc = b"{}".to_vec();
    assert_eq!(send_to(&w.broker, &nothing).await, "bad-entry");

    assert_eq!(
        results(&w),
        [
            "entry-refused:host-certificate-key",
            "entry-refused:unknown-host",
            "entry-refused:signature",
            "entry-refused:host-certificate-name",
            "entry-refused:signature",
            "entry-refused:malformed",
        ]
    );
    expect_nothing(&mut jan).await;
    assert!(!w.keys.path(FILE_NAME).exists(), "nothing was kept");
    // A line of the log has the host, the name, the hash and the code.
    let log = w.log.entries();
    assert!(log.iter().all(|l| l.person.is_none() && l.request.is_none() && l.delegation.is_none()));
    assert_eq!((log[0].host.as_str(), log[0].service.as_str()), ("a.example", "probe"));
    assert_eq!(log[5].entry, Some(nothing.hash()));
}

impl Entries {
    fn probe_by(&self, w: &World, key: &Path) -> ServiceEntry {
        self.of(w, "probe", key, 0)
    }
}

#[tokio::test]
async fn an_older_entry_never_replaces_a_newer_one_and_one_ahead_of_the_clock_is_refused() {
    let w = World::new();
    let e = Entries::new(&w);
    assert_eq!(send(&w, &e.probe(&w, 61)).await, "at-ahead");
    let first = e.probe(&w, 60);
    assert_eq!(send(&w, &first).await, "kept", "the tolerated difference");
    w.clock.advance(300);
    for older in [-241, -240] {
        assert_eq!(send(&w, &e.probe(&w, older)).await, "not-later", "{older}");
    }
    assert_eq!(carried_at_sign_in(&w).await, std::slice::from_ref(&first));
    let newer = e.probe(&w, 0);
    assert_eq!(send(&w, &newer).await, "kept");
    // One more at once: each one kept is written and carried to every pledge.
    w.clock.advance(59);
    assert_eq!(send(&w, &e.probe(&w, 0)).await, "too-soon");
    w.clock.advance(1);
    assert_eq!(send(&w, &e.probe(&w, 0)).await, "kept");
    // Another service of the host is another place in the list.
    let place = w.keys.certified("place", &w.host_key, "place@a.example", VALID, &[]);
    assert_eq!(send(&w, &e.of(&w, "place", &place, -1000)).await, "kept");
}

async fn carried_at_sign_in(w: &World) -> Vec<ServiceEntry> {
    let (mut pledge, _) = sign_in_on(w, &w.broker).await;
    // What a sign-in is sent is queued before anything the pledge says is read: the answer to a withdrawal ends it.
    pledge.send_json(nobodys_withdrawal()).await;
    let mut entries = Vec::new();
    loop {
        let message = pledge.recv().await;
        if message["type"] == "withdrawn" {
            return entries;
        }
        entries.push(carried(&message));
    }
}

#[tokio::test]
async fn entries_survive_a_restart_and_a_host_that_left_the_site_file_or_has_another_key_has_none_after_the_next_read()
{
    let w = World::new();
    let e = Entries::new(&w);
    let entry = e.probe(&w, 0);
    assert_eq!(send(&w, &entry).await, "kept");
    let file = w.keys.path(FILE_NAME);
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o7777, 0o600);

    let again = restarted(&w, w.site.clone());
    let (mut pledge, _) = sign_in_on(&w, &again.broker).await;
    assert_eq!(carried(&pledge.recv().await), entry);
    // Held across the restart: an older one does not come after it.
    w.clock.advance(61);
    assert_eq!(send_to(&again.broker, &EntryMessage::of(&e.probe(&w, -61))).await, "not-later");

    let line = |k: &Path| w.keys.public(k).to_string();
    let other = w.keys.key("new-host-key");
    let person = PersonSpec::new("jan").keys(
        &line(&w.jan_confirmed),
        &line(&w.jan_automatic),
        &line(&w.jan_delegation),
        &line(&w.jan_connection),
    );
    let with = |hosts: &[(&str, &Path)]| {
        let site = SiteBuilder::new().person(person.clone());
        hosts.iter().fold(site, |s, (name, key)| s.host(name, &line(key))).build().unwrap()
    };
    let kept = std::fs::read(&file).unwrap();
    for (site, code) in [
        (with(&[("b.example", &w.host_key)]), "entry-dropped:unknown-host"),
        (with(&[("a.example", &other)]), "entry-dropped:host-certificate-key"),
    ] {
        std::fs::write(&file, &kept).unwrap();
        let started = restarted(&w, site);
        assert_eq!(started.log.entries().iter().map(|l| l.result.as_str()).collect::<Vec<_>>(), [code]);
        let (mut pledge, _) = sign_in_on(&w, &started.broker).await;
        expect_nothing(&mut pledge).await;
        assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"v":1,"entries":[]}"#, "gone from the file too");
    }
}

#[tokio::test]
async fn a_list_that_cannot_be_read_whole_is_refused_as_the_register_is() {
    let w = World::new();
    let e = Entries::new(&w);
    assert_eq!(send(&w, &e.probe(&w, 0)).await, "kept");
    let file = w.keys.path(FILE_NAME);
    let good = std::fs::read_to_string(&file).unwrap();
    let read = |text: &str| {
        std::fs::write(&file, text).unwrap();
        Services::read(&file, &w.site)
    };
    let row = good.strip_prefix(r#"{"v":1,"entries":["#).unwrap().strip_suffix("]}").unwrap().to_owned();
    for (what, text) in [
        ("empty", String::new()),
        ("not whole", good[..good.len() - 1].to_owned()),
        ("another version", good.replace("\"v\":1", "\"v\":2")),
        ("an unknown member", good.replace("\"v\":1", "\"v\":1,\"x\":1")),
        ("an entry that is none", good.replace("\"doc\":\"", "\"doc\":\"AAAA")),
        ("a service twice", format!(r#"{{"v":1,"entries":[{row},{row}]}}"#)),
    ] {
        assert!(matches!(read(&text), Err(StateError::Services { .. })), "{what}");
    }
    assert!(read(&good).is_ok());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    assert!(matches!(read(&good), Err(StateError::Perm(_))));
}

#[tokio::test]
async fn an_entry_that_cannot_be_stored_is_not_kept_and_not_carried() {
    let w = World::new();
    let e = Entries::new(&w);
    let mut jan = open_pledge(&w).await;
    jan.connect_as("jan", &w.jan_connection).await;
    let dir = w.keys.dir.path();
    let entry = e.probe(&w, 0);
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    // As root the lock proves nothing.
    let locked = std::fs::File::create(w.keys.path("trial")).is_err();
    let answer = send(&w, &entry).await;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    if !locked {
        return;
    }
    assert_eq!(answer, "unavailable");
    expect_nothing(&mut jan).await;
    assert_eq!(results(&w), ["entry-refused:not-stored"]);
    // And it left no trace: the same entry is taken once it can be stored.
    assert_eq!(send(&w, &entry).await, "kept");
    assert_eq!(carried(&jan.recv().await), entry);
}

#[tokio::test]
async fn one_host_has_a_bounded_part_of_the_list_and_signature_work_for_entries_is_bounded_as_for_requests() {
    let w = World::new();
    let e = Entries::new(&w);
    let name = |n: usize| format!("s{n}");
    let keys: Vec<PathBuf> = (0..=MAX_PER_HOST)
        .map(|n| w.keys.certified(&name(n), &w.host_key, &format!("{}@a.example", name(n)), VALID, &[]))
        .collect();
    for (n, key) in keys.iter().enumerate() {
        let want = if n < MAX_PER_HOST { "kept" } else { "list-full" };
        assert_eq!(send(&w, &e.of(&w, &name(n), key, 0)).await, want, "{n}");
    }
    w.clock.advance(61);
    assert_eq!(send(&w, &e.of(&w, &name(0), &keys[0], 0)).await, "kept", "one that is in it is renewed");

    // Eight checks stand at the gate, so the ninth finds no place and is the one answered while they stand.
    let (checks, gate) = gated();
    let held = World::with_crypto(Settings::default(), patient(), checks);
    let e = Entries::new(&held);
    let message = EntryMessage::of(&e.probe(&held, 0));
    let mut answers = tokio::task::JoinSet::new();
    for _ in 0..9 {
        let (broker, message) = (Arc::clone(&held.broker), message.clone());
        answers.spawn(async move { send_to(&broker, &message).await });
    }
    let first = guarded("an answer while eight checks stand", answers.join_next()).await;
    assert_eq!(first.unwrap().unwrap(), "busy");
    gate.open();
    let others = guarded("the eight answers", answers.join_all()).await;
    assert!(others.len() == 8 && others.iter().all(|a| a != "busy"), "{others:?}");
}

#[tokio::test]
async fn a_pledge_without_a_standing_is_carried_nothing() {
    let w = World::without_directory();
    let e = Entries::new(&w);
    let mut jan = open_pledge(&w).await;
    jan.sign_in("jan", &w.jan_connection).await;
    assert_eq!((jan.recv_type().await.as_str(), jan.recv_type().await.as_str()), ("ready", "not-ready"));
    assert_eq!(send(&w, &e.probe(&w, 0)).await, "kept");
    expect_nothing(&mut jan).await;
}

#[tokio::test]
async fn a_services_connection_for_an_entry_is_one_message_and_a_message_that_breaks_its_form_is_malformed() {
    let w = World::new();
    let e = Entries::new(&w);
    let line = EntryMessage::of(&e.probe(&w, 0)).encode().unwrap();
    // A second message on the connection is not read.
    let mut c = open_service(&w);
    c.send(&[line.as_slice(), &submit_line(&w.submit(1, 120))].concat()).await;
    assert_eq!(c.recv_type().await, "kept");
    c.expect_closed().await;
    // Nor is an entry one in the middle of a request's connection.
    let text = String::from_utf8(line).unwrap();
    for bad in [text.replace("\"host_cert\"", "\"cert\""), text.replace("\"doc\":\"", "\"doc\":\"!")] {
        let mut c = open_service(&w);
        c.send(bad.as_bytes()).await;
        assert_eq!(c.recv().await["error"], "malformed-line");
        c.expect_closed().await;
    }
}

#[tokio::test]
async fn the_standing_names_the_pinned_client_release() {
    let w = World::new();
    let sha = format!("sha256:{}", "ab".repeat(32));
    let started = BrokerSetup::new(w.site.clone(), &w.broker_key, w.keys.dir.path())
        .certificates(w.ca(), &w.certs_dir)
        .client_release(p_act::broker::ClientRelease::new("release-1.2.0", &sha).unwrap())
        .timeouts(patient())
        .start();
    let (_, standing) = sign_in_on(&w, &started.broker).await;
    assert_eq!(standing["client_release"], json!({"tag": "release-1.2.0", "sha256": sha}));
    let (_, standing) = sign_in_on(&w, &w.broker).await;
    assert!(standing.get("client_release").is_none(), "{standing}");
}

#[tokio::test]
async fn page_status_lists_the_services_with_host_name_and_time() {
    let w = World::new();
    let e = Entries::new(&w);
    let entry = e.probe(&w, 0);
    assert_eq!(send(&w, &entry).await, "kept");
    let config = config_file(&w);
    let _socket = serve_admin(&w);
    let (_, out, _) = page(&config, &["status"]).await;
    let want = format!("services listed: 1\n  a.example probe {}\n", entry.at);
    assert!(out.contains(&want), "{out}");
}
