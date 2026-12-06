//! The VPN certificate's examples of `contrib`, read with pledge's own reader
//! (`doc/approval-formats.md`, section 14). The keys are test values.

use std::fs;
use std::path::PathBuf;

use p_act::Timestamp;
use p_act::limits::CLOCK_TOLERANCE_SECONDS;
use p_ledge::enrolment::Enrolment;
use p_ledge::setup_code::SetupCode;
use p_ledge::site_bundle::SiteBundle;
use p_ledge::vpn::Vpn;
use p_ledge::vpn_certificate::{Held, Identity, POINT_BYTES, Refused, VpnCertificate, Which};

/// The time the examples are judged at (`contrib/README.md`).
const NOW: &str = "2026-12-10T00:00:00Z";

fn contrib(name: &str) -> Vec<u8> {
    fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("contrib").join(name)).expect(name)
}

fn time(text: &str) -> Timestamp {
    text.parse().expect("a time")
}

/// What pledge holds once eva is set up for lab: the bundle's VPN and the key of the request that answered it.
struct World {
    vpn: Vpn,
    key: [u8; POINT_BYTES],
}

impl World {
    fn new() -> Self {
        let code = SetupCode::parse("TEST-CODE-ONLY-2345").expect("the example code");
        let bundle = SiteBundle::open(&contrib("eva-lab.pledge"), &code).expect("the bundle");
        let request = Enrolment::open(&contrib("eva-lab.enrolment"), &code).expect("the request");
        let vpn = bundle.content().vpn.clone().expect("the VPN");
        Self { vpn, key: *request.vpn_request.expect("a signing request").point() }
    }

    fn held(&self) -> Held<'_> {
        Held { person: "eva", vpn: &self.vpn, key: &self.key, start: None }
    }

    fn open(&self, name: &str) -> Result<VpnCertificate, Refused> {
        VpnCertificate::open(&contrib(name), "lab", &self.held(), time(NOW))
    }
}

#[test]
fn the_example_certificate_is_taken_with_the_identities_under_the_vpns_domain() {
    let world = World::new();
    assert_eq!(
        (world.vpn.domain.as_str(), world.vpn.signer.as_str()),
        ("vpn.lab.example", "https://signer.lab.example:9000")
    );
    let taken = world.open("eva-lab.vpn").expect("good");
    let identity = |segment: &str| Identity { name: format!("eva@{segment}.vpn.lab.example"), segment: segment.into() };
    assert_eq!(taken.identities, [identity("admins"), identity("users")]);
    assert_eq!((taken.not_before, taken.not_after), (time("2026-12-01T00:00:00Z"), time("2027-01-30T00:00:00Z")));
    // A renewal's answer is the chain alone, and passes the same function.
    let document: serde_json::Value = serde_json::from_slice(&contrib("eva-lab.vpn")).expect("JSON");
    let chain = |i: usize| document["chain"][i].as_str().expect("PEM");
    assert_eq!(VpnCertificate::check([chain(0), chain(1)], &world.held(), time(NOW)).expect("good"), taken);
    let turned = VpnCertificate::check([chain(1), chain(0)], &world.held(), time(NOW));
    assert!(matches!(turned, Err(Refused::Signature(Which::Intermediate))), "{turned:?}");
}

