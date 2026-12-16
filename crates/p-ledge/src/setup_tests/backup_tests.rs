//! The backup target of the bundle (ADR `a-mac-gets-its-backup-target-from-the-site-bundle`): what is refused, what a
//! setup keeps, `backup.target`, and the bound key the request names (ADR
//! `a-macs-backup-key-travels-in-the-enrolment-request`).

use super::*;
use crate::testing::guard::HANG_GUARD;
use crate::x509::{Certificate, pem_certificate};

/// The provider's host key of these tests: public only, no private half is anywhere here.
const HOST_KEY: &str = OTHER_KEY;

fn target() -> Value {
    json!({
        "host": "backup.example", "port": 22, "user": "mac-kim", "path": "restic/kim", "host_key": HOST_KEY.trim(),
        "fresh_within_hours": 72, "stale_after_hours": 336,
    })
}

const TEAM: &str = "TEAMTEAM01";

/// A release's pledge with a key holder, which alone takes a bundle with `backup`, and the person's yes to `setups`
/// setups: in the dialog and at the holder's check.
fn release(setups: usize) -> (Rig, Script) {
    let (holder, script) = ScriptedHolder::new();
    let rig = Rig::with_holder(std::iter::repeat_n(YES, setups), Box::new(holder));
    rig.shared.release_team.set(TEAM.to_owned()).expect("set once");
    (0..setups).for_each(|_| script.push(Step::Yes));
    (rig, script)
}

/// The document of the request in the reply of a setup.
fn requested_doc(reply: &Value) -> Value {
    assert_eq!(reply["result"], "ok", "{reply}");
    let file = STANDARD.decode(reply["data"]["enrolment"].as_str().expect("enrolment")).expect("base64");
    let envelope: Value = serde_json::from_slice(&file).expect("json");
    serde_json::from_slice(&STANDARD.decode(envelope["doc"].as_str().expect("doc")).expect("base64")).expect("json")
}

/// preserve's bound keys that pledge holds.
fn bound_keys(rig: &Rig) -> Vec<crate::shared::KeyInfo> {
    let keys = rig.shared.keys.read().expect("keys");
    keys.iter().filter(|key| key.meta.as_ref().is_some_and(|meta| meta.purpose == "bound")).cloned().collect()
}

#[test]
fn a_macs_backup_key_is_in_the_enrolment_request_exactly_when_the_bundle_has_backup() {
    // A bundle without `backup`: no member, and no key beside the four.
    let (rig, _) = release(1);
    let doc = requested_doc(&setup(&rig, &bundle()));
    stop(&rig);
    assert_eq!((doc.get("backup_key"), bound_keys(&rig).len()), (None, 0));

    // With it: the bound key made for preserve's login to the account at the provider's host key.
    let (rig, script) = release(5);
    let reply = setup(&rig, &sealed_with(&target()));
    let named = requested_doc(&reply)["backup_key"].as_str().expect("backup_key").to_owned();
    stop(&rig);
    let [key] = bound_keys(&rig).try_into().expect("one bound key");
    let meta = key.meta.clone().expect("meta");
    let host = crate::agent::host_key::fingerprint(&blob_of(HOST_KEY));
    assert_eq!(meta.program, Some(format!("signed:{TEAM}:de.c-it-work.procession.preserve")));
    assert_eq!(meta.use_, Some(crate::policy::login_use("mac-kim", &host)));
    assert!(named.starts_with("ecdsa-sha2-nistp256 ") && key.public_line().starts_with(&named), "{named}");
    assert!(key.own && key.protection == crate::holder::Protection::None, "{key:?}");
    // `keys list` shows it with the fingerprint the administrator is shown for the line of the request.
    let shown = p_act::sign::PublicKey::parse(&named).expect("a key line").fingerprint().to_string();
    let listed = crate::cli::keys_text(&call(&rig, "keys.list", &json!({}))["data"]);
    assert!(listed.contains(&format!("bound   {shown}  ")), "{listed}");
    let entry = rig.record().into_iter().rfind(|e| e["event"] == "setup").expect("the entry");
    assert_eq!(entry["backup_key"], shown.as_str());
    // The person was asked about it: in the dialog, not in the holder's words, which stay the four keys.
    let question = rig.shown().join("\n");
    assert!(question.contains("and preserve's backup key"), "{question}");
    assert!(question.contains("mac-kim on backup.example"), "{question}");
    assert_eq!(script.prompts(), [crate::setup::words("kim", "harbor")]);

    // A setup again names the key there is; one without `backup` names none.
    let again = setup(&rig, &sealed_with(&target()));
    assert_eq!(requested_doc(&again)["backup_key"], named.as_str());
    assert_eq!((&again["data"]["backup_key_made"], bound_keys(&rig).len()), (&json!(false), 1));
    assert!(rig.shown().iter().any(|text| text.contains(&format!("backup key: {shown}"))), "{:?}", rig.shown());
    assert_eq!(requested_doc(&setup(&rig, &bundle())).get("backup_key"), None);
    // Another account is another login: its key is made, and the one before stays.
    let mut other = target();
    other["user"] = "mac-kim-2".into();
    let again = setup(&rig, &sealed_with(&other));
    assert_ne!(requested_doc(&again)["backup_key"], named.as_str());
    assert_eq!((&again["data"]["backup_key_made"], bound_keys(&rig).len()), (&json!(true), 2));
    // A key that was retired is made anew.
    let wait = Wait::up_to(HANG_GUARD);
    rig.shared.retire_key(&key.fingerprint, &Ask { words: "retire", wait: &wait }).expect("retired");
    let again = setup(&rig, &sealed_with(&target()));
    assert_ne!(requested_doc(&again)["backup_key"], named.as_str());
    assert_eq!((&again["data"]["backup_key_made"], bound_keys(&rig).len()), (&json!(true), 2));
}

