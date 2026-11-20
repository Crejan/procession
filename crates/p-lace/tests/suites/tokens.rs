// Tokens as operations of the core (SPEC 5.3), against whichever store includes this file.

use crate::{new_store, TestStore};
use jiff::Timestamp;
use p_lace::model::{Actor, Credential, Surface};
use p_lace::token::Scope;
use p_lace::{Code, Core, Policy};
use serde_json::json;

fn t(offset: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + offset).unwrap()
}

fn code<T: std::fmt::Debug>(r: p_lace::Result<T>) -> Code {
    match r {
        Err(e) => e.code().unwrap_or_else(|| panic!("not a refusal: {e}")),
        Ok(v) => panic!("expected a refusal, got {v:?}"),
    }
}

fn core() -> Core<TestStore> {
    let core = Core::new(new_store(), Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() });
    core.create_resource(&boss(), serde_json::from_value(json!({"id": "ws01", "kind": "k"})).unwrap(), t(0)).unwrap();
    for l in ["alice", "bob"] {
        core.see(l, l, "", &["users".to_owned()], Surface::Web, t(0)).unwrap();
    }
    core
}

fn boss() -> Actor {
    Actor::new("boss", &["site-admins"], Surface::Cli)
}
fn alice() -> Actor {
    Actor::new("alice", &["users"], Surface::Web)
}
fn bob() -> Actor {
    Actor::new("bob", &["users"], Surface::Web)
}
fn person(login: &str) -> Scope {
    Scope::Person { login: login.into() }
}
fn host(r: &str) -> Scope {
    Scope::Host { resource: r.into() }
}

#[test]
fn who_may_make_which_token() {
    let core = core();
    let (secret, rec) = core.token_create(&boss(), Scope::Read, None, t(1)).unwrap();
    assert!(secret.starts_with("place_") && rec.created_by == "boss");
    core.token_create(&boss(), host("ws01"), Some(t(100)), t(1)).unwrap();
    core.token_create(&alice(), person("alice"), None, t(1)).unwrap();
    assert_eq!(code(core.token_create(&alice(), Scope::Read, None, t(1))), Code::NotAllowed);
    assert_eq!(code(core.token_create(&alice(), host("ws01"), None, t(1))), Code::NotAllowed);
    assert_eq!(code(core.token_create(&alice(), person("bob"), None, t(1))), Code::NotAllowed);
    assert_eq!(code(core.token_create(&boss(), person("alice"), None, t(1))), Code::NotAllowed, "not even an administrator makes one for another");
    assert_eq!(code(core.token_create(&boss(), host("nope"), None, t(1))), Code::UnknownResource);
    assert_eq!(code(core.token_create(&boss(), Scope::Read, Some(t(1)), t(1))), Code::Invalid, "an end that is not in the future");
    assert_eq!(code(core.token_create(&boss(), person("a b"), None, t(1))), Code::NotAllowed);
}

#[test]
fn a_token_cannot_manage_tokens() {
    let core = core();
    let mut person_token = Actor::new("boss", &["site-admins"], Surface::Api);
    person_token.credential = Credential::PersonToken;
    let mut host_token = Actor::new("boss", &["site-admins"], Surface::Host);
    host_token.credential = Credential::Host { resource: "ws01".into() };
    let agent = Actor::new("boss", &["site-admins"], Surface::Mcp);
    for who in [person_token, host_token, agent] {
        assert_eq!(code(core.token_create(&who, Scope::Read, None, t(1))), Code::NotAllowed, "{who:?}");
        assert_eq!(code(core.token_list(&who)), Code::NotAllowed);
        assert_eq!(code(core.token_revoke(&who, "x")), Code::NotAllowed);
    }
}

#[test]
fn list_and_revoke_follow_ownership() {
    let core = core();
    let (_, r) = core.token_create(&boss(), Scope::Read, None, t(1)).unwrap();
    let (_, h) = core.token_create(&boss(), host("ws01"), None, t(1)).unwrap();
    let (_, a) = core.token_create(&alice(), person("alice"), None, t(1)).unwrap();
    let (_, b) = core.token_create(&bob(), person("bob"), None, t(1)).unwrap();
    assert_eq!(core.token_list(&boss()).unwrap().len(), 4);
    let mine = core.token_list(&alice()).unwrap();
    assert_eq!(mine.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), vec![a.id.as_str()]);
    assert_eq!(mine[0].groups_as_of, Some(t(0)), "the groups the token would act with, as of the last proxy visit");
    assert_eq!(code(core.token_revoke(&alice(), &b.id)), Code::NotAllowed);
    assert_eq!(code(core.token_revoke(&alice(), &r.id)), Code::NotAllowed);
    assert_eq!(code(core.token_revoke(&alice(), "nonexistent")), Code::UnknownResource);
    core.token_revoke(&alice(), &a.id).unwrap();
    core.token_revoke(&boss(), &b.id).unwrap();
    core.token_revoke(&boss(), &h.id).unwrap();
    assert_eq!(core.token_list(&boss()).unwrap().len(), 1);
}

#[test]
fn a_presented_token_is_found_until_it_expires_or_is_revoked() {
    let core = core();
    let (s1, r1) = core.token_create(&boss(), Scope::Read, None, t(1)).unwrap();
    let (s2, _) = core.token_create(&boss(), host("ws01"), Some(t(100)), t(1)).unwrap();
    assert_eq!(core.token_authenticate(&s1, t(5)).unwrap().unwrap().scope, Scope::Read);
    assert_eq!(core.token_authenticate(&s2, t(99)).unwrap().unwrap().scope, host("ws01"));
    assert!(core.token_authenticate(&s2, t(100)).unwrap().is_none(), "expired");
    assert!(core.token_authenticate("place_nonsense", t(5)).unwrap().is_none());
    assert!(core.token_authenticate("", t(5)).unwrap().is_none());
    core.token_revoke(&boss(), &r1.id).unwrap();
    assert!(core.token_authenticate(&s1, t(5)).unwrap().is_none(), "revoked");
}

#[test]
fn a_person_token_acts_as_its_owner_with_recent_groups_and_never_as_an_administrator() {
    let core = core();
    let week = 7 * 24 * 3600;
    let a = core.person_token_actor("alice", t(10)).unwrap().unwrap();
    assert_eq!((a.login.as_str(), a.groups.clone(), a.credential.clone(), a.can_administer()), ("alice", vec!["users".to_owned()], Credential::PersonToken, false));
    let old = core.person_token_actor("alice", t(week + 1)).unwrap().unwrap();
    assert!(old.groups.is_empty(), "the groups are older than the bound: a person in no group");
    assert!(core.person_token_actor("stranger", t(10)).unwrap().is_none());
}
