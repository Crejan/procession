//! The onboarding examples of `contrib`, read with pledge's own reader, and the worked examples of
//! `doc/approval-formats.md`, sections 10 to 13. The code and the keys are test values.

mod common;

use std::path::Path;
use std::process::Command;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::sign::{PublicKey, Signer};
use p_act::{DocumentHash, ServiceEntry, Timestamp};
use p_ledge::enrolment::{Enrolment, Keys};
use p_ledge::setup_code::{SetupCode, Tagged};
use p_ledge::site_bundle::SiteBundle;
use p_ledge::strict::FormatError;
use ring::hmac;

const BUNDLE: &[u8] = include_bytes!("../contrib/jan-home.pledge");
const REQUEST: &[u8] = include_bytes!("../contrib/jan-home.enrolment");
const ENTRY: &[u8] = include_bytes!("../contrib/service-entry.json");

// The worked examples' values, as the document writes them.
const CODE: &str = "TEST-CODE-ONLY-2345";
const CODE_KEY: &str = "992531386473578d6f9d";
struct Worked {
    file: &'static [u8],
    kind: Tagged,
    label: &'static str,
    length: usize,
    sha256: &'static str,
    tag: &'static str,
}

const WORKED: [Worked; 2] = [
    Worked {
        file: BUNDLE,
        kind: Tagged::PledgeSetup,
        label: "pledge-setup-v1@procession",
        length: 1075,
        sha256: "58a6c263d5ae6045153e8757e4227cd0d488db7392566ed82ce02010b9a5cfb9",
        tag: "1ce84eab11fafcd52d948202ef82479f039dc32e350ed537aae6bf6001445df3",
    },
    Worked {
        file: REQUEST,
        kind: Tagged::Enrolment,
        label: "enrolment-v1@procession",
        length: 685,
        sha256: "a04ce122fa2ce0c0983d2a90d774430b6b88722d1e0606b9996ce5f7b76ca29a",
        tag: "4f4aa98bf1e696e99e17032b6491e62a6f88f120a537b0ad518f0d717ad14a3e",
    },
];

fn code() -> SetupCode {
    SetupCode::parse(CODE).expect("the example code")
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex")).collect()
}

/// A member of an envelope, decoded.
fn member(file: &[u8], name: &str) -> Vec<u8> {
    let envelope: serde_json::Value = serde_json::from_slice(file).expect("JSON");
    STANDARD.decode(envelope[name].as_str().expect("a string")).expect("base64")
}

fn with_mac(file: &[u8], mac: &[u8]) -> Vec<u8> {
    let mut envelope: serde_json::Value = serde_json::from_slice(file).expect("JSON");
    envelope["mac"] = STANDARD.encode(mac).into();
    serde_json::to_vec(&envelope).expect("JSON")
}

#[test]
fn the_examples_are_read_and_answer_each_other() {
    let bundle = SiteBundle::open(BUNDLE, &code()).expect("the bundle");
    let content = bundle.content();
    assert_eq!((content.site.as_str(), content.person.as_str()), ("home", "jan"));
    assert_eq!(content.broker.name(), "page.example");
    assert_eq!((content.release.tag.as_str(), content.vpn.as_deref()), ("v0.2.0-mac", None));

    let request = Enrolment::open(REQUEST, &code()).expect("the request: its tag and its signature");
    assert_eq!(
        (&request.site, &request.person, &request.invite, request.bundle),
        (&content.site, &content.person, &content.invite, bundle.hash())
    );

    let entry = ServiceEntry::parse_unverified(ENTRY).expect("the entry");
    assert_eq!(entry.service.principal(), "player@player.example");
    assert_eq!(entry.url, "https://player.home.example:8444/mcp");
    // The signature carries the service's certificate, issued by the host key that the host's certificate certifies.
    assert_eq!(entry.service_cert.principals, ["player@player.example"]);
    assert_eq!(entry.service_cert.issuer, entry.host_key.fingerprint());
    assert!(entry.host_cert.principals.contains(&entry.service.host));
}

#[test]
fn the_tags_are_the_documented_ones() {
    for Worked { file, kind, label, length, sha256, tag } in WORKED {
        let doc = member(file, "doc");
        assert_eq!((doc.len(), DocumentHash::of(&doc).to_string()), (length, format!("sha256:{sha256}")), "{label}");
        assert_eq!(member(file, "mac"), unhex(tag), "{label}: the tag in the file");
        assert_eq!(code().tag(kind, &doc), unhex(tag), "{label}: the tag pledge computes");
        let key = hmac::Key::new(hmac::HMAC_SHA256, &unhex(CODE_KEY));
        let by_hand = hmac::sign(&key, &[label.as_bytes(), &[0], &doc].concat());
        assert_eq!(by_hand.as_ref(), unhex(tag), "{label}: the tag under the documented key and label");
    }
}

