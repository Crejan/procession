//! What ends a VPN key (`adr/vpn-profiles-on-a-mac.md`): the refusal of a first setup, `vpn.retire`, the line of the
//! list. The rig's clock is the 15th of January 2027.

use super::*;

/// A pledge set up from a bundle with a VPN and a certificate for its key: `answers` are asked after the setup's.
fn with_certificate(answers: impl IntoIterator<Item = Outcome<Answer>>) -> (Rig, Pki, PathBuf) {
    let rig = Rig::new(std::iter::once(YES).chain(answers));
    let (pki, key) = certified(&rig);
    (rig, pki, key)
}

/// Sets `rig` up from a bundle with a VPN, and takes a certificate for its VPN key.
fn certified(rig: &Rig) -> (Pki, PathBuf) {
    let pki = Pki::new();
    assert_eq!(setup(rig, &vpn_bundle_of(&pki))["result"], "ok");
    stop(rig);
    let key = rig.dir.path().join("vpn/key.pk8");
    assert_eq!(take(rig, &pki.file(&key, "harbor", 10, &[ADMINS]))["result"], "ok");
    (pki, key)
}

fn vpn_files(rig: &Rig) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(rig.dir.path().join("vpn"))
        .expect("vpn/")
        .map(|entry| entry.expect("entry").file_name().into_string().expect("UTF-8"))
        .collect();
    names.sort();
    names
}

#[test]
fn retiring_the_vpn_key_leaves_nothing_pledge_kept_for_it() {
    // On a Mac where the person did not allow the trust: the profile and the copy of the TLS root are written all the
    // same.
    let mut rig = Rig::new([YES, YES]);
    let mac = FakeMac { refuse_trust: true, ..FakeMac::a_mac() };
    Arc::get_mut(&mut rig.shared).expect("not shared yet").host = Box::new(mac);
    let (pki, key) = certified(&rig);
    // And the leftovers of writes that did not end.
    let dir = rig.dir.path().join("vpn");
    for name in ["key.pk8.new", "tls-root.pem.new"] {
        fs::write(dir.join(name), b"x").expect("write");
        fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o600)).expect("chmod");
    }
    assert_eq!(
        vpn_files(&rig),
        [
            "certificate.json",
            "harbor.mobileconfig",
            "key.pk8",
            "key.pk8.new",
            "profile.json",
            "site.json",
            "tls-root.pem",
            "tls-root.pem.new"
        ]
    );
    let shown = rig.shown().len();
    let later = pki.file(&key, "harbor", 12, &[ADMINS]);

    let listed = call(&rig, "keys.list", &json!({}));
    assert_eq!(
        listed["data"]["vpn"],
        json!({"usable": true, "certificate": true, "not_after": "2027-03-01T00:00:00Z"})
    );
    assert_eq!(listed["data"]["keys"].as_array().expect("keys").len(), 4);

    let reply = call(&rig, "vpn.retire", &json!({}));
    assert_eq!(reply["result"], "ok", "{reply}");
    assert_eq!(reply["data"], json!({"site": "harbor", "certificate": true}));
    // One question, which names the site and says that the key is deleted.
    let questions = rig.shown();
    assert_eq!(questions.len(), shown + 1, "{questions:?}");
    let question = questions.last().expect("question");
    assert!(question.contains("harbor") && question.contains("VPN key") && question.contains("deleted"), "{question}");
    // The bundle's `site.json` goes with the key, so that a site that replaces its VPN CA reaches the person through a
    // setup again; the four keys are where they were.
    assert_eq!(vpn_files(&rig), Vec::<String>::new());
    assert_eq!(rig.shared.keys.read().expect("keys").len(), 4);
    let record = rig.record();
    let entry = record.last().expect("entry");
    assert_eq!(
        (&entry["event"], &entry["site"], &entry["certificate"]),
        (&json!("vpn-key-retired"), &json!("harbor"), &json!(true))
    );
    assert!(!entry.to_string().contains("BEGIN") && !entry.to_string().contains("MII"), "{entry}");

    // Nothing of it is left to use, and it is not listed.
    assert_eq!(error(&take(&rig, &later)), "no-vpn");
    assert!(call(&rig, "keys.list", &json!({}))["data"].get("vpn").is_none());
    let again = call(&rig, "vpn.retire", &json!({}));
    assert_eq!(error(&again), "not-found");
    assert_eq!(rig.shown().len(), shown + 1, "asked about a key that is not there");
}

