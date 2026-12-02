//! SPEC 5.3: tokens, their scopes, and the two ways a token becomes a caller.

use jiff::{SignedDuration, Timestamp};
use p_lace::Code;
use p_lace::model::{Credential, Person, Surface};
use p_lace::token::{Need, Scope, generate, host_actor, person_actor, verify, view};

fn t(offset: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + offset).unwrap()
}

fn host() -> Scope {
    Scope::Host { resource: "ws01".into() }
}
fn person() -> Scope {
    Scope::Person { login: "alice".into() }
}

#[test]
fn a_token_is_shown_once_and_stored_as_a_hash() {
    let (secret, rec) = generate(Scope::Read, "boss", t(0), None).unwrap();
    assert!(secret.starts_with("place_") && secret.len() == 6 + 64, "{secret}");
    assert!(secret[6..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    let hex_hash: String = rec.hash.iter().map(|b| format!("{b:02x}")).collect();
    assert!(!secret.contains(&hex_hash) && !hex_hash.contains(&secret[6..]));
    assert_eq!(rec.id.len(), 12);
    assert!(hex_hash.starts_with(&rec.id));
    let (other, other_rec) = generate(Scope::Read, "boss", t(0), None).unwrap();
    assert_ne!(secret, other);
    assert_ne!(rec.hash, other_rec.hash);
    // the stored hash is SHA-256 of the 32 bytes, not of the text: check with an independent computation
    let bytes: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&secret[6 + 2 * i..8 + 2 * i], 16).unwrap()).collect();
    use sha2::{Digest, Sha256};
    assert_eq!(rec.hash.as_slice(), Sha256::digest(&bytes).as_slice());
}

#[test]
fn verify_finds_the_right_record_and_nothing_else() {
    let (s1, r1) = generate(Scope::Read, "boss", t(0), None).unwrap();
    let (s2, r2) = generate(host(), "boss", t(0), Some(t(100))).unwrap();
    let (s3, r3) = generate(person(), "alice", t(0), None).unwrap();
    let all = vec![r1.clone(), r2.clone(), r3.clone()];
    assert_eq!(verify(&s1, &all, t(1)), Some(&r1));
    assert_eq!(verify(&s2, &all, t(1)), Some(&r2));
    assert_eq!(verify(&s3, &all, t(1)), Some(&r3));
    // revoked: not in the list
    assert_eq!(verify(&s1, &all[1..], t(1)), None);
    // expired, exactly at the end and after
    assert_eq!(verify(&s2, &all, t(99)), Some(&r2));
    assert_eq!(verify(&s2, &all, t(100)), None);
    assert_eq!(verify(&s2, &all, t(101)), None);
    // not tokens
    let upper = s1.to_uppercase();
    for bad in [
        "",
        "place_",
        "x",
        &s1[6..],
        &s1[..s1.len() - 1],
        &format!("{s1}0"),
        &format!("PLACE_{}", &s1[6..]),
        &format!("place_{}", "g".repeat(64)),
        &upper,
        "Bearer x",
    ] {
        assert_eq!(verify(bad, &all, t(1)), None, "{bad}");
    }
    assert_eq!(verify(&s1, &[], t(1)), None);
}

#[test]
fn a_token_of_a_scope_that_names_nonsense_is_not_made() {
    for scope in [
        Scope::Host { resource: "BAD".into() },
        Scope::Host { resource: String::new() },
        Scope::Person { login: "a b".into() },
        Scope::Person { login: "a\u{85}".into() },
    ] {
        assert_eq!(generate(scope, "boss", t(0), None).unwrap_err().code(), Some(Code::Invalid));
    }
    assert!(generate(Scope::Read, "bad\u{202e}", t(0), None).is_err());
}

