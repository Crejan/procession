//! The onboarding examples of `contrib`, read with pledge's own reader, and the worked examples of
//! `doc/approval-formats.md`, sections 10 to 13. The code and the keys are test values.

mod common;

use std::path::Path;
use std::process::Command;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::sign::{PublicKey, Signer, sign_enrolment, signature_to_base64};
use p_act::{DocumentHash, HostTrust, ServiceEntry, Timestamp};
use p_ledge::enrolment::{Enrolment, Keys};
use p_ledge::setup_code::{SetupCode, Tagged};
use p_ledge::site_bundle::SiteBundle;
use p_ledge::strict::FormatError;
use p_ledge::vpn::VpnRequest;
use ring::hmac;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};

const BUNDLE: &[u8] = include_bytes!("../contrib/kim-harbor.pledge");
const REQUEST: &[u8] = include_bytes!("../contrib/kim-harbor.enrolment");
const VPN_BUNDLE: &[u8] = include_bytes!("../contrib/eva-lab.pledge");
const VPN_REQUEST: &[u8] = include_bytes!("../contrib/eva-lab.enrolment");
const BACKUP_BUNDLE: &[u8] = include_bytes!("../contrib/noa-lab.pledge");
const BACKUP_REQUEST: &[u8] = include_bytes!("../contrib/noa-lab.enrolment");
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

