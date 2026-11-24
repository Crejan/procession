// The core of SPEC 3 against the in-memory store: every row of the table in 3.3, capacity, expiry, events, and
// two people reserving at once. Time is a parameter, so nothing here sleeps.

use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use p_lace::model::{Actor, Credential, EventKind, ReleaseReason, Resource, ResourceDef, Surface};
use crate::{new_store, TestStore};
use p_lace::{Code, Core, Error, Policy, Store};
use serde_json::json;

const NOW: i64 = 1_800_000_000;

fn t(offset: i64) -> Timestamp {
    Timestamp::from_second(NOW + offset).unwrap()
}

fn code<T: std::fmt::Debug>(r: p_lace::Result<T>) -> Code {
    match r {
        Err(e) => e.code().unwrap_or_else(|| panic!("not a refusal: {e}")),
        Ok(v) => panic!("expected a refusal, got {v:?}"),
    }
}

fn policy() -> Policy {
    Policy { admin_groups: vec!["site-admins".into()], adapters: ["dcv".to_owned()].into(), ..Policy::default() }
}

fn def(id: &str, capacity: u32) -> ResourceDef {
    ResourceDef {
        id: id.into(),
        kind: "workstation".into(),
        name: None,
        labels: BTreeMap::new(),
        attributes: BTreeMap::new(),
        links: vec![],
        status: None,
        reserve_groups: vec!["users".into()],
        admin_groups: vec!["ws-admins".into()],
        capacity,
        capabilities: BTreeMap::new(),
    }
}

fn who(login: &str, groups: &[&str]) -> Actor {
    Actor::new(login, groups, Surface::Web)
}

fn root() -> Actor {
    let mut a = Actor::new("root", &[], Surface::Cli);
    a.is_root = true;
    a
}

fn site_admin() -> Actor {
    who("boss", &["site-admins"])
}

/// A core with resource `ws01` (capacity `cap`), and persons alice, bob, carol (in `users`) and dave (in nothing)
/// seen.
fn setup(cap: u32) -> Core<TestStore> {
    let core = Core::new(new_store(), policy());
    core.create_resource(&site_admin(), def("ws01", cap), t(0)).unwrap();
    for (l, g) in [("alice", "users"), ("bob", "users"), ("carol", "users"), ("dave", "other")] {
        core.see(l, l, &format!("{l}@example.org"), &[g.to_owned()], Surface::Web, t(0)).unwrap();
    }
    core
}

fn alice() -> Actor {
    who("alice", &["users"])
}
fn bob() -> Actor {
    who("bob", &["users"])
}

// --- reserve -------------------------------------------------------------------------------------------------

#[test]
fn reserve_by_a_person_in_reserve_groups() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "latency tests", None, t(1)).unwrap();
    assert_eq!((r.holder.as_str(), r.purpose.as_str(), r.since, r.until), ("alice", "latency tests", t(1), None));
    assert_eq!(r.id.get_version_num(), 7);
    assert_eq!(core.reservations("ws01").unwrap(), vec![r]);
}

#[test]
fn reserve_matrix_who_may() {
    // (actor, may)
    let cases: Vec<(Actor, bool)> = vec![
        (alice(), true),
        (who("x", &[]), false),
        (who("x", &["other"]), false),
        (who("x", &["ws-admins"]), true),   // administrator of this resource
        (who("x", &["site-admins"]), true), // administrator of the server
        (root(), true),
    ];
    for (actor, may) in cases {
        let core = setup(1);
        let got = core.reserve(&actor, "ws01", "", None, t(1));
        assert_eq!(got.is_ok(), may, "{actor:?}");
        if !may {
            assert_eq!(code(got), Code::NotAllowed);
        }
    }
}

#[test]
fn empty_reserve_groups_means_nobody_but_administrators() {
    let core = setup(1);
    let mut d = def("closed", 1);
    d.reserve_groups.clear();
    core.create_resource(&site_admin(), d, t(0)).unwrap();
    assert_eq!(code(core.reserve(&alice(), "closed", "", None, t(1))), Code::NotAllowed);
    assert!(core.reserve(&who("x", &["ws-admins"]), "closed", "", None, t(1)).is_ok());
}

#[test]
fn reserve_unknown_and_retired_resource() {
    let core = setup(1);
    assert_eq!(code(core.reserve(&alice(), "nope", "", None, t(1))), Code::UnknownResource);
    core.set_retired(&site_admin(), "ws01", true, t(1)).unwrap();
    assert_eq!(code(core.reserve(&alice(), "ws01", "", None, t(2))), Code::Retired);
    // not even an administrator
    assert_eq!(code(core.reserve(&site_admin(), "ws01", "", None, t(2))), Code::Retired);
}

#[test]
fn one_place_per_person_and_capacity() {
    let core = setup(1);
    core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(code(core.reserve(&alice(), "ws01", "", None, t(2))), Code::Held, "alice again");
    assert_eq!(code(core.reserve(&bob(), "ws01", "", None, t(2))), Code::Held, "exclusive, taken");

    let core = setup(2);
    core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(code(core.reserve(&alice(), "ws01", "", None, t(2))), Code::Held, "still one per person");
    core.reserve(&bob(), "ws01", "", None, t(2)).unwrap();
    assert_eq!(code(core.reserve(&who("carol", &["users"]), "ws01", "", None, t(3))), Code::Full);
    assert_eq!(core.reservations("ws01").unwrap().len(), 2);
}