#[test]
fn a_pledge_that_cannot_make_preserves_key_refuses_a_bundle_with_backup_before_anything_is_asked() {
    // No release's pledge, with a key holder; and a release's with its keys in files.
    let (holder, _script) = ScriptedHolder::new();
    let unnamed = Rig::with_holder([YES], Box::new(holder));
    let in_files = Rig::new([YES]);
    in_files.shared.release_team.set(TEAM.to_owned()).expect("set once");
    for (what, rig) in [("no team", unnamed), ("keys in files", in_files)] {
        let before = state(&rig);
        assert_eq!(error(&setup(&rig, &sealed_with(&target()))), "unavailable", "{what}");
        assert_eq!((state(&rig), rig.shown()), (before, Vec::new()), "{what}");
    }
}

#[test]
fn the_question_of_a_setup_fits_a_dialogs_title_whatever_it_makes() {
    // The longest person and site, both keys of the two members made or there.
    let (person, site) = ("j".repeat(32), "s".repeat(32));
    let long = |bundle: &mut Value| {
        bundle["person"] = person.as_str().into();
        bundle["site"] = site.as_str().into();
    };
    let sealed = |vpn_too: bool, user: &str| {
        let mut doc = doc();
        long(&mut doc);
        if vpn_too {
            doc["vpn"] = vpn();
        }
        doc["backup"] = target();
        doc["backup"]["user"] = user.into();
        seal(&doc)
    };
    let (rig, _) = release(4);
    // First: both made. Again: the VPN key there is and a backup key made; both there; none of a VPN.
    for (vpn_too, user) in [(true, "one"), (true, "two"), (true, "two"), (false, "three")] {
        assert_eq!(setup(&rig, &sealed(vpn_too, user))["result"], "ok", "{vpn_too} {user}");
        stop(&rig);
    }
    let titles: Vec<String> = rig
        .shown()
        .iter()
        .filter(|text| text.contains("preserve's backup key logs in as"))
        .map(|text| text.lines().find(|line| line.contains(&site)).expect("a title").trim().to_owned())
        .collect();
    assert_eq!(titles.len(), 4, "{titles:?}");
    for title in titles {
        let title = title.strip_prefix("confirm ").unwrap_or(&title);
        assert!(title.len() <= crate::dialog_process::MAX_TITLE_BYTES, "{} bytes: {title}", title.len());
    }
}

fn blob_of(line: &str) -> Vec<u8> {
    STANDARD.decode(line.split_whitespace().nth(1).expect("a key line")).expect("base64")
}

fn sealed_with(backup: &Value) -> Vec<u8> {
    let mut doc = doc();
    doc["backup"] = backup.clone();
    seal(&doc)
}

/// The key of a P-256 certificate, as an SSH key line.
fn line_of_the_key_in(pem: &str) -> String {
    let der = pem_certificate(pem).expect("a certificate");
    let info = Certificate::read(&der).expect("read").key_info;
    let point = &info[info.len() - 65..];
    let mut blob = Vec::new();
    for part in [&b"ecdsa-sha2-nistp256"[..], b"nistp256", point] {
        blob.extend_from_slice(&u32::try_from(part.len()).expect("short").to_be_bytes());
        blob.extend_from_slice(part);
    }
    format!("ecdsa-sha2-nistp256 {}", STANDARD.encode(blob))
}