const WORKED: [Worked; 6] = [
    Worked {
        file: BUNDLE,
        kind: Tagged::PledgeSetup,
        label: "pledge-setup-v1@procession",
        length: 1085,
        sha256: "88b89deb0455735bb8736b1ce461c5a7f0a84f987a7eb5e378c77936ab85a59f",
        tag: "036dea3b10b65eae6c12ecb288e23e5136ff4b6e22a0e98a014c9eb54dc236b9",
    },
    Worked {
        file: REQUEST,
        kind: Tagged::Enrolment,
        label: "enrolment-v1@procession",
        length: 687,
        sha256: "309c15847678d81ebf34bbdaeb09273878407308972510fca50d86a4eb2f1817",
        tag: "6c9858d96cc7ea3fac62ddd07dc46e7dbd46ebd96ab23925c727b4fe1dac443c",
    },
    Worked {
        file: VPN_BUNDLE,
        kind: Tagged::PledgeSetup,
        label: "pledge-setup-v1@procession",
        length: 1805,
        sha256: "a4c86bfa0bad11ab8c0a00421bc94172738a3542dae3591209e5757e7d6babe9",
        tag: "ec09b146dc4536c2a2832b5c1947e7805bdd657177523b45e887c95c07942f84",
    },
    Worked {
        file: VPN_REQUEST,
        kind: Tagged::Enrolment,
        label: "enrolment-v1@procession",
        length: 973,
        sha256: "f8d2245589afb444221149db67307d40b42a5ae8f28e60d32c743659a4cc197c",
        tag: "c597ce784bde6e8ffc58dad9d1b52d2992538e668d017840e384369dd5d0ff8b",
    },
    Worked {
        file: BACKUP_BUNDLE,
        kind: Tagged::PledgeSetup,
        label: "pledge-setup-v1@procession",
        length: 2033,
        sha256: "448e8160400fc526e795a730bebad73121267a7932cb2affe03e94c33dd17195",
        tag: "0de6f2b2796f8447745f4a5264c8877828c4499b2b12b17ebe3c38faef6db12c",
    },
    Worked {
        file: BACKUP_REQUEST,
        kind: Tagged::Enrolment,
        label: "enrolment-v1@procession",
        length: 1149,
        sha256: "a3524254e7a52394313dd737a07ea928e0add33ea7aa585d3fd0946921719ea4",
        tag: "b81017f761c0e75d87cbdb0fedfa1043bf2ce64c738ad9579fbfe358c9c7e707",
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
    assert_eq!((content.site.as_str(), content.person.as_str()), ("harbor", "kim"));
    assert_eq!(content.broker.name(), "page.example");
    assert_eq!((content.release.tag.as_str(), content.vpn.as_ref()), ("release-2026-12-01", None));

    let request = Enrolment::open(REQUEST, &code()).expect("the request: its tag and its signature");
    assert_eq!(
        (&request.site, &request.person, &request.invite, request.bundle),
        (&content.site, &content.person, &content.invite, bundle.hash())
    );

    let entry = ServiceEntry::parse_unverified(ENTRY).expect("the entry");
    assert_eq!(entry.service.principal(), "player@player.example");
    assert_eq!(entry.url, "https://player.harbor.example:8444/mcp");
    // The signature carries the service's certificate, issued by the host key that the host's certificate certifies.
    assert_eq!(entry.service_cert.principals, ["player@player.example"]);
    assert_eq!(entry.service_cert.issuer, entry.host_key.fingerprint());
    assert!(entry.host_cert.principals.contains(&entry.service.host));
    entry.verify(HostTrust::SshCa(&content.ssh_ca), None, entry.at).expect("good, under the bundle's SSH CA");
}

#[test]
fn the_example_with_a_backup_is_read_as_it_is_documented() {
    let content = SiteBundle::open(BACKUP_BUNDLE, &code()).expect("the bundle").content().clone();
    let backup = content.backup.expect("a backup");
    assert_eq!(
        (content.person.as_str(), backup.host.as_str(), backup.port, backup.user.as_str(), backup.path.as_str()),
        ("noa", "backup.lab.example", 22, "mac-noa", "restic/noa")
    );
    assert_eq!((backup.fresh_within_hours, backup.stale_after_hours), (72, 336));
    // The document of section 11 gives the member as the file holds it.
    let doc = String::from_utf8(member(BACKUP_BUNDLE, "doc")).expect("UTF-8");
    let written = include_str!("../../../doc/approval-formats.md");
    let given = written.lines().find(|line| line.starts_with("{\"host\":")).expect("the member in the document");
    assert!(doc.ends_with(&format!("\"backup\":{given}}}")), "{given}");
}

#[test]
fn the_example_request_with_a_backup_key_answers_its_bundle_and_a_reader_takes_no_other_kind_of_backup_key() {
    let bundle = SiteBundle::open(BACKUP_BUNDLE, &code()).expect("the bundle");
    let request = Enrolment::open(BACKUP_REQUEST, &code()).expect("the request");
    assert!(request.backup_key.is_some() && request.answers(&bundle));
    assert!(!Enrolment { backup_key: None, ..request.clone() }.answers(&bundle));

    // Tagged anew under the code: the member is refused before the signature is looked at.
    let doc: serde_json::Value = serde_json::from_slice(&member(BACKUP_REQUEST, "doc")).expect("the document");
    let vpn_key = {
        let der = STANDARD.decode(doc["vpn_request"].as_str().expect("a request")).expect("base64");
        // The one uncompressed point of the request, which is its key.
        let at = der.windows(3).position(|w| w == [0x03, 0x42, 0x00]).expect("a bit string") + 3;
        let mut blob = Vec::new();
        for part in [&b"ecdsa-sha2-nistp256"[..], b"nistp256", &der[at..at + 65]] {
            blob.extend_from_slice(&u32::try_from(part.len()).expect("short").to_be_bytes());
            blob.extend_from_slice(part);
        }
        format!("ecdsa-sha2-nistp256 {}", STANDARD.encode(blob))
    };
    for (what, value) in [
        ("Ed25519", doc["keys"]["automatic"].clone()),
        ("one of the four", doc["keys"]["confirmed"].clone()),
        ("the VPN key", vpn_key.into()),
        ("a comment", format!("{} preserve", doc["backup_key"].as_str().expect("a key")).into()),
        ("null", serde_json::Value::Null),
    ] {
        let mut changed = doc.clone();
        changed["backup_key"] = value;
        let changed = changed.to_string();
        let mut envelope: serde_json::Value = serde_json::from_slice(BACKUP_REQUEST).expect("JSON");
        envelope["doc"] = STANDARD.encode(&changed).into();
        envelope["mac"] = STANDARD.encode(code().tag(Tagged::Enrolment, changed.as_bytes())).into();
        let refused = Enrolment::open(&serde_json::to_vec(&envelope).expect("JSON"), &code());
        assert!(matches!(refused, Err(FormatError::Wrong { member: "backup_key", .. })), "{what}: {refused:?}");
    }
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
        ("harbor-", false),
        ("-", false),
        ("1a", false),
        ("Harbor", false),
        ("", false),
    ] {
        let doc = doc.replacen(r#""site":"harbor""#, &format!(r#""site":"{site}""#), 1);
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
    let file = Enrolment::write(&bundle, &code(), &keys, None, None, at, &Signer::plain(dir.join("connection")))
        .expect("written");
    let request = Enrolment::open(&file, &code()).expect("read");
    assert_eq!((&request.keys, request.bundle, request.at), (&keys, bundle.hash(), at));
    let by_another = Enrolment::write(&bundle, &code(), &keys, None, None, at, &Signer::plain(dir.join("confirmed")));
    assert!(matches!(by_another, Err(FormatError::Signature(_))), "{by_another:?}");
    let twice = Keys { automatic: keys.confirmed.clone(), ..keys };
    let twice = Enrolment::write(&bundle, &code(), &twice, None, None, at, &Signer::plain(dir.join("connection")));
    assert!(matches!(twice, Err(FormatError::Wrong { member: "keys", .. })), "{twice:?}");
}

fn sealed(doc: &serde_json::Value) -> Vec<u8> {
    let doc = doc.to_string();
    let mac = code().tag(Tagged::PledgeSetup, doc.as_bytes());
    serde_json::json!({"doc": STANDARD.encode(&doc), "mac": STANDARD.encode(mac)}).to_string().into_bytes()
}

fn vpn_doc() -> serde_json::Value {
    serde_json::from_slice(&member(VPN_BUNDLE, "doc")).expect("the document")
}

#[test]
fn the_examples_with_a_vpn_are_read_and_answer_each_other_only() {
    let bundle = SiteBundle::open(VPN_BUNDLE, &code()).expect("the bundle");
    let vpn = bundle.content().vpn.as_ref().expect("the VPN");
    assert_eq!((vpn.server.as_str(), vpn.remote_id.as_str()), ("vpn.lab.example", "gate.lab.example"));
    let request = Enrolment::open(VPN_REQUEST, &code()).expect("the request");
    assert!(request.vpn_request.is_some() && request.answers(&bundle));
    let without = SiteBundle::open(BUNDLE, &code()).expect("the bundle without a VPN");
    assert!(!request.answers(&without));
    assert!(Enrolment::open(REQUEST, &code()).expect("the request without one").answers(&without));
    // The same request answers no bundle that differs from its own in the VPN alone.
    let same_but_vpn = Enrolment { vpn_request: None, ..request };
    assert!(!same_but_vpn.answers(&bundle));
}

#[test]
fn a_vpn_authority_is_a_ca_of_its_own() {
    let pem = vpn_doc()["vpn"]["client_ca"].as_str().expect("PEM").to_owned();
    let der = STANDARD.decode(pem.lines().filter(|l| !l.starts_with('-')).collect::<String>()).expect("DER");
    let as_pem =
        |der: &[u8]| format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", STANDARD.encode(der));
    let patched = |from: &[u8], to: &[u8]| {
        let at = der.windows(from.len()).position(|w| w == from).expect("the bytes to change");
        let mut der = der.clone();
        der[at..at + from.len()].copy_from_slice(to);
        as_pem(&der)
    };
    let point = der.windows(4).position(|w| w == [0x03, 0x42, 0x00, 0x04]).map(|at| &der[at + 3..at + 68]);
    let line = p256_line(point.expect("the key's point"));
    assert!(SiteBundle::open(&sealed(&vpn_doc()), &code()).is_ok(), "the document itself");
    let root = vpn_doc()["tls_root"].clone();
    for (what, member, value) in [
        (
            "basic constraints that say no CA",
            "client_ca",
            patched(&[0x01, 0x01, 0xff, 0x02], &[0x01, 0x01, 0x00, 0x02]),
        ),
        ("no basic constraints", "client_ca", patched(&[0x55, 0x1d, 0x13], &[0x55, 0x1d, 0x12])),
        ("the TLS root", "client_ca", root.as_str().expect("PEM").to_owned()),
        ("two certificates", "client_ca", pem.repeat(2)),
        ("no certificate", "client_ca", "x".into()),
        ("a certificate cut short", "client_ca", as_pem(&der[..der.len() / 2])),
        ("an address", "server", "192.0.2.1".into()),
        ("a name with a port", "server", "vpn.lab.example:500".into()),
        ("no DNS name", "remote_id", "kim@example".into()),
        ("no DNS name", "domain", "eva@vpn.lab.example".into()),
        ("an address", "domain", "192.0.2.1".into()),
        ("plain http", "signer", "http://signer.lab.example".into()),
        ("no scheme", "signer", "signer.lab.example:9000".into()),
        ("a path", "signer", "https://signer.lab.example/".into()),
        ("credentials", "signer", "https://eva@signer.lab.example".into()),
        ("an address", "signer", "https://192.0.2.1:9000".into()),
        ("port 0", "signer", "https://signer.lab.example:0".into()),
        ("no port after the colon", "signer", "https://signer.lab.example:".into()),
        ("a signed port", "signer", "https://signer.lab.example:+9000".into()),
    ] {
        let mut doc = vpn_doc();
        doc["vpn"][member] = value.into();
        let opened = SiteBundle::open(&sealed(&doc), &code());
        assert!(matches!(opened, Err(FormatError::Wrong { member: m, .. }) if m == member), "{what}: {opened:?}");
    }
    for anchor in ["approvals_ca", "ssh_ca"] {
        let mut doc = vpn_doc();
        doc[anchor] = line.clone().into();
        let opened = SiteBundle::open(&sealed(&doc), &code());
        assert!(matches!(opened, Err(FormatError::Wrong { member: "client_ca", .. })), "{anchor}: {opened:?}");
    }
    let mut doc = vpn_doc();
    doc["vpn"]["signer"] = "https://signer.lab.example".into();
    assert!(SiteBundle::open(&sealed(&doc), &code()).is_ok(), "a signer without a port");
    for missing in ["domain", "signer"] {
        let mut doc = vpn_doc();
        doc["vpn"].as_object_mut().expect("an object").remove(missing);
        let opened = SiteBundle::open(&sealed(&doc), &code());
        assert!(matches!(opened, Err(FormatError::Missing(m)) if m == missing), "{opened:?}");
    }
    let mut doc = vpn_doc();
    doc["vpn"]["key"] = "x".into();
    assert!(matches!(SiteBundle::open(&sealed(&doc), &code()), Err(FormatError::Unknown(_))));
}

fn p256_line(point: &[u8]) -> String {
    let mut blob = Vec::new();
    for part in [&b"ecdsa-sha2-nistp256"[..], b"nistp256", point] {
        blob.extend_from_slice(&u32::try_from(part.len()).expect("a length").to_be_bytes());
        blob.extend_from_slice(part);
    }
    format!("ecdsa-sha2-nistp256 {}", STANDARD.encode(blob))
}

fn p256() -> EcdsaKeyPair {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).expect("a key");
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng).expect("the key")
}

fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let content = parts.concat();
    let length = match u8::try_from(content.len()) {
        Ok(short @ 0..=0x7f) => vec![short],
        Ok(long) => vec![0x81, long],
        Err(_) => [&[0x82][..], &u16::try_from(content.len()).expect("a length").to_be_bytes()].concat(),
    };
    [&[tag][..], &length, &content].concat()
}

/// What a signing request is made of; [`csr`] signs it.
struct Parts {
    name: Vec<u8>,
    curve: u8,
    attributes: Vec<u8>,
    version: u8,
}

fn name(tag: u8, text: &str) -> Vec<u8> {
    der(0x31, &[&der(0x30, &[&[0x06, 0x03, 0x55, 0x04, 0x03], &der(tag, &[text.as_bytes()])])])
}

fn good() -> Parts {
    Parts { name: name(0x0c, "eva"), curve: 7, attributes: Vec::new(), version: 0 }
}

fn csr(parts: &Parts, key: &EcdsaKeyPair, signer: &EcdsaKeyPair) -> Vec<u8> {
    let algorithm = [
        &[0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01][..],
        &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, parts.curve],
    ]
    .concat();
    let spki = der(0x30, &[&algorithm, &der(0x03, &[&[0], key.public_key().as_ref()])]);
    let info =
        der(0x30, &[&[0x02, 0x01, parts.version], &der(0x30, &[&parts.name]), &spki, &der(0xa0, &[&parts.attributes])]);
    let signature = signer.sign(&SystemRandom::new(), &info).expect("signed");
    let with_sha256 = [0x30, 0x0a, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
    der(0x30, &[&info, &with_sha256, &der(0x03, &[&[0], signature.as_ref()])])
}