#[test]
fn a_tag_holds_under_its_own_code_and_for_its_own_kind_only() {
    let other = SetupCode::parse("TEST-CODE-ONLY-2346").expect("a code");
    assert!(matches!(SiteBundle::open(BUNDLE, &other), Err(FormatError::Tag)));
    assert!(matches!(Enrolment::open(REQUEST, &other), Err(FormatError::Tag)));
    let as_request = with_mac(BUNDLE, &code().tag(Tagged::Enrolment, &member(BUNDLE, "doc")));
    assert!(matches!(SiteBundle::open(&as_request, &code()), Err(FormatError::Tag)));
    let as_bundle = with_mac(REQUEST, &code().tag(Tagged::PledgeSetup, &member(REQUEST, "doc")));
    assert!(matches!(Enrolment::open(&as_bundle, &code()), Err(FormatError::Tag)));
}

#[test]
fn a_typed_code_is_normalized_and_nothing_else_is_mapped() {
    let expected = code().tag(Tagged::PledgeSetup, b"x");
    for typed in ["testcodeonly2345", " Test-code ONLY-2345 ", "TEST CODE ONLY 2345"] {
        let tag = SetupCode::parse(typed).expect(typed).tag(Tagged::PledgeSetup, b"x");
        assert_eq!(tag, expected, "{typed}");
    }
    // 0, 1 and 8 are not O, I and B; U+0131 is not I and U+017F is not S; one too few, one too many, nothing.
    for typed in [
        "TEST-C0DE-ONLY-2345",
        "TEST-CODE-1NLY-2345",
        "TEST-CODE-ONLY-2348",
        "TEST-CODE-ONLY-234\u{131}",
        "TE\u{17f}T-CODE-ONLY-2345",
        "TEST-CODE-ONLY-234",
        "TEST-CODE-ONLY-23456",
        "TEST_CODE_ONLY_2345",
        "",
    ] {
        assert!(matches!(SetupCode::parse(typed), Err(FormatError::Code)), "{typed:?}");
    }
}

#[test]
fn a_site_name_keeps_to_the_grammar_shared_with_the_site_project() {
    let doc = String::from_utf8(member(BUNDLE, "doc")).expect("UTF-8");
    let long = "a".repeat(32);
    let longer = "a".repeat(33);
    for (site, taken) in [
        ("a", true),
        ("a-1", true),
        (long.as_str(), true),
        (longer.as_str(), false),
        ("home-", false),
        ("-", false),
        ("1a", false),
        ("Home", false),
        ("", false),
    ] {
        let doc = doc.replacen(r#""site":"home""#, &format!(r#""site":"{site}""#), 1);
        let mac = code().tag(Tagged::PledgeSetup, doc.as_bytes());
        let envelope = serde_json::json!({"doc": STANDARD.encode(&doc), "mac": STANDARD.encode(mac)});
        let opened = SiteBundle::open(envelope.to_string().as_bytes(), &code());
        assert_eq!(opened.is_ok(), taken, "{site}");
        assert!(taken || matches!(opened, Err(FormatError::Wrong { member: "site", .. })), "{site}");
    }
}

fn keygen(dir: &Path, name: &str) -> PublicKey {
    let file = dir.join(name);
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "", "-f"])
        .arg(&file)
        .status()
        .expect("ssh-keygen");
    assert!(status.success());
    PublicKey::read(&file.with_extension("pub")).expect("a public key")
}

#[test]
fn a_request_pledge_writes_is_read_and_only_the_connection_key_can_sign_it() {
    let dir = common::Dir::new("enrolment");
    let dir = dir.join("");
    let bundle = SiteBundle::open(BUNDLE, &code()).expect("the bundle");
    let keys = Keys {
        confirmed: keygen(&dir, "confirmed"),
        automatic: keygen(&dir, "automatic"),
        delegation: keygen(&dir, "delegation"),
        connection: keygen(&dir, "connection"),
    };
    let at = Timestamp::from_unix(1_796_000_000).expect("a time");
    let file = Enrolment::write(&bundle, &code(), &keys, at, &Signer::plain(dir.join("connection"))).expect("written");
    let request = Enrolment::open(&file, &code()).expect("read");
    assert_eq!((&request.keys, request.bundle, request.at), (&keys, bundle.hash(), at));
    let by_another = Enrolment::write(&bundle, &code(), &keys, at, &Signer::plain(dir.join("confirmed")));
    assert!(matches!(by_another, Err(FormatError::Signature(_))), "{by_another:?}");
    let twice = Keys { automatic: keys.confirmed.clone(), ..keys };
    let twice = Enrolment::write(&bundle, &code(), &twice, at, &Signer::plain(dir.join("connection")));
    assert!(matches!(twice, Err(FormatError::Wrong { member: "keys", .. })), "{twice:?}");
}