#[test]
fn a_bundle_whose_backup_breaks_a_rule_is_refused_whole() {
    let refused = |what: &str, file: &[u8]| {
        let rig = Rig::new([YES]);
        let before = state(&rig);
        assert_eq!(error(&setup(&rig, file)), "bad-bundle", "{what}");
        assert_eq!((state(&rig), rig.shown()), (before, Vec::new()), "{what}");
    };
    SiteBundle::open(&sealed_with(&target()), &code()).expect("the one that is good");
    for (member, value) in [
        ("host", json!("10.0.0.1")),
        ("host", json!("backup.example:22")),
        ("port", json!(0)),
        ("port", json!(65_536)),
        ("port", json!("22")),
        ("user", json!("")),
        ("user", json!("kim@example")),
        ("user", json!("kim smith")),
        ("path", json!("")),
        ("path", json!("/restic/kim")),
        ("path", json!("restic//kim")),
        ("path", json!("restic/kim/")),
        ("path", json!("restic/../eve")),
        ("path", json!("./kim")),
        ("host_key", json!(format!("{} comment", HOST_KEY.trim()))),
        ("host_key", json!("SHA256:y1054pQV/92oJHyxC0+CV/lY6ubjfeAiSN0ItuUgNtQ")),
        ("fresh_within_hours", json!(0)),
        ("fresh_within_hours", json!(1.5)),
        ("stale_after_hours", json!(72)),
        ("stale_after_hours", json!(8761)),
        ("password", json!("x")),
        ("retention", json!(null)),
        ("retention", json!({})),
        ("retention", json!({"keep_daily": null})),
        ("retention", json!({"keep_daily": 0})),
        ("retention", json!({"keep_daily": 100_001})),
        ("retention", json!({"keep_daily": "forever"})),
        ("retention", json!({"keep_daily": 1.5})),
        ("retention", json!({"keep_always": 3})),
    ] {
        let mut backup = target();
        backup[member] = value.clone();
        refused(&format!("{member} = {value}"), &sealed_with(&backup));
    }
    let mut short = target();
    short.as_object_mut().expect("object").remove("stale_after_hours");
    refused("a member missing", &sealed_with(&short));
    refused("null, which an absent one is not", &sealed_with(&Value::Null));
}

#[test]
fn the_backup_host_key_is_none_of_the_bundles_anchors() {
    let pki = Pki::new();
    let with_vpn = |host_key: &Value| {
        let mut doc: Value = {
            let envelope: Value = serde_json::from_slice(&vpn_bundle_of(&pki)).expect("json");
            let bytes = STANDARD.decode(envelope["doc"].as_str().expect("doc")).expect("base64");
            serde_json::from_slice(&bytes).expect("json")
        };
        doc["backup"] = target();
        doc["backup"]["host_key"] = host_key.clone();
        seal(&doc)
    };
    SiteBundle::open(&with_vpn(&HOST_KEY.trim().into()), &code()).expect("a key of its own");
    for (what, host_key) in [
        ("the approvals CA", doc()["approvals_ca"].clone()),
        ("the SSH CA", doc()["ssh_ca"].clone()),
        ("the TLS root's key", line_of_the_key_in(TLS_ROOT).into()),
        ("the VPN CA's key", line_of_the_key_in(&pki.root).into()),
    ] {
        let refused = SiteBundle::open(&with_vpn(&host_key), &code()).expect_err(what);
        assert!(refused.to_string().contains("`host_key` is not another key"), "{what}: {refused}");
    }
}