#[test]
fn a_sharee_holds_nothing_and_may_reserve_another_place() {
    let core = setup(2);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    core.share(&alice(), r.id, &["bob".into()], t(2)).unwrap();
    assert!(core.reserve(&bob(), "ws01", "", None, t(3)).is_ok());
}

#[test]
fn until_rules() {
    let core = setup(5);
    let max = SignedDuration::from_hours(90 * 24);
    let now = t(10);
    for (i, (until, ok)) in [
        (now, false),
        (t(9), false),
        (t(11), true),
        (now.checked_add(max).unwrap(), true),
        (now.checked_add(max).unwrap().checked_add(SignedDuration::from_secs(1)).unwrap(), false),
    ]
    .into_iter()
    .enumerate()
    {
        let got = core.reserve(&who(&format!("p{i}"), &["users"]), "ws01", "", Some(until), now);
        assert_eq!(got.is_ok(), ok, "{until}");
        if !ok {
            assert_eq!(code(got), Code::Invalid);
        }
    }
}

#[test]
fn a_reservation_without_an_end_never_expires() {
    let core = setup(1);
    core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(core.expire(t(10 * 365 * 86400)).unwrap(), 0);
    assert_eq!(core.reservations("ws01").unwrap().len(), 1);
}

// --- expiry ----------------------------------------------------------------------------------------------------

#[test]
fn a_reservation_with_an_end_is_released_as_ended_by_the_server() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", Some(t(100)), t(1)).unwrap();
    assert_eq!(core.expire(t(99)).unwrap(), 0);
    assert_eq!(core.expire(t(100)).unwrap(), 1, "at the moment itself");
    assert!(core.reservations("ws01").unwrap().is_empty());
    let last = core.history("ws01").unwrap().pop().unwrap();
    assert_eq!((last.kind, last.reason, last.by.as_str(), last.surface), (EventKind::Released, Some(ReleaseReason::Ended), "server", Surface::Server));
    assert_eq!(last.reservation, Some(r.id));
}

#[test]
fn an_operation_never_sees_a_reservation_that_is_over() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", Some(t(100)), t(1)).unwrap();
    // before the 30-second sweep ran: bob reserves at t(100); alice's is released first, as ended
    assert!(core.reserve(&bob(), "ws01", "", None, t(100)).is_ok());
    // alice can reserve again after losing it, and extending the ended one is refused
    assert_eq!(code(core.extend(&alice(), r.id, None, t(101))), Code::UnknownReservation);
    let ended = core.history("ws01").unwrap().into_iter().filter(|e| e.reason == Some(ReleaseReason::Ended)).count();
    assert_eq!(ended, 1);
}

// --- extend ----------------------------------------------------------------------------------------------------

#[test]
fn extend_sets_moves_and_removes_the_end() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", Some(t(100)), t(1)).unwrap();
    assert_eq!(core.extend(&alice(), r.id, Some(t(500)), t(2)).unwrap().until, Some(t(500)));
    assert_eq!(core.extend(&alice(), r.id, None, t(3)).unwrap().until, None);
    assert_eq!(core.extend(&alice(), r.id, Some(t(900)), t(4)).unwrap().until, Some(t(900)));
    assert_eq!(code(core.extend(&alice(), r.id, Some(t(4)), t(4))), Code::Invalid);
    let far = t(4).checked_add(SignedDuration::from_hours(91 * 24)).unwrap();
    assert_eq!(code(core.extend(&alice(), r.id, Some(far), t(4))), Code::Invalid);
    assert_eq!(core.reservations("ws01").unwrap()[0].until, Some(t(900)), "refusals changed nothing");
}

#[test]
fn extend_who_may() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(code(core.extend(&bob(), r.id, Some(t(50)), t(2))), Code::NotAllowed);
    assert!(core.extend(&who("x", &["ws-admins"]), r.id, Some(t(50)), t(2)).is_ok());
    assert!(core.extend(&site_admin(), r.id, Some(t(60)), t(2)).is_ok());
    assert_eq!(code(core.extend(&alice(), uuid::Uuid::nil(), None, t(2))), Code::UnknownReservation);
}

// --- share / unshare -------------------------------------------------------------------------------------------

#[test]
fn share_and_unshare() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    let r2 = core.share(&alice(), r.id, &["bob".into(), "dave".into()], t(2)).unwrap();
    assert_eq!(r2.shared_with, vec!["bob", "dave"]);
    let before = core.history("ws01").unwrap().len();
    core.share(&alice(), r.id, &["bob".into()], t(3)).unwrap();
    assert_eq!(core.history("ws01").unwrap().len(), before, "nothing changed, no event");
    let r3 = core.unshare(&alice(), r.id, &["bob".into(), "nobody".into()], t(4)).unwrap();
    assert_eq!(r3.shared_with, vec!["dave"]);
    core.unshare(&alice(), r.id, &["bob".into()], t(5)).unwrap();
    assert_eq!(core.history("ws01").unwrap().len(), before + 1);
}

