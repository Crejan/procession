//! The backup target of the bundle (ADR `a-mac-gets-its-backup-target-from-the-site-bundle`): what is refused, what a
//! setup keeps, and `backup.target`.

use super::*;
use crate::x509::{Certificate, pem_certificate};

/// The provider's host key of these tests: public only, no private half is anywhere here.
const HOST_KEY: &str = OTHER_KEY;

fn target() -> Value {
    json!({
        "host": "backup.example", "port": 22, "user": "mac-kim", "path": "restic/kim", "host_key": HOST_KEY.trim(),
        "fresh_within_hours": 72, "stale_after_hours": 336,
    })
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
    let rig = Rig::new([YES, YES, YES, YES]);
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
}

#[test]
fn a_backup_directory_that_is_not_the_persons_alone_refuses_before_anything_is_asked() {
    let rig = Rig::new([YES]);
    let dir = rig.dir.path().join("backup");
    fs::create_dir(&dir).expect("dir");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).expect("chmod");
    let before = state(&rig);
    assert_eq!(error(&setup(&rig, &sealed_with(&target()))), "unavailable");
    assert_eq!((state(&rig), rig.shown()), (before, Vec::new()));
}

#[test]
fn a_backup_file_that_is_not_as_pledge_wrote_it_is_not_used() {
    let rig = Rig::new([YES]);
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