#[test]
fn a_signing_request_has_one_form_and_is_signed_by_its_own_key() {
    let (key, other) = (p256(), p256());
    let taken = |der: Vec<u8>| VpnRequest::read(der, "eva").is_ok();
    let made = csr(&good(), &key, &key);
    assert!(taken(made.clone()), "the one form");
    assert!(VpnRequest::read(made.clone(), "kim").is_err(), "another person");
    for (what, parts) in [
        ("another name", Parts { name: name(0x0c, "kim"), ..good() }),
        ("a printable string", Parts { name: name(0x13, "eva"), ..good() }),
        ("no name", Parts { name: Vec::new(), ..good() }),
        ("a second name", Parts { name: name(0x0c, "eva").repeat(2), ..good() }),
        ("an attribute", Parts { attributes: der(0x30, &[&[0x06, 0x01, 0x2a]]), ..good() }),
        ("another curve", Parts { curve: 6, ..good() }),
        ("another version", Parts { version: 1, ..good() }),
    ] {
        assert!(!taken(csr(&parts, &key, &key)), "{what}");
    }
    assert!(!taken(csr(&good(), &key, &other)), "signed by another key");
    assert!(!taken([&made[..], &[0]].concat()), "a byte after it");
    assert!(!taken(made[..made.len() - 1].to_vec()), "a byte short");
    let long = Parts { name: name(0x0c, &"e".repeat(1024)), ..good() };
    assert!(VpnRequest::read(csr(&long, &key, &key), &"e".repeat(1024)).is_err(), "too long");
    // A length that could be shorter, at the outermost element.
    assert_eq!(made[1], 0x81);
    assert!(!taken([&[0x30, 0x82, 0x00, made[2]], &made[3..]].concat()), "a length not in its shortest form");
}

