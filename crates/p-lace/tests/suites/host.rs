// SPEC 8: the notice read model of the server, and the host's decisions from a fixture file: free, held, holder,
// sharee, shared login, exempt group, root, passed `until`, stale, missing, warn and enforce.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;

use jiff::{SignedDuration, Timestamp};
use p_lace::host::*;
use p_lace::model::{Actor, Surface};
use crate::{new_store, TestStore};
use p_lace::{Code, Core, Policy, Store};
use serde_json::json;

fn t(offset: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + offset).unwrap()
}

const STALE: SignedDuration = SignedDuration::from_secs(900);

fn holder(login: &str, until: Option<Timestamp>) -> NoticeHolder {
    NoticeHolder { login: login.into(), name: format!("Name of {login}"), purpose: "latency tests".into(), since: t(-3600), until }
}

fn file(mode: Mode, holders: Vec<NoticeHolder>, allowed: &[&str], fetched: Timestamp) -> NoticeFile {
    NoticeFile {
        schema_version: 1,
        resource: "rt03".into(),
        fetched_at: fetched,
        mode,
        exempt_groups: vec!["rt-admins".into()],
        holders,
        allowed_logins: allowed.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn held(mode: Mode) -> NoticeFile {
    file(mode, vec![holder("user1", None)], &["user1", "user2", "shared01"], t(0))
}

fn groups(g: &[&str]) -> Vec<String> {
    g.iter().map(|s| (*s).to_owned()).collect()
}

// --- warn --------------------------------------------------------------------------------------------------------

#[test]
fn the_notice_says_who_holds_it_to_everyone_who_is_not_allowed() {
    let f = held(Mode::Warn);
    let text = notice_text(Some(&f), "stranger", t(10), STALE).unwrap();
    assert!(text.starts_with("reserved by Name of user1 (user1) since "), "{text}");
    assert!(text.contains("open-ended") && text.ends_with(": latency tests"), "{text}");
    // the holder, a sharee and a shared login are not warned
    for ok in ["user1", "user2", "shared01"] {
        assert_eq!(notice_text(Some(&f), ok, t(10), STALE), None, "{ok}");
    }
    // an exempt administrator is warned like anyone else (owner's decision: nobody tells the holder, the warning stays)
    assert!(notice_text(Some(&f), "admin1", t(10), STALE).is_some());
    // with an end
    let f = file(Mode::Warn, vec![holder("user1", Some(t(500)))], &["user1"], t(0));
    assert!(notice_text(Some(&f), "x", t(10), STALE).unwrap().contains(&format!("until {}", t(500))));
}

#[test]
fn free_missing_and_passed_end_print_nothing() {
    assert_eq!(notice_text(None, "x", t(0), STALE), None, "a host whose file was never written behaves as free");
    let free = file(Mode::Warn, vec![], &[], t(0));
    assert_eq!(notice_text(Some(&free), "x", t(10), STALE), None);
    let over = file(Mode::Warn, vec![holder("user1", Some(t(100)))], &["user1"], t(0));
    assert!(notice_text(Some(&over), "x", t(99), STALE).is_some());
    assert_eq!(notice_text(Some(&over), "x", t(100), STALE), None, "a holder whose end has passed counts as gone");
}

#[test]
fn two_holders_one_gone() {
    let f = file(Mode::Warn, vec![holder("a", Some(t(100))), holder("b", None)], &["a", "b"], t(0));
    let text = notice_text(Some(&f), "x", t(200), STALE).unwrap();
    assert!(text.contains("(b)") && !text.contains("(a)"), "{text}");
}

#[test]
fn a_stale_copy_says_the_state_is_unknown_only_if_it_last_named_a_holder() {
    let f = held(Mode::Warn);
    // exactly stale_after is not yet stale
    assert!(notice_text(Some(&f), "x", t(900), STALE).unwrap().starts_with("reserved by"));
    let text = notice_text(Some(&f), "x", t(901), STALE).unwrap();
    assert_eq!(text, format!("state of the reservation unknown since {}", t(0)));
    assert_eq!(notice_text(Some(&f), "user1", t(901), STALE), None, "an allowed login is told nothing");
    let free = file(Mode::Warn, vec![], &[], t(0));
    assert_eq!(notice_text(Some(&free), "x", t(901), STALE), None);
}

#[test]
fn text_from_the_file_is_escaped_when_printed() {
    let mut h = holder("user1", None);
    h.name = "Eve\u{202e}gnp.exe".into();
    h.purpose = "run\u{85}ning\nnow".into();
    let f = file(Mode::Warn, vec![h], &[], t(0));
    let text = notice_text(Some(&f), "x", t(1), STALE).unwrap();
    for c in text.chars() {
        assert!(!c.is_control() && !p_ermit::text::is_bidi_mark(c), "{text:?}");
    }
    assert!(text.contains("\\u{202e}") && text.contains("\\u{85}") && text.contains("\\u{a}"), "{text}");
    let busy = busy(Some(&f), t(1), STALE, false);
    assert!(busy.stdout.chars().all(|c| !c.is_control()), "{:?}", busy.stdout);
    let Gate::Allow = gate(Some(&f), "x", &[], t(1), STALE) else { panic!("warn mode never denies") };
    let enforce = NoticeFile { mode: Mode::Enforce, ..f };
    let Gate::Deny(why) = gate(Some(&enforce), "x", &[], t(1), STALE) else { panic!("should deny") };
    assert!(why.chars().all(|c| !c.is_control() && !p_ermit::text::is_bidi_mark(c)), "{why:?}");
    // a very long purpose is cut
    let mut h = holder("u", None);
    h.purpose = "p".repeat(100_000);
    let f = file(Mode::Warn, vec![h], &[], t(0));
    assert!(notice_text(Some(&f), "x", t(1), STALE).unwrap().len() < 800);
}

// --- enforce -----------------------------------------------------------------------------------------------------

fn denied(f: Option<&NoticeFile>, user: &str, g: &[&str], now: i64) -> bool {
    matches!(gate(f, user, &groups(g), t(now), STALE), Gate::Deny(_))
}

#[test]
fn enforce_denies_exactly_when_held_fresh_and_not_exempt() {
    let f = held(Mode::Enforce);
    assert!(denied(Some(&f), "stranger", &[], 10));
    assert!(denied(Some(&f), "stranger", &["users", "other"], 10));
    // allowed: holder, sharee, shared login
    for ok in ["user1", "user2", "shared01"] {
        assert!(!denied(Some(&f), ok, &[], 10), "{ok}");
    }
    // exempt: root, a member of an exempt group
    assert!(!denied(Some(&f), "root", &[], 10));
    assert!(!denied(Some(&f), "admin1", &["rt-admins"], 10));
    assert!(!denied(Some(&f), "admin1", &["x", "rt-admins"], 10));
    // warn never denies
    assert!(!denied(Some(&held(Mode::Warn)), "stranger", &[], 10));
}

#[test]
fn enforce_never_locks_anyone_out_when_the_state_is_not_known_or_not_held() {
    let f = held(Mode::Enforce);
    assert!(!denied(None, "stranger", &[], 10), "missing file");
    assert!(denied(Some(&f), "stranger", &[], 900), "exactly stale_after: still fresh");
    assert!(!denied(Some(&f), "stranger", &[], 901), "stale falls back to warn: a server outage must not lock people out");
    let free = file(Mode::Enforce, vec![], &[], t(0));
    assert!(!denied(Some(&free), "stranger", &[], 10));
    let over = file(Mode::Enforce, vec![holder("user1", Some(t(100)))], &["user1"], t(0));
    assert!(denied(Some(&over), "stranger", &[], 99));
    assert!(!denied(Some(&over), "stranger", &[], 100), "a holder whose end has passed counts as gone");
}

#[test]
fn the_denial_says_who_holds_it() {
    let Gate::Deny(why) = gate(Some(&held(Mode::Enforce)), "stranger", &[], t(1), STALE) else { panic!() };
    assert!(why.contains("Name of user1") && why.contains("latency tests"), "{why}");
}

// --- busy --------------------------------------------------------------------------------------------------------

#[test]
fn busy_free_held_and_unknown_have_their_own_exit_codes() {
    let free = file(Mode::Warn, vec![], &[], t(0));
    let b = busy(Some(&free), t(10), STALE, false);
    assert_eq!((b.code, b.stdout.as_str(), b.stderr.as_str()), (0, "", ""));
    let b = busy(Some(&held(Mode::Warn)), t(10), STALE, false);
    assert_eq!(b.code, 3);
    assert!(b.stdout.starts_with("reserved by Name of user1 (user1) since ") && !b.stdout.contains('\n'), "{:?}", b.stdout);
    assert!(b.stdout.ends_with(": latency tests"), "{:?}", b.stdout);
    let missing = busy(None, t(10), STALE, false);
    assert_eq!(missing.code, 4);
    assert!(missing.stdout.contains("unknown"));
    let stale = busy(Some(&held(Mode::Warn)), t(901), STALE, false);
    assert_eq!(stale.code, 4);
    assert!(stale.stdout.contains(&t(0).to_string()));
    assert_eq!(busy(Some(&held(Mode::Warn)), t(900), STALE, false).code, 3);
    // a free copy that is stale is unknown too: it may have been taken since
    assert_eq!(busy(Some(&free), t(901), STALE, false).code, 4);
    // a held holder whose end passed: free
    let over = file(Mode::Warn, vec![holder("a", Some(t(5)))], &["a"], t(0));
    assert_eq!(busy(Some(&over), t(10), STALE, false).code, 0);
}

#[test]
fn fail_open_turns_unknown_into_free_and_says_why_on_stderr() {
    for f in [None, Some(held(Mode::Warn))] {
        let now = if f.is_some() { 901 } else { 10 };
        let b = busy(f.as_ref(), t(now), STALE, true);
        assert_eq!((b.code, b.stdout.as_str()), (0, ""));
        assert!(b.stderr.contains("unknown"), "{}", b.stderr);
    }
    // held stays held
    assert_eq!(busy(Some(&held(Mode::Warn)), t(10), STALE, true).code, 3);
}

#[test]
fn exit_codes_never_mean_two_things() {
    let codes = [EXIT_FREE, EXIT_REFUSED, EXIT_USAGE, EXIT_HELD, EXIT_UNKNOWN];
    assert_eq!(codes, [0, 1, 2, 3, 4]);
}

#[test]
fn busy_from_the_servers_own_holders() {
    assert_eq!(busy_from_holders(&[]).code, 0);
    let b = busy_from_holders(&[holder("a", None), holder("b", None)]);
    assert_eq!(b.code, 3);
    assert!(b.stdout.contains("(a)") && b.stdout.contains("(b)") && !b.stdout.contains('\n'));
}

// --- the file ----------------------------------------------------------------------------------------------------

fn dir() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    d
}

#[test]
fn the_file_is_written_atomically_with_its_mode_and_read_back() {
    let d = dir();
    let f = held(Mode::Enforce);
    write_notice_file(d.path(), &f).unwrap();
    let path = d.path().join("reservation.json");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777, 0o644, "whatever the umask");
    assert_eq!(read_notice_file(&path).unwrap(), Some(f.clone()));
    let names: Vec<_> = std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names.len(), 1, "no temporary file is left: {names:?}");
    // a second write replaces it
    let g = file(Mode::Warn, vec![], &[], t(50));
    write_notice_file(d.path(), &g).unwrap();
    assert_eq!(read_notice_file(&path).unwrap(), Some(g));
    // the shape of the SPEC
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["mode"], "warn");
    assert!(v["fetched_at"].is_string() && v["holders"].is_array() && v["allowed_logins"].is_array() && v["exempt_groups"].is_array());
}