#[test]
fn a_setup_keeps_the_backup_target_and_backup_target_answers_it() {
    let (rig, _) = release(5);
    assert_eq!(error(&call(&rig, "backup.target", &json!({}))), "no-backup");
    assert_eq!(setup(&rig, &sealed_with(&target()))["result"], "ok");
    stop(&rig);

    let dir = rig.dir.path().join("backup");
    let file = dir.join("site.json");
    let mode = |path: &Path| fs::metadata(path).expect("meta").permissions().mode() & 0o7777;
    assert_eq!((mode(&dir), mode(&file)), (0o700, 0o600));
    let (entries, shown) = (rig.record().len(), rig.shown().len());
    let reply = call(&rig, "backup.target", &json!({}));
    let mut expected = target();
    expected["site"] = "harbor".into();
    expected["person"] = "kim".into();
    let answered = reply["data"]["host_key_fingerprint"].as_str().expect("a fingerprint").to_owned();
    assert_eq!(answered, crate::agent::host_key::fingerprint(&blob_of(HOST_KEY)));
    expected["host_key_fingerprint"] = answered.clone().into();
    assert_eq!(reply["data"], expected);
    assert_eq!((rig.record().len(), rig.shown().len()), (entries, shown), "it asks nothing and records nothing");
    assert_eq!(error(&call(&rig, "backup.target", &json!({"user": "eve"}))), "bad-arguments");
    let setup_entry = |event: &str| rig.record().into_iter().rfind(|e| e["event"] == event).expect("the entry");
    let entry = setup_entry("setup");
    assert_eq!((&entry["backup"], &entry["backup_host_key"]), (&json!(true), &json!(answered)));

    // A setup again from a bundle that says the same writes nothing; one without `backup` leaves the file.
    let kept = (fs::read(&file).expect("kept"), fs::metadata(&file).expect("meta").ino());
    for (what, bundle) in [("the same", sealed_with(&target())), ("without", bundle())] {
        assert_eq!(setup(&rig, &bundle)["data"]["again"], true, "{what}");
        assert_eq!((fs::read(&file).expect("kept"), fs::metadata(&file).expect("meta").ino()), kept, "{what}");
    }
    let entry = setup_entry("setup-again");
    assert_eq!((&entry["backup"], entry.get("backup_host_key")), (&json!(false), None));
    // One that says something else replaces it, and the entry says so.
    let mut other = target();
    other["path"] = "restic/kim-2".into();
    assert_eq!(setup(&rig, &sealed_with(&other))["result"], "ok");
    assert_eq!(call(&rig, "backup.target", &json!({}))["data"]["path"], "restic/kim-2");
    assert_eq!(setup_entry("setup-again")["backup_host_key"], answered.as_str());
    // A retention the site sets is kept with it and answered as set; one left out is left out of the answer.
    assert_eq!(call(&rig, "backup.target", &json!({}))["data"].get("retention"), None);
    other["retention"] = json!({"keep_hourly": 48, "keep_monthly": "unlimited"});
    assert_eq!(setup(&rig, &sealed_with(&other))["result"], "ok");
    let kept = call(&rig, "backup.target", &json!({}));
    assert_eq!(kept["data"]["retention"], json!({"keep_hourly": 48, "keep_monthly": "unlimited"}));
}

#[test]
fn a_backup_directory_that_is_not_the_persons_alone_refuses_before_anything_is_asked() {
    let (rig, _) = release(1);
    let dir = rig.dir.path().join("backup");
    fs::create_dir(&dir).expect("dir");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).expect("chmod");
    let before = state(&rig);
    assert_eq!(error(&setup(&rig, &sealed_with(&target()))), "unavailable");
    assert_eq!((state(&rig), rig.shown()), (before, Vec::new()));
}

#[test]
fn a_backup_file_that_is_not_as_pledge_wrote_it_is_not_used() {
    let (rig, _) = release(1);
    assert_eq!(setup(&rig, &sealed_with(&target()))["result"], "ok");
    stop(&rig);
    let dir = rig.dir.path().join("backup");
    let file = dir.join("site.json");
    let good = fs::read_to_string(&file).expect("kept");
    let chmod = |path: &Path, mode: u32| fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
    let not_used = |what: &str| {
        let reply = call(&rig, "backup.target", &json!({}));
        assert_eq!(error(&reply), "unavailable", "{what}: {reply}");
    };
    for (what, changed) in [
        ("a path out of the account", good.replace("restic/kim", "../eve")),
        ("a member more", good.replacen('{', "{\"password_file\": \"/tmp/x\",", 1)),
        ("not JSON", "x".into()),
    ] {
        fs::write(&file, changed).expect("write");
        not_used(what);
    }
    fs::write(&file, &good).expect("write");
    chmod(&file, 0o640);
    not_used("another mode");
    chmod(&file, 0o600);
    chmod(&dir, 0o750);
    not_used("a directory that is not the person's alone");
    chmod(&dir, 0o700);
    fs::rename(&file, dir.join("kept")).expect("rename");
    symlink(dir.join("kept"), &file).expect("link");
    not_used("a symlink");
}