#[test]
fn the_vpns_key_is_none_of_the_four_and_pledge_writes_no_request_without_it() {
    let dir = common::Dir::new("vpn-request");
    let dir = dir.join("");
    let connection = keygen(&dir, "connection");
    let key = p256();
    let request = |confirmed: String| {
        let doc = serde_json::json!({
            "v": 1, "type": "enrolment", "site": "lab", "person": "eva",
            "invite": vpn_doc()["invite"], "bundle": DocumentHash::of(b"x").to_string(), "at": "2026-11-30T11:00:00Z",
            "keys": {
                "confirmed": confirmed, "automatic": keygen(&dir, "automatic").to_string(),
                "delegation": keygen(&dir, "delegation").to_string(), "connection": connection.to_string(),
            },
            "vpn_request": STANDARD.encode(csr(&good(), &key, &key)),
        })
        .to_string();
        ["automatic", "delegation"].iter().for_each(|name| {
            std::fs::remove_file(dir.join(name)).expect("removed");
            std::fs::remove_file(dir.join(format!("{name}.pub"))).expect("removed");
        });
        let sig = sign_enrolment(&Signer::plain(dir.join("connection")), doc.as_bytes()).expect("signed");
        serde_json::json!({
            "doc": STANDARD.encode(&doc), "doc_sig": signature_to_base64(&sig),
            "mac": STANDARD.encode(code().tag(Tagged::Enrolment, doc.as_bytes())),
        })
        .to_string()
    };
    let own = request(p256_line(p256().public_key().as_ref()));
    assert!(Enrolment::open(own.as_bytes(), &code()).is_ok(), "a key of its own");
    let same = Enrolment::open(request(p256_line(key.public_key().as_ref())).as_bytes(), &code());
    assert!(matches!(same, Err(FormatError::Wrong { member: "vpn_request", .. })), "{same:?}");

    let bundle = SiteBundle::open(VPN_BUNDLE, &code()).expect("the bundle");
    let keys = Enrolment::open(VPN_REQUEST, &code()).expect("the request").keys;
    let at = Timestamp::from_unix(1_796_000_000).expect("a time");
    let written = Enrolment::write(&bundle, &code(), &keys, None, None, at, &Signer::plain(dir.join("connection")));
    assert!(matches!(written, Err(FormatError::Missing("vpn_request"))), "{written:?}");
}