#[test]
fn a_vpn_key_the_person_does_not_say_yes_to_is_not_retired() {
    let (rig, _, _) = with_certificate([NO]);
    let before = state(&rig);
    let records = rig.record().len();
    assert_eq!(error(&call(&rig, "vpn.retire", &json!({}))), "presence-denied");
    assert_eq!(state(&rig), before);
    assert_eq!(rig.record().len(), records);
}

#[test]
fn a_first_setup_takes_no_vpn_key_that_is_there_whether_or_not_the_bundle_has_a_vpn_and_after_the_retiring_it_makes_one()
 {
    let (rig, pki, key) = with_certificate([YES, YES]);
    let first = point_of(&key);
    // The four keys are retired for reasons that are not the VPN's: the VPN key stays.
    for purpose in PURPOSES {
        retire(&rig.shared, purpose);
    }
    assert!(key.exists());
    let before = state(&rig);
    let records = rig.record().len();
    let shown = rig.shown().len();
    for (what, file) in [("with a VPN", vpn_bundle_of(&pki)), ("without", bundle())] {
        assert_eq!(error(&setup(&rig, &file)), "already-exists", "{what}");
        assert_eq!(state(&rig), before, "{what}");
    }
    assert_eq!((rig.record().len(), rig.shown().len()), (records, shown), "a question was asked or an entry made");
    // The list says what the refusal says to retire.
    assert!(call(&rig, "keys.list", &json!({}))["data"]["vpn"].is_object());

    assert_eq!(call(&rig, "vpn.retire", &json!({}))["result"], "ok");
    let reply = setup(&rig, &vpn_bundle_of(&pki));
    assert_eq!((&reply["result"], &reply["data"]["again"]), (&json!("ok"), &json!(false)), "{reply}");
    stop(&rig);
    // Another key, and a certificate for the first is not its.
    assert!(key.exists() && point_of(&key) != first);
}

#[test]
fn the_list_has_one_line_for_the_vpn_key_with_its_certificate_or_that_there_is_none() {
    let none = json!({"keys": []});
    assert_eq!(crate::cli::keys_text(&none), "");
    let line = |vpn: Value| crate::cli::keys_text(&json!({"keys": [], "vpn": vpn}));
    assert_eq!(line(json!({"usable": true, "certificate": false})), "vpn     no certificate\n");
    assert_eq!(
        line(json!({"usable": true, "certificate": true, "not_after": "2027-03-01T00:00:00Z"})),
        "vpn     certificate until 2027-03-01T00:00:00Z\n"
    );
    assert_eq!(
        line(json!({"usable": false, "problem": "does not have mode 0600"})),
        "vpn     cannot be used: does not have mode 0600\n"
    );
}

#[test]
fn the_command_that_retires_it_tells_the_person_what_is_left_to_do() {
    let told = crate::vpn_retire::told(&json!({"site": "harbor", "certificate": true})).join("\n");
    assert!(told.contains("`harbor VPN` in System Settings"), "{told}");
    assert!(
        told.contains("tell an administrator") && told.contains("until it expires or the site revokes it"),
        "{told}"
    );
}

#[test]
fn the_setup_command_names_the_vpn_key_and_how_to_retire_it_where_it_refuses_for_it() {
    let desk = Desk::new([YES]);
    certified(&desk.rig);
    for purpose in PURPOSES {
        retire(&desk.rig.shared, purpose);
    }
    let (done, _) = desk.run(&bundle(), CODE);
    let (kind, text) = message(&done);
    assert!(kind == "refused" && text.contains("VPN key") && text.contains("pledge keys retire vpn"), "{kind} {text}");
    assert!(!text.contains("FINGERPRINT"), "{text}");
}