#[test]
fn a_missing_file_is_none_and_a_bad_file_is_refused_whole() {
    let d = dir();
    let path = d.path().join("reservation.json");
    assert_eq!(read_notice_file(&path).unwrap(), None);
    let good = serde_json::to_value(held(Mode::Warn)).unwrap();
    let write = |v: &serde_json::Value, mode: u32| {
        std::fs::write(&path, serde_json::to_vec(v).unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        read_notice_file(&path)
    };
    assert!(write(&good, 0o644).unwrap().is_some());
    assert!(write(&good, 0o600).unwrap().is_some());
    for m in [0o664, 0o666, 0o646] {
        assert!(write(&good, m).is_err(), "{m:o}: writable by group or others");
    }
    let mut bad: Vec<(&str, serde_json::Value)> = Vec::new();
    for (what, edit) in [
        ("version", json!({"schema_version": 2})),
        ("unknown field", json!({"extra": 1})),
        ("resource", json!({"resource": "BAD"})),
        ("mode", json!({"mode": "yell"})),
        ("holder text", json!({"holders": [{"login": "a", "name": "x\u{85}", "purpose": "", "since": "2027-01-01T00:00:00Z", "until": null}]})),
        ("holder bidi", json!({"holders": [{"login": "a", "name": "n", "purpose": "\u{202e}", "since": "2027-01-01T00:00:00Z", "until": null}]})),
        ("login", json!({"allowed_logins": ["a b"]})),
        ("group", json!({"exempt_groups": ["\u{85}"]})),
        ("time", json!({"fetched_at": "yesterday"})),
        ("holder unknown field", json!({"holders": [{"login": "a", "name": "n", "purpose": "", "since": "2027-01-01T00:00:00Z", "until": null, "x": 1}]})),
    ] {
        let mut v = good.clone();
        for (k, x) in edit.as_object().unwrap() {
            v[k] = x.clone();
        }
        bad.push((what, v));
    }
    for (what, v) in &bad {
        let e = write(v, 0o644).unwrap_err().to_string();
        assert!(e.contains("reservation.json"), "{what}: {e}");
        assert!(!e.contains('\u{85}') && !e.contains('\u{202e}'), "{what}: {e}");
    }
    // a repeated key is refused, whichever it takes
    std::fs::write(&path, br#"{"schema_version":1,"schema_version":1,"resource":"rt03"}"#).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(read_notice_file(&path).unwrap_err().to_string().contains("twice"));
    // not JSON, and too large
    std::fs::write(&path, b"not json").unwrap();
    assert!(read_notice_file(&path).is_err());
    std::fs::write(&path, vec![b' '; 2 * 1024 * 1024]).unwrap();
    assert!(read_notice_file(&path).is_err());
}

// --- the server's read model -------------------------------------------------------------------------------------

fn core() -> Core<TestStore> {
    let policy = Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() };
    let core = Core::new(new_store(), policy);
    let boss = Actor::new("boss", &["site-admins"], Surface::Cli);
    let def = |caps: serde_json::Value| {
        serde_json::from_value(json!({"id": "rt03", "kind": "realtime-host", "reserve_groups": ["rt-users"], "admin_groups": ["rt-admins"], "capacity": 3, "capabilities": caps})).unwrap()
    };
    core.create_resource(&boss, def(json!({"notice": {"mode": "enforce", "exempt_groups": ["ops", "rt-admins"]}})), t(0)).unwrap();
    let mut plain = def(json!({}));
    plain.id = "tool1".into();
    core.create_resource(&boss, plain, t(0)).unwrap();
    for (l, n) in [("user1", "User One"), ("user2", ""), ("user3", "User Three")] {
        core.see(l, n, "", &["rt-users".to_owned()], Surface::Web, t(0)).unwrap();
    }
    core
}

fn who(l: &str) -> Actor {
    Actor::new(l, &["rt-users"], Surface::Web)
}

#[test]
fn the_notice_body_follows_the_register() {
    let core = core();
    let free = core.notice("rt03", t(1)).unwrap();
    assert_eq!((free.schema_version, free.mode), (1, Mode::Enforce));
    assert!(free.holders.is_empty() && free.allowed_logins.is_empty());
    assert_eq!(free.exempt_groups, vec!["ops", "rt-admins", "site-admins"], "resource's and server's admin groups and the capability's own, once each");
    let r1 = core.reserve(&who("user1"), "rt03", "latency tests", None, t(2)).unwrap();
    core.reserve(&who("user2"), "rt03", "", Some(t(100)), t(3)).unwrap();
    core.share(&who("user1"), r1.id, &["user3".into()], t(4)).unwrap();
    // an adapter added a login: only the store (as `act` will) can set it
    core.store()
        .transaction(|tx| {
            let mut r = tx.reservation(r1.id)?.unwrap();
            r.logins = vec!["shared01".into()];
            tx.put_reservation(r)
        })
        .unwrap();
    let body = core.notice("rt03", t(10)).unwrap();
    assert_eq!(body.holders.iter().map(|h| h.login.as_str()).collect::<Vec<_>>(), vec!["user1", "user2"]);
    assert_eq!(body.holders[0].name, "User One");
    assert_eq!(body.holders[1].name, "user2", "no display name: the login");
    assert_eq!(body.holders[0].purpose, "latency tests");
    assert_eq!(body.allowed_logins, vec!["shared01", "user1", "user2", "user3"]);
    // a reservation whose end has come is no holder, even before the sweep ran
    let later = core.notice("rt03", t(100)).unwrap();
    assert_eq!(later.holders.len(), 1);
    assert_eq!(later.allowed_logins, vec!["shared01", "user1", "user3"]);
    // end to end: the file a host would write, and what it decides
    let f = NoticeFile::new(later, t(100));
    assert!(matches!(gate(Some(&f), "stranger", &[], t(101), STALE), Gate::Deny(_)));
    assert!(matches!(gate(Some(&f), "user3", &[], t(101), STALE), Gate::Allow));
    assert!(matches!(gate(Some(&f), "x", &groups(&["ops"]), t(101), STALE), Gate::Allow));
}

#[test]
fn the_etag_changes_exactly_when_what_a_host_shows_changes() {
    let core = core();
    let a = core.notice("rt03", t(1)).unwrap();
    assert_eq!(a.etag(), core.notice("rt03", t(2)).unwrap().etag(), "time alone changes nothing");
    assert!(a.etag().starts_with('"') && a.etag().ends_with('"') && a.etag().len() == 34);
    let r = core.reserve(&who("user1"), "rt03", "x", None, t(3)).unwrap();
    let b = core.notice("rt03", t(4)).unwrap();
    assert_ne!(a.etag(), b.etag());
    core.extend(&who("user1"), r.id, Some(t(500)), t(5)).unwrap();
    let c = core.notice("rt03", t(6)).unwrap();
    assert_ne!(b.etag(), c.etag(), "an end time is shown");
    core.release(&who("user1"), r.id, t(7)).unwrap();
    assert_eq!(a.etag(), core.notice("rt03", t(8)).unwrap().etag(), "free again, same as before");
}

#[test]
fn notice_needs_the_capability_and_the_resource() {
    let core = core();
    assert_eq!(core.notice("tool1", t(1)).unwrap_err().code(), Some(Code::Invalid));
    assert_eq!(core.notice("nope", t(1)).unwrap_err().code(), Some(Code::UnknownResource));
    // but who holds it can be asked of any resource (place busy)
    core.reserve(&who("user1"), "tool1", "", None, t(2)).unwrap();
    assert_eq!(busy_from_holders(&core.holders("tool1", t(3)).unwrap()).code, 3);
    assert_eq!(core.holders("nope", t(3)).unwrap_err().code(), Some(Code::UnknownResource));
}

#[test]
fn notice_settings_are_checked_when_the_resource_is_defined() {
    let core = core();
    let boss = Actor::new("boss", &["site-admins"], Surface::Cli);
    let mut caps_cases: BTreeMap<&str, serde_json::Value> = BTreeMap::new();
    caps_cases.insert("mode", json!({"mode": "yell"}));
    caps_cases.insert("mode type", json!({"mode": 1}));
    caps_cases.insert("unknown key", json!({"mod": "warn"}));
    caps_cases.insert("exempt type", json!({"exempt_groups": "ops"}));
    caps_cases.insert("exempt entry", json!({"exempt_groups": [1]}));
    caps_cases.insert("exempt name", json!({"exempt_groups": ["a b"]}));
    for (what, s) in caps_cases {
        let d = serde_json::from_value(json!({"id": "x1", "kind": "k", "capabilities": {"notice": s}})).unwrap();
        assert_eq!(core.create_resource(&boss, d, t(1)).unwrap_err().code(), Some(Code::Invalid), "{what}");
    }
    for (i, ok) in [json!({}), json!({"mode": "warn"}), json!({"mode": "enforce", "exempt_groups": []})].into_iter().enumerate() {
        let d = serde_json::from_value(json!({"id": format!("ok{i}"), "kind": "k", "capabilities": {"notice": ok}})).unwrap();
        core.create_resource(&boss, d, t(1)).unwrap();
    }
    // a notice without settings is a warn notice
    let d = serde_json::from_value(json!({"id": "x3", "kind": "k", "capabilities": {"notice": {}}})).unwrap();
    core.create_resource(&boss, d, t(1)).unwrap();
    assert_eq!(core.notice("x3", t(2)).unwrap().mode, Mode::Warn);
}