#[test]
fn the_scope_table() {
    use Need::{Busy, Import, Notice, Read, Release, Reserve, ResourceAdmin, Tokens, Write};
    let s = |x: &str| x.to_owned();
    // (need, read token, host token for ws01, person token)
    #[rustfmt::skip]
    let table = [
        (Read,               true,  false, true),
        (Notice(s("ws01")),  true,  true,  true),
        (Notice(s("ws02")),  true,  false, true),
        (Busy(s("ws01")),    true,  true,  true),
        (Busy(s("ws02")),    true,  false, true),
        (Reserve(s("ws01")), false, true,  true),
        (Reserve(s("ws02")), false, false, true),
        (Release(s("ws01")), false, true,  true),
        (Release(s("ws02")), false, false, true),
        (Write,              false, false, true),
        (Tokens,             false, false, false),
        (Import,             false, false, false),
        (ResourceAdmin,      false, false, false),
    ];
    for (need, read, host_ok, person_ok) in table {
        assert_eq!(Scope::Read.permits(&need), read, "read {need:?}");
        assert_eq!(host().permits(&need), host_ok, "host {need:?}");
        assert_eq!(person().permits(&need), person_ok, "person {need:?}");
    }
}

#[test]
fn a_host_token_names_the_login_and_groups_but_is_never_an_administrator() {
    let a = host_actor("ws01", "alice", &["users".into(), "site-admins".into()]).unwrap();
    assert_eq!((a.login.as_str(), a.surface), ("alice", Surface::Host));
    assert_eq!(a.credential, Credential::Host { resource: "ws01".into() });
    assert_eq!(a.groups, vec!["users", "site-admins"]);
    assert!(!a.can_administer() && !a.is_root);
    assert!(host_actor("ws01", "a b", &[]).is_err());
    assert!(host_actor("ws01", "a", &["x\u{85}".into()]).is_err());
    let many: Vec<String> = (0..300).map(|i| format!("g{i}")).collect();
    assert!(host_actor("ws01", "a", &many).is_err());
}

fn alice(groups_at: Option<Timestamp>) -> Person {
    Person {
        login: "alice".into(),
        name: "A".into(),
        mail: String::new(),
        groups: vec!["users".into(), "site-admins".into()],
        groups_at,
        last_seen: t(0),
    }
}

#[test]
fn a_person_token_acts_with_the_groups_of_the_last_proxy_visit_if_they_are_recent_enough() {
    let max = SignedDuration::from_hours(7 * 24);
    let week = 7 * 24 * 3600;
    let p = alice(Some(t(0)));
    let at = person_actor(&p, t(week), max);
    assert_eq!(at.groups, vec!["users", "site-admins"], "exactly the age bound still counts");
    assert_eq!(
        (at.surface, at.credential.clone(), at.can_administer()),
        (Surface::Api, Credential::PersonToken, false)
    );
    let old = person_actor(&p, t(week + 1), max);
    assert_eq!((old.login.as_str(), old.groups.is_empty()), ("alice", true), "older: a person in no group");
    assert!(person_actor(&alice(None), t(1), max).groups.is_empty(), "never asserted: no group");
    // a visit refreshes it
    let mut p2 = p.clone();
    p2.groups_at = Some(t(week));
    assert_eq!(person_actor(&p2, t(week + 5), max).groups.len(), 2);
}

#[test]
fn token_list_shows_groups_as_of() {
    let (_, rec) = generate(person(), "alice", t(0), Some(t(500))).unwrap();
    let v = view(&rec, Some(&alice(Some(t(42)))));
    assert_eq!((v.groups_as_of, v.expires, v.created_by.as_str()), (Some(t(42)), Some(t(500)), "alice"));
    assert_eq!(view(&rec, Some(&alice(None))).groups_as_of, None);
    assert_eq!(view(&rec, None).groups_as_of, None);
    let (_, read) = generate(Scope::Read, "boss", t(0), None).unwrap();
    assert_eq!(view(&read, Some(&alice(Some(t(42))))).groups_as_of, None, "only person tokens have it");
}