#[test]
fn share_refusals() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(code(core.share(&alice(), r.id, &["stranger".into()], t(2))), Code::UnknownPerson);
    assert_eq!(code(core.share(&alice(), r.id, &["alice".into()], t(2))), Code::Invalid);
    assert_eq!(code(core.share(&bob(), r.id, &["carol".into()], t(2))), Code::NotAllowed);
    assert_eq!(code(core.unshare(&bob(), r.id, &["carol".into()], t(2))), Code::NotAllowed);
    assert!(core.share(&site_admin(), r.id, &["carol".into()], t(2)).is_ok());
    // all or nothing: one unknown among known shares nothing
    let _ = core.share(&alice(), r.id, &["bob".into(), "stranger".into()], t(3));
    assert_eq!(core.reservations("ws01").unwrap()[0].shared_with, vec!["carol"]);
}

#[test]
fn the_start_report_names_old_rows_that_do_not_fit_and_changes_nothing() {
    let core = setup(2);
    let a = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    let b = core.reserve(&bob(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(core.unfit_logins().unwrap(), p_lace::views::UnfitLogins::default());
    // rows stored before the login rule
    let (_, mut tok) = p_lace::token::generate(p_lace::token::Scope::Person { login: "alice".into() }, "alice", t(1), None).unwrap();
    tok.scope = p_lace::token::Scope::Person { login: "x;reboot".into() };
    core.store()
        .transaction(|tx| {
            for login in ["x;reboot", "."] {
                let p = p_lace::model::Person { login: login.into(), name: String::new(), mail: String::new(), groups: vec![], groups_at: None, last_seen: t(0) };
                tx.put_person(p)?;
            }
            let mut a = tx.reservation(a.id)?.unwrap();
            a.shared_with = vec!["x;reboot".into(), "bob".into(), "..".into()];
            tx.put_reservation(a)?;
            let mut b = tx.reservation(b.id)?.unwrap();
            b.holder = "\u{1b}[2J".into();
            tx.put_reservation(b)?;
            tx.put_token(tok)
        })
        .unwrap();
    let rows = || (core.reservations("ws01").unwrap(), core.history("ws01").unwrap(), core.store().transaction(|tx| Ok((tx.person_logins()?, tx.tokens()?))).unwrap());
    let before = rows();
    let unfit = core.unfit_logins().unwrap();
    assert_eq!(unfit.persons, vec![".", "x;reboot"]);
    assert_eq!(unfit.holders, vec!["\u{1b}[2J"]);
    assert_eq!(unfit.sharees, vec!["x;reboot", ".."]);
    assert_eq!(unfit.person_tokens, vec!["x;reboot"]);
    assert_eq!(
        unfit.lines(),
        vec![
            "persons: 2 row(s) with a login that does not fit the login rule: . x;reboot",
            "holders: 1 row(s) with a login that does not fit the login rule: \\u{1b}[2J",
            "sharees: 2 row(s) with a login that does not fit the login rule: .. x;reboot",
            "person tokens: 1 row(s) with a login that does not fit the login rule: x;reboot",
        ]
    );
    assert_eq!(rows(), before, "the report reads only");
}

#[test]
fn share_limit() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    let many: Vec<String> = (0..33).map(|i| format!("p{i}")).collect();
    for m in &many {
        core.see(m, m, "", &[], Surface::Web, t(0)).unwrap();
    }
    assert_eq!(code(core.share(&alice(), r.id, &many, t(2))), Code::Invalid);
}

// --- hand over -------------------------------------------------------------------------------------------------

#[test]
fn hand_over_keeps_the_reservation_and_changes_the_holder() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "work", Some(t(900)), t(1)).unwrap();
    core.share(&alice(), r.id, &["bob".into(), "carol".into()], t(2)).unwrap();
    let h = core.hand_over(&alice(), r.id, "bob", t(3)).unwrap();
    assert_eq!((h.id, h.holder.as_str(), h.since, h.until, h.purpose.as_str()), (r.id, "bob", t(1), Some(t(900)), "work"));
    assert_eq!(h.shared_with, vec!["carol"], "the new holder is no sharee; the old holder is not one either");
    // alice holds nothing now and can reserve elsewhere / bob may release
    assert!(core.release(&bob(), r.id, t(4)).is_ok());
    let ev = core.history("ws01").unwrap().into_iter().find(|e| e.kind == EventKind::HandedOver).unwrap();
    assert_eq!((ev.by.as_str(), ev.detail.as_deref()), ("alice", Some("alice bob")));
}

