//! `pledge vpn take FILE` (`vpn_take`): the file goes over `control.sock` as the command reads it, what was taken is
//! said on standard output and what the person is told on standard error, and a refusal ends as a refusal. The server
//! is the rig's, the checks are the ones the command makes.

use super::*;

/// Takes `file` as the command line does, through the rig's server: the result, what it printed, what it said.
fn taken(rig: &Rig, file: &Path) -> (Result<u8, Failure>, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let done = crate::vpn_take::run(&mut Client::from_stream(connect(rig)), file, &mut out, &mut err);
    (done, String::from_utf8(out).expect("UTF-8"), String::from_utf8(err).expect("UTF-8"))
}

fn put(rig: &Rig, name: &str, bytes: &[u8]) -> PathBuf {
    let path = rig.dir.path().join(name);
    fs::write(&path, bytes).expect("a file");
    path
}

#[test]
fn a_certificate_file_is_taken_the_answer_names_the_site_the_identities_and_the_profile_and_the_person_is_told() {
    let (rig, pki, key) = with_vpn_on(FakeMac::a_mac());
    let file = put(&rig, "kim-harbor.vpn", &pki.file(&key, "harbor", 10, &[ADMINS, USERS]));
    let (done, out, err) = taken(&rig, &file);
    assert!(matches!(done, Ok(0)), "{err}");
    let lines: Vec<&str> = out.lines().collect();
    for line in ["site: harbor", "person: kim", &format!("identity: {ADMINS}"), &format!("identity: {USERS}")] {
        assert!(lines.contains(&line), "no line {line:?} in:\n{out}");
    }
    assert!(lines.iter().any(|l| l.starts_with("valid: from 2027-01-10")), "{out}");
    assert!(lines.contains(&"profile: written") && lines.contains(&"opened: yes"), "{out}");
    assert!(lines.contains(&"trusted: yes"), "{out}");
    assert!(err.contains("pledge: The profile `harbor VPN` waits in System Settings."), "{err}");
    assert!(rig.dir.path().join("vpn/harbor.mobileconfig").is_file());
}

#[test]
fn a_root_the_person_did_not_allow_is_said_as_not_trusted_with_the_way_on() {
    let (rig, pki, key) = with_vpn_on(FakeMac { refuse_trust: true, ..FakeMac::a_mac() });
    let file = put(&rig, "kim-harbor.vpn", &pki.file(&key, "harbor", 10, &[ADMINS]));
    let (done, out, err) = taken(&rig, &file);
    assert!(matches!(done, Ok(0)), "{err}");
    assert!(out.lines().any(|l| l == "trusted: no"), "{out}");
    assert!(
        err.contains("The VPN server is not trusted yet") && err.contains("`pledge vpn profile` asks again"),
        "{err}"
    );
}

#[test]
fn where_no_profile_is_written_the_certificate_is_kept_and_the_command_says_so() {
    let (rig, pki, key) = with_vpn();
    let file = put(&rig, "kim-harbor.vpn", &pki.file(&key, "harbor", 10, &[ADMINS]));
    let (done, out, err) = taken(&rig, &file);
    assert!(matches!(done, Ok(0)), "{err}");
    assert!(out.lines().any(|l| l == "profile: not written"), "{out}");
    assert!(err.contains("profiles are written on a Mac only"), "{err}");
    assert!(rig.dir.path().join("vpn/certificate.json").is_file());
}

#[test]
fn a_refused_certificate_ends_as_a_refusal_in_words_and_the_same_file_is_not_newer() {
    let (rig, pki, key) = with_vpn();
    let other = put(&rig, "other.vpn", &pki.file(&key, "elsewhere", 10, &[ADMINS]));
    let (done, out, _) = taken(&rig, &other);
    let Err(Failure::Refused(words)) = done else { panic!("another site is refused") };
    assert!(words.contains("another site") && words.contains("Nothing was changed"), "{words}");
    assert!(out.is_empty() && !rig.dir.path().join("vpn/certificate.json").exists());

    let file = put(&rig, "kim-harbor.vpn", &pki.file(&key, "harbor", 10, &[ADMINS]));
    assert!(matches!(taken(&rig, &file).0, Ok(0)));
    let (again, _, _) = taken(&rig, &file);
    let Err(Failure::Refused(words)) = again else { panic!("the same certificate is not newer") };
    assert!(words.contains("does not start later"), "{words}");
}

#[test]
fn a_file_that_is_too_long_or_is_no_file_is_not_sent() {
    let rig = Rig::new([]);
    let long = put(&rig, "long.vpn", &vec![b'x'; crate::vpn_certificate::MAX_FILE_BYTES + 1]);
    let (done, out, err) = taken(&rig, &long);
    let Err(Failure::Failed(words)) = done else { panic!("too long") };
    assert!(words.contains("is longer than the 16 KiB"), "{words}");
    let Err(Failure::Failed(words)) = taken(&rig, rig.dir.path()).0 else { panic!("a directory") };
    assert!(words.contains("is no file"), "{words}");
    let Err(Failure::Failed(words)) = taken(&rig, &rig.dir.path().join("none.vpn")).0 else { panic!("a missing file") };
    assert!(words.contains("none.vpn"), "{words}");
    assert!(out.is_empty() && err.is_empty());
}