#[test]
fn each_refused_example_is_refused_for_its_one_fault() {
    let world = World::new();
    type Expected = fn(&Refused) -> bool;
    let examples: [(&str, Expected); 16] = [
        ("other-person", |r| matches!(r, Refused::OtherPerson)),
        ("other-key", |r| matches!(r, Refused::OtherKey)),
        ("another-login", |r| matches!(r, Refused::Name(n) if n == "kim@admins.vpn.lab.example")),
        ("two-labels", |r| matches!(r, Refused::Name(n) if n == "eva@db.admins.vpn.lab.example")),
        ("upper-case", |r| matches!(r, Refused::Name(n) if n == "eva@Admins.vpn.lab.example")),
        ("the-domain-itself", |r| matches!(r, Refused::Name(n) if n == "eva@vpn.lab.example")),
        ("identity-twice", |r| matches!(r, Refused::Twice(_))),
        ("no-identity", |r| matches!(r, Refused::NoIdentity)),
        ("signed-by-the-root", |r| matches!(r, Refused::NoIntermediate)),
        ("root-in-the-chain", |r| matches!(r, Refused::Document(_))),
        ("without-intermediate", |r| matches!(r, Refused::Document(_))),
        ("intermediate-no-ca", |r| matches!(r, Refused::NotACa)),
        ("intermediate-of-another-root", |r| matches!(r, Refused::Signature(Which::Intermediate))),
        ("signed-by-another", |r| matches!(r, Refused::Signature(Which::Person))),
        ("persons-certificate-a-ca", |r| matches!(r, Refused::ACa)),
        // Good by itself: refused only beside the certificate it is older than (below).
        ("older", |r| matches!(r, Refused::NotNewer)),
    ];
    let good = world.open("eva-lab.vpn").expect("good");
    for (name, expected) in examples {
        let held = Held { start: (name == "older").then_some(good.not_before), ..world.held() };
        let file = contrib(&format!("vpn-refused/{name}.vpn"));
        let refused = VpnCertificate::open(&file, "lab", &held, time(NOW)).expect_err(name);
        assert!(expected(&refused), "{name}: {refused:?}");
    }
    let there = fs::read_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("contrib/vpn-refused"));
    assert_eq!(there.expect("the directory").count(), examples.len(), "an example without its line here");
    assert!(world.open("vpn-refused/older.vpn").is_ok(), "older.vpn where pledge holds none");
}

#[test]
fn a_certificate_is_held_to_this_pledges_site_key_clock_and_the_one_it_holds() {
    let world = World::new();
    let file = contrib("eva-lab.vpn");
    let at = |held: Held<'_>, site: &str, now: Timestamp| VpnCertificate::open(&file, site, &held, now);
    let good = at(world.held(), "lab", time(NOW)).expect("good");
    assert!(matches!(at(world.held(), "harbor", time(NOW)), Err(Refused::OtherSite)));
    let mut key = world.key;
    key[POINT_BYTES - 1] ^= 1;
    assert!(matches!(at(Held { key: &key, ..world.held() }, "lab", time(NOW)), Err(Refused::OtherKey)));
    // A start has to be later than the held one: the same certificate again is not taken.
    let holding = |start| at(Held { start: Some(start), ..world.held() }, "lab", time(NOW));
    assert!(matches!(holding(good.not_before), Err(Refused::NotNewer)));
    assert!(holding(good.not_before.checked_add(-1).expect("a time")).is_ok());
    // The tolerated clock difference at the start, none at the end.
    for (from, by, valid) in [
        (good.not_before, -CLOCK_TOLERANCE_SECONDS, true),
        (good.not_before, -CLOCK_TOLERANCE_SECONDS - 1, false),
        (good.not_after, 0, true),
        (good.not_after, 1, false),
    ] {
        let result = at(world.held(), "lab", from.checked_add(by).expect("a time"));
        assert_eq!(result.is_ok(), valid, "{from} {by:+}: {result:?}");
        assert!(valid || matches!(result, Err(Refused::NotValidNow(Which::Person))), "{result:?}");
    }
    // Another root's key under the same names: nothing it did not sign passes.
    let mut other = world.vpn.clone();
    other.client_ca = {
        let code = SetupCode::parse("TEST-CODE-ONLY-2345").expect("the example code");
        let bundle = SiteBundle::open(&contrib("eva-lab.pledge"), &code).expect("the bundle");
        bundle.content().broker.tls_root.clone()
    };
    let result = at(Held { vpn: &other, ..world.held() }, "lab", time(NOW));
    assert!(matches!(result, Err(Refused::Signature(Which::Intermediate))), "{result:?}");
    let mut changed = contrib("eva-lab.vpn");
    changed.extend_from_slice(b"\n");
    let twice = VpnCertificate::open(&changed, "lab", &world.held(), time(NOW));
    assert!(matches!(twice, Err(Refused::Document(_))), "a second line: {twice:?}");
}