#[test]
fn hand_over_refusals() {
    let core = setup(2);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    core.reserve(&bob(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(code(core.hand_over(&alice(), r.id, "dave", t(2))), Code::NotAllowed, "not in reserve_groups");
    assert_eq!(code(core.hand_over(&alice(), r.id, "stranger", t(2))), Code::UnknownPerson);
    assert_eq!(code(core.hand_over(&alice(), r.id, "bob", t(2))), Code::Held, "bob holds already");
    assert_eq!(code(core.hand_over(&alice(), r.id, "alice", t(2))), Code::Invalid);
    assert_eq!(code(core.hand_over(&who("carol", &["users"]), r.id, "carol", t(2))), Code::NotAllowed);
    assert!(core.hand_over(&site_admin(), r.id, "carol", t(2)).is_ok(), "an administrator may");
    assert_eq!(core.reservations("ws01").unwrap().iter().filter(|x| x.holder == "carol").count(), 1);
}

// --- release ---------------------------------------------------------------------------------------------------

#[test]
fn release_by_the_holder_and_by_an_administrator() {
    let core = setup(2);
    let a = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    let b = core.reserve(&bob(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(code(core.release(&who("carol", &["users"]), a.id, t(2))), Code::NotAllowed);
    assert_eq!(core.release(&alice(), a.id, t(2)).unwrap(), ReleaseReason::Holder);
    assert_eq!(core.release(&who("x", &["ws-admins"]), b.id, t(3)).unwrap(), ReleaseReason::Admin);
    assert_eq!(code(core.release(&alice(), a.id, t(4))), Code::UnknownReservation, "already gone");
    let evs: Vec<_> = core.history("ws01").unwrap().into_iter().filter(|e| e.kind == EventKind::Released).collect();
    assert_eq!(evs.len(), 2);
    assert_eq!((evs[1].by.as_str(), evs[1].reason), ("x", Some(ReleaseReason::Admin)), "recorded with who did it");
}

#[test]
fn an_administrator_releasing_their_own_is_a_holder_release() {
    let core = setup(1);
    let boss = site_admin();
    let r = core.reserve(&boss, "ws01", "", None, t(1)).unwrap();
    assert_eq!(core.release(&boss, r.id, t(2)).unwrap(), ReleaseReason::Holder);
}

#[test]
fn the_call_id_and_surface_are_recorded() {
    let core = setup(1);
    let mut agent = Actor::new("alice", &["users"], Surface::Mcp);
    agent.call_id = Some("call-123".into());
    core.reserve(&agent, "ws01", "", None, t(1)).unwrap();
    let e = &core.history("ws01").unwrap().into_iter().find(|e| e.kind == EventKind::Reserved).unwrap();
    assert_eq!((e.surface, e.call_id.as_deref(), e.by.as_str()), (Surface::Mcp, Some("call-123"), "alice"));
}

// --- adopt -----------------------------------------------------------------------------------------------------

#[test]
fn adopt_is_for_administrators_and_skips_reserve_groups() {
    let core = setup(1);
    assert_eq!(code(core.adopt(&alice(), "ws01", "alice", "", None, t(1))), Code::NotAllowed);
    // dave is in no reserve group, the seat holder "seatuser" was never seen: both fine for adopt
    let r = core.adopt(&site_admin(), "ws01", "seatuser", "found on the host", None, t(2)).unwrap();
    assert_eq!(r.holder, "seatuser");
    let ev = core.history("ws01").unwrap().into_iter().find(|e| e.kind == EventKind::Adopted).unwrap();
    assert_eq!((ev.by.as_str(), ev.detail.as_deref()), ("boss", Some("seatuser")));
    // the person is known afterwards
    core.release(&site_admin(), r.id, t(3)).unwrap();
    let r2 = core.reserve(&alice(), "ws01", "", None, t(4)).unwrap();
    assert!(core.share(&alice(), r2.id, &["seatuser".into()], t(5)).is_ok());
}

#[test]
fn adopt_keeps_the_other_rules_of_reserve() {
    let core = setup(1);
    core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert_eq!(code(core.adopt(&site_admin(), "ws01", "alice", "", None, t(2))), Code::Held);
    assert_eq!(code(core.adopt(&site_admin(), "ws01", "dave", "", None, t(2))), Code::Held, "exclusive resource is taken");
    let core = setup(1);
    core.set_retired(&site_admin(), "ws01", true, t(3)).unwrap();
    assert_eq!(code(core.adopt(&site_admin(), "ws01", "dave", "", None, t(4))), Code::Retired);
    let core = setup(1);
    assert_eq!(code(core.adopt(&site_admin(), "ws01", "dave", "", Some(t(0)), t(4))), Code::Invalid);
    assert_eq!(code(core.adopt(&site_admin(), "ws01", "bad login", "", None, t(4))), Code::Invalid);
}

// --- note ------------------------------------------------------------------------------------------------------

#[test]
fn edit_note() {
    let core = setup(1);
    core.edit_note(&alice(), "ws01", "new GPU driver", t(1)).unwrap();
    assert_eq!(core.resource("ws01").unwrap().note, "new GPU driver");
    core.edit_note(&who("x", &["ws-admins"]), "ws01", "", t(2)).unwrap();
    assert_eq!(code(core.edit_note(&who("dave", &["other"]), "ws01", "x", t(3))), Code::NotAllowed);
    assert_eq!(code(core.edit_note(&alice(), "ws01", &"x".repeat(201), t(3))), Code::Invalid);
    assert!(core.edit_note(&alice(), "ws01", &"x".repeat(200), t(3)).is_ok());
    assert_eq!(code(core.edit_note(&alice(), "nope", "", t(3))), Code::UnknownResource);
    assert_eq!(core.history("ws01").unwrap().iter().filter(|e| e.kind == EventKind::NoteEdited).count(), 3);
}

// --- resources of source ui ------------------------------------------------------------------------------------

#[test]
fn only_server_administrators_manage_ui_resources() {
    let core = Core::new(new_store(), policy());
    for who in [alice(), who("x", &["ws-admins"])] {
        assert_eq!(code(core.create_resource(&who, def("a", 1), t(0))), Code::NotAllowed);
    }
    let r = core.create_resource(&root(), def("a", 1), t(0)).unwrap();
    assert_eq!((r.source.as_str(), r.display_name()), ("ui", "a"));
    assert_eq!(code(core.create_resource(&site_admin(), def("a", 1), t(1))), Code::Invalid, "id exists");
    let mut d = def("a", 3);
    d.name = Some("Drill".into());
    assert_eq!(code(core.edit_resource(&alice(), d.clone(), t(2))), Code::NotAllowed);
    let e = core.edit_resource(&site_admin(), d, t(2)).unwrap();
    assert_eq!((e.display_name(), e.def.capacity), ("Drill", 3));
    assert_eq!(code(core.set_retired(&who("x", &["ws-admins"]), "a", true, t(3))), Code::NotAllowed);
}

#[test]
fn imported_resources_are_edited_only_by_their_import() {
    let store = new_store();
    store
        .transaction(|tx| {
            tx.put_resource(Resource { def: def("imp", 1), note: String::new(), source: "provisioning".into(), retired: None })
        })
        .unwrap();
    let core = Core::new(store, policy());
    assert_eq!(code(core.edit_resource(&site_admin(), def("imp", 2), t(1))), Code::NotAllowed);
    assert_eq!(code(core.set_retired(&site_admin(), "imp", true, t(1))), Code::NotAllowed);
    assert_eq!(code(core.set_retired(&site_admin(), "nope", true, t(1))), Code::UnknownResource);
    // but anyone who may reserve may still edit the note
    core.edit_note(&who("x", &["users"]), "imp", "hi", t(2)).unwrap();
}

#[test]
fn retiring_keeps_open_reservations_and_blocks_new_ones() {
    let core = setup(2);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    core.set_retired(&site_admin(), "ws01", true, t(2)).unwrap();
    assert_eq!(core.reservations("ws01").unwrap().len(), 1);
    assert_eq!(code(core.reserve(&bob(), "ws01", "", None, t(3))), Code::Retired);
    core.extend(&alice(), r.id, Some(t(50)), t(3)).unwrap();
    core.release(&alice(), r.id, t(4)).unwrap();
    core.set_retired(&site_admin(), "ws01", false, t(5)).unwrap();
    assert!(core.reserve(&bob(), "ws01", "", None, t(6)).is_ok());
}

#[test]
fn lowering_capacity_keeps_reservations_and_takes_no_new_one() {
    let core = setup(3);
    for p in ["alice", "bob", "carol"] {
        core.reserve(&who(p, &["users"]), "ws01", "", None, t(1)).unwrap();
    }
    core.edit_resource(&site_admin(), def("ws01", 1), t(2)).unwrap();
    assert_eq!(core.reservations("ws01").unwrap().len(), 3);
    assert_eq!(code(core.reserve(&who("dave", &["users"]), "ws01", "", None, t(3))), Code::Held);
}

#[test]
fn resource_definitions_are_validated() {
    let core = Core::new(new_store(), policy());
    type Break = Box<dyn Fn(&mut ResourceDef)>;
    let bad: Vec<(&str, Break)> = vec![
        ("id upper case", Box::new(|d| d.id = "WS01".into())),
        ("id empty", Box::new(|d| d.id = String::new())),
        ("id leading dot", Box::new(|d| d.id = ".x".into())),
        ("id too long", Box::new(|d| d.id = "a".repeat(64))),
        ("kind", Box::new(|d| d.kind = "a b".into())),
        ("name empty", Box::new(|d| d.name = Some(String::new()))),
        ("name long", Box::new(|d| d.name = Some("n".repeat(101)))),
        ("capacity 0", Box::new(|d| d.capacity = 0)),
        ("capacity huge", Box::new(|d| d.capacity = 1001)),
        ("group with space", Box::new(|d| d.reserve_groups = vec!["a b".into()])),
        ("admin group comma", Box::new(|d| d.admin_groups = vec!["a,b".into()])),
        ("unknown capability", Box::new(|d| { d.capabilities.insert("vnc".into(), json!({})); })),
        ("capability settings not an object", Box::new(|d| { d.capabilities.insert("notice".into(), json!("warn")); })),
        ("too many labels", Box::new(|d| d.labels = (0..33).map(|i| (format!("k{i}"), String::new())).collect())),
        ("attributes too deep", Box::new(|d| { d.attributes.insert("a".into(), json!([[[[[[[[[1]]]]]]]]])); })),
    ];
    for (what, f) in bad {
        let mut d = def("ok", 1);
        f(&mut d);
        assert_eq!(code(core.create_resource(&site_admin(), d, t(0))), Code::Invalid, "{what}");
    }
    let mut good = def("ok", 1);
    good.capabilities.insert("notice".into(), json!({"mode": "warn"}));
    good.capabilities.insert("dcv".into(), json!({"host": "ws01.example.org"}));
    assert!(core.create_resource(&site_admin(), good, t(0)).is_ok());
    assert!(core.history("nope").unwrap().is_empty());
}

#[test]
fn import_sources_may_not_be_ui() {
    assert!(p_lace::validate::import_source("provisioning").is_ok());
    assert!(p_lace::validate::import_source("ui").is_err());
    assert!(p_lace::validate::import_source("Bad Name").is_err());
}

// --- host token scope ------------------------------------------------------------------------------------------

fn host(login: &str, groups: &[&str], resource: &str) -> Actor {
    let mut a = Actor::new(login, groups, Surface::Host);
    a.credential = Credential::Host { resource: resource.into() };
    a
}

#[test]
fn a_host_token_reserves_and_releases_its_own_resource_only() {
    let core = setup(2);
    core.create_resource(&site_admin(), def("ws02", 1), t(0)).unwrap();
    let h = host("alice", &["users"], "ws01");
    let r = core.reserve(&h, "ws01", "from the host", None, t(1)).unwrap();
    assert_eq!(code(core.reserve(&host("alice", &["users"], "ws01"), "ws02", "", None, t(1))), Code::NotAllowed);
    assert_eq!(core.release(&h, r.id, t(2)).unwrap(), ReleaseReason::Holder);
    let ev = core.history("ws01").unwrap();
    assert!(ev.iter().filter(|e| e.kind != EventKind::ResourceCreated).all(|e| e.surface == Surface::Host));
}

#[test]
fn a_host_token_is_never_an_administrator_even_with_admin_groups() {
    let core = setup(2);
    let r = core.reserve(&bob(), "ws01", "", None, t(1)).unwrap();
    let h = host("mallory", &["site-admins", "ws-admins", "users"], "ws01");
    assert_eq!(code(core.release(&h, r.id, t(2))), Code::NotAllowed, "another's reservation");
    assert_eq!(code(core.extend(&h, r.id, None, t(2))), Code::NotAllowed);
    assert_eq!(code(core.share(&h, r.id, &["carol".into()], t(2))), Code::NotAllowed);
    assert_eq!(code(core.hand_over(&h, r.id, "carol", t(2))), Code::NotAllowed);
    assert_eq!(code(core.adopt(&h, "ws01", "carol", "", None, t(2))), Code::NotAllowed);
    assert_eq!(code(core.edit_note(&h, "ws01", "x", t(2))), Code::NotAllowed);
    assert_eq!(code(core.create_resource(&h, def("zz", 1), t(2))), Code::NotAllowed);
    // an admin group does not even let it reserve if it is not in reserve_groups
    assert_eq!(code(core.reserve(&host("m", &["site-admins"], "ws01"), "ws01", "", None, t(2))), Code::NotAllowed);
}

// --- strings from outside --------------------------------------------------------------------------------------

#[test]
fn control_characters_and_bidirectional_marks_are_refused_everywhere_and_never_echoed() {
    let c1 = "\u{85}";
    let bidi = "\u{202e}";
    for bad in [c1, bidi, "\u{7}", "a\nb"] {
        let core = setup(1);
        let s = format!("x{bad}y");
        let r = core.reserve(&alice(), "ws01", &s, None, t(1));
        assert_eq!(code(r.clone()), Code::Invalid);
        let msg = r.unwrap_err().to_string();
        assert!(!msg.contains(bad) && !msg.contains("xy"), "{msg}");
        assert_eq!(code(core.edit_note(&alice(), "ws01", &s, t(1))), Code::Invalid);
        assert_eq!(code(core.see(&s, "n", "m", &[], Surface::Web, t(1)).map(|()| 0)), Code::Invalid);
        assert_eq!(code(core.see("l", &s, "m", &[], Surface::Web, t(1)).map(|()| 0)), Code::Invalid);
        assert_eq!(code(core.see("l", "n", &s, &[], Surface::Web, t(1)).map(|()| 0)), Code::Invalid);
        assert_eq!(code(core.see("l", "n", "m", std::slice::from_ref(&s), Surface::Web, t(1)).map(|()| 0)), Code::Invalid);
        let mut d = def("zz", 1);
        d.name = Some(s.clone());
        assert_eq!(code(core.create_resource(&site_admin(), d, t(1))), Code::Invalid);
        let mut d = def("zz", 1);
        d.labels.insert("k".into(), s.clone());
        assert_eq!(code(core.create_resource(&site_admin(), d, t(1))), Code::Invalid);
        let mut d = def("zz", 1);
        d.attributes.insert("deep".into(), json!({"a": [s.clone()]}));
        assert_eq!(code(core.create_resource(&site_admin(), d, t(1))), Code::Invalid);
        let mut d = def("zz", 1);
        d.capabilities.insert("notice".into(), json!({"mode": s.clone()}));
        assert_eq!(code(core.create_resource(&site_admin(), d, t(1))), Code::Invalid);
        let rsv = core.reserve(&alice(), "ws01", "", None, t(2)).unwrap();
        assert_eq!(code(core.share(&alice(), rsv.id, std::slice::from_ref(&s), t(2))), Code::Invalid);
        assert_eq!(code(core.hand_over(&alice(), rsv.id, &s, t(2))), Code::Invalid);
        assert_eq!(code(core.adopt(&site_admin(), "ws01", &s, "", None, t(2))), Code::Invalid);
        for e in core.history("ws01").unwrap() {
            for text in [e.by.clone(), e.detail.clone().unwrap_or_default()] {
                assert!(p_ermit::text::check(&text).is_ok(), "history holds clean text");
            }
        }
    }
}

#[test]
fn characters_are_counted_not_bytes() {
    let core = setup(1);
    let purpose = "ä".repeat(200);
    assert!(core.reserve(&alice(), "ws01", &purpose, None, t(1)).is_ok());
}

// --- atomicity, concurrency ---------------------------------------------------------------------------------

#[test]
fn a_refused_operation_writes_nothing() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    let before = core.history("ws01").unwrap();
    let _ = core.share(&alice(), r.id, &["bob".into(), "stranger".into()], t(2));
    let _ = core.reserve(&bob(), "ws01", "", None, t(2));
    let _ = core.hand_over(&alice(), r.id, "dave", t(2));
    assert_eq!(core.history("ws01").unwrap(), before);
    assert!(core.reservations("ws01").unwrap()[0].shared_with.is_empty());
}

#[test]
fn a_failed_transaction_keeps_none_of_its_writes() {
    let store = new_store();
    let res = Resource { def: def("a", 1), note: String::new(), source: "ui".into(), retired: None };
    let out: p_lace::Result<()> = store.transaction(|tx| {
        tx.put_resource(res.clone())?;
        Err(Error::Storage("boom".into()))
    });
    assert!(out.is_err());
    assert!(store.transaction(|tx| tx.resource("a")).unwrap().is_none());
}

#[test]
fn the_store_refuses_a_second_open_reservation_of_one_holder() {
    // the second line behind the checks (the partial unique index of the SPEC)
    let store = new_store();
    let mk = |n: u128| p_lace::model::Reservation {
        id: uuid::Uuid::from_u128(n),
        resource: "a".into(),
        holder: "alice".into(),
        purpose: String::new(),
        since: t(0),
        until: None,
        shared_with: vec![],
        logins: vec![],
    };
    let res = Resource { def: def("a", 1), note: String::new(), source: "ui".into(), retired: None };
    store.transaction(|tx| tx.put_resource(res.clone())).unwrap();
    store.transaction(|tx| tx.put_reservation(mk(1))).unwrap();
    assert_eq!(code(store.transaction(|tx| tx.put_reservation(mk(2)))), Code::Held);
    store.transaction(|tx| tx.put_reservation(mk(1))).unwrap(); // replacing itself is fine
}

#[test]
fn many_people_reserving_at_once_get_exactly_capacity() {
    for cap in [1_u32, 3] {
        let core = Arc::new(setup(cap));
        let people: Vec<String> = (0..24).map(|i| format!("u{i}")).collect();
        let handles: Vec<_> = people
            .into_iter()
            .map(|p| {
                let core = Arc::clone(&core);
                std::thread::spawn(move || core.reserve(&who(&p, &["users"]), "ws01", "", None, t(1)))
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let ok = results.iter().filter(|r| r.is_ok()).count();
        assert_eq!(ok, cap as usize);
        let refused: Vec<Code> = results.into_iter().filter_map(|r| r.err()).map(|e| e.code().unwrap()).collect();
        let expect = if cap == 1 { Code::Held } else { Code::Full };
        assert!(refused.iter().all(|c| *c == expect), "{refused:?}");
        assert_eq!(core.reservations("ws01").unwrap().len(), cap as usize);
        let reserved = core.history("ws01").unwrap().iter().filter(|e| e.kind == EventKind::Reserved).count();
        assert_eq!(reserved, cap as usize, "one event per reservation");
    }
}

#[test]
fn one_person_pressing_reserve_many_times_at_once_gets_one() {
    let core = Arc::new(setup(5));
    let handles: Vec<_> = (0..16)
        .map(|_| {
            let core = Arc::clone(&core);
            std::thread::spawn(move || core.reserve(&alice(), "ws01", "", None, t(1)).is_ok())
        })
        .collect();
    let ok = handles.into_iter().map(|h| h.join().unwrap()).filter(|b| *b).count();
    assert_eq!(ok, 1);
}

#[test]
fn event_sequence_numbers_run_from_one_without_gaps() {
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    core.extend(&alice(), r.id, Some(t(9)), t(2)).unwrap();
    core.release(&alice(), r.id, t(3)).unwrap();
    let seqs: Vec<u64> = core.history("ws01").unwrap().iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![1, 2, 3, 4]); // created, reserved, extended, released
    assert!(core.history("ws01").unwrap().windows(2).all(|w| w[0].at <= w[1].at));
}

// --- owner's decisions: person tokens, age of cached groups -------------------------------------------------------

fn person_token(login: &str, groups: &[&str]) -> Actor {
    let mut a = Actor::new(login, groups, Surface::Api);
    a.credential = Credential::PersonToken;
    a
}

#[test]
fn a_person_token_never_satisfies_admin_groups() {
    let core = setup(2);
    let r = core.reserve(&bob(), "ws01", "", None, t(1)).unwrap();
    let tok = person_token("alice", &["users", "ws-admins", "site-admins"]);
    assert_eq!(code(core.release(&tok, r.id, t(2))), Code::NotAllowed, "no release of another's");
    assert_eq!(code(core.extend(&tok, r.id, None, t(2))), Code::NotAllowed);
    assert_eq!(code(core.share(&tok, r.id, &["carol".into()], t(2))), Code::NotAllowed);
    assert_eq!(code(core.hand_over(&tok, r.id, "carol", t(2))), Code::NotAllowed);
    assert_eq!(code(core.adopt(&tok, "ws01", "carol", "", None, t(2))), Code::NotAllowed);
    assert_eq!(code(core.create_resource(&tok, def("zz", 1), t(2))), Code::NotAllowed);
    // it is not even an administrator for reserve_groups: only the group `users` counts
    let admin_only = person_token("dave", &["ws-admins", "site-admins"]);
    assert_eq!(code(core.reserve(&admin_only, "ws01", "", None, t(2))), Code::NotAllowed);
    // but for what a person may do with the groups that count, it is the person
    let mine = core.reserve(&tok, "ws01", "via token", None, t(3)).unwrap();
    core.extend(&tok, mine.id, Some(t(900)), t(4)).unwrap();
    core.share(&tok, mine.id, &["carol".into()], t(5)).unwrap();
    assert_eq!(core.release(&tok, mine.id, t(6)).unwrap(), ReleaseReason::Holder);
    core.edit_note(&tok, "ws01", "note", t(7)).unwrap();
}

#[test]
fn hand_over_needs_groups_asserted_at_most_the_max_age_ago() {
    let week = 7 * 24 * 3600;
    let core = setup(1); // everyone seen through the proxy at t(0)
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    // exactly the age bound is still fine
    assert!(core.hand_over(&alice(), r.id, "bob", t(week)).is_ok());
    let r = core.reservations("ws01").unwrap().pop().unwrap();
    // one second more: refused, with a message that says what to do
    let e = core.hand_over(&bob(), r.id, "carol", t(week + 1)).unwrap_err();
    assert_eq!(e.code(), Some(Code::NotAllowed));
    assert!(e.to_string().contains("visit once"), "{e}");
    // the administrator's path: release, then adopt (adopt does not look at groups)
    core.release(&site_admin(), r.id, t(week + 2)).unwrap();
    assert!(core.adopt(&site_admin(), "ws01", "carol", "", None, t(week + 3)).is_ok());
    // after a visit through the proxy the person qualifies again
    let core = setup(1);
    let r = core.reserve(&alice(), "ws01", "", None, t(1)).unwrap();
    assert!(core.hand_over(&alice(), r.id, "bob", t(week + 100)).is_err());
    core.see("bob", "bob", "", &["users".to_owned()], Surface::Web, t(week + 100)).unwrap();
    assert!(core.hand_over(&alice(), r.id, "bob", t(week + 101)).is_ok());
}

#[test]
fn only_the_proxy_and_the_socket_assert_groups_into_the_cache() {
    let core = setup(1);
    // a host names a person it never saw: recorded, but with no groups and no assertion time
    core.see("newcomer", "", "", &["users".to_owned()], Surface::Host, t(1)).unwrap();
    let r = core.reserve(&alice(), "ws01", "", None, t(2)).unwrap();
    assert_eq!(code(core.hand_over(&alice(), r.id, "newcomer", t(3))), Code::NotAllowed, "groups never asserted by the proxy");
    // a host's assertion about a known person does not refresh their groups
    let week = 7 * 24 * 3600;
    core.see("bob", "", "", &["users".to_owned()], Surface::Host, t(week + 50)).unwrap();
    assert_eq!(code(core.hand_over(&alice(), r.id, "bob", t(week + 60))), Code::NotAllowed);
    // an agent's delegation groups do not either; the local socket does
    core.see("bob", "", "", &["users".to_owned()], Surface::Mcp, t(week + 70)).unwrap();
    assert_eq!(code(core.hand_over(&alice(), r.id, "bob", t(week + 80))), Code::NotAllowed);
    core.see("bob", "bob", "", &["users".to_owned()], Surface::Cli, t(week + 90)).unwrap();
    assert!(core.hand_over(&alice(), r.id, "bob", t(week + 95)).is_ok());
}
