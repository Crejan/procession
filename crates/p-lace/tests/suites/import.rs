// SPEC section 4 against the in-memory store: parse, plan, apply, `--check`, all or nothing.

use jiff::Timestamp;
use p_lace::import::{parse, ImportFile, MAX_IMPORT_BYTES};
use p_lace::model::{Actor, Credential, EventKind, Surface};
use crate::{new_store, TestStore};
use p_lace::{Code, Core, Policy};
use serde_json::{json, Value};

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
    let policy = Policy { admin_groups: vec!["site-admins".into()], adapters: ["dcv".to_owned()].into(), ..Policy::default() };
    Core::new(new_store(), policy)
}

fn admin() -> Actor {
    Actor::new("provisioner", &["site-admins"], Surface::Cli)
}

fn user(login: &str) -> Actor {
    Actor::new(login, &["users"], Surface::Web)
}

fn file(source: &str, resources: &Value) -> ImportFile {
    parse(json!({"schema_version": 1, "source": source, "resources": resources}).to_string().as_bytes()).unwrap()
}

fn spec_example() -> Value {
    json!([
        {
            "id": "ws01", "kind": "workstation", "name": "Workstation 01", "labels": {"room": "r101"},
            "attributes": {"cpu": "16 cores", "memory_gib": 128, "gpus": ["GPU model A"]},
            "links": [{"title": "Dashboard", "url": "https://grafana.example.org/d/node?var-host={{ id }}"}],
            "status": {"query": "up{instance=\"{{ id }}.example.org:9100\"}"},
            "reserve_groups": ["ws-users"], "admin_groups": ["ws-admins"], "capacity": 1,
            "capabilities": {"notice": {"mode": "warn"},
                "dcv": {"host": "ws01.example.org", "sessions": ["gnome-classic", "kde"], "accounts": ["shared01"]}}
        },
        {"id": "rt03", "kind": "realtime-host", "reserve_groups": ["rt-users"], "capabilities": {"notice": {"mode": "enforce"}}},
        {"id": "drill1", "kind": "tool", "reserve_groups": ["workshop"]}
    ])
}

fn ids(core: &Core<TestStore>) -> Vec<(String, bool)> {
    ["ws01", "rt03", "drill1", "a", "b", "c", "ui1"]
        .iter()
        .filter_map(|id| core.resource(id).ok())
        .map(|r| (r.def.id.clone(), r.retired.is_some()))
        .collect()
}

// --- parse -----------------------------------------------------------------------------------------------------

#[test]
fn the_example_of_the_spec_parses_and_applies() {
    let core = core();
    let f = file("provisioning", &spec_example());
    let plan = core.import(&admin(), &f, false, t(0)).unwrap();
    assert_eq!(plan.created, vec!["ws01", "rt03", "drill1"]);
    assert!(plan.changed.is_empty() && plan.retired.is_empty() && plan.unretired.is_empty());
    let ws = core.resource("ws01").unwrap();
    assert_eq!((ws.source.as_str(), ws.display_name(), ws.def.capacity), ("provisioning", "Workstation 01", 1));
    assert_eq!(ws.def.capabilities["dcv"]["sessions"], json!(["gnome-classic", "kde"]));
    assert_eq!(core.resource("drill1").unwrap().display_name(), "drill1", "name defaults to the id");
    assert_eq!(core.resource("drill1").unwrap().def.capacity, 1);
    let ev = core.history("ws01").unwrap();
    assert_eq!((ev[0].kind, ev[0].by.as_str(), ev[0].surface), (EventKind::ResourceCreated, "provisioner", Surface::Cli));
}

#[test]
fn parse_refuses_what_it_must() {
    let ok = |v: Value| parse(v.to_string().as_bytes());
    let base = || json!({"schema_version": 1, "source": "p", "resources": []});
    assert!(ok(base()).is_ok());
    let mut v = base();
    v["extra"] = json!(1);
    assert_eq!(code(ok(v)), Code::Invalid, "unknown top-level field");
    let mut v = base();
    v["schema_version"] = json!(2);
    assert_eq!(code(ok(v)), Code::Invalid);
    for source in ["ui", "Bad", "", "a b"] {
        let mut v = base();
        v["source"] = json!(source);
        assert_eq!(code(ok(v)), Code::Invalid, "{source}");
    }
    // a typo in reserve_groups must not be ignored
    let v = json!({"schema_version": 1, "source": "p", "resources": [{"id": "a", "kind": "k", "reserve_group": ["x"]}]});
    assert_eq!(code(ok(v)), Code::Invalid);
    let v = json!({"schema_version": 1, "source": "p", "resources": [{"id": "a", "kind": "k", "links": [{"title": "t", "url": "u", "x": 1}]}]});
    assert_eq!(code(ok(v)), Code::Invalid, "unknown field in a link");
    let v = json!({"schema_version": 1, "source": "p", "resources": [{"id": "a"}]});
    assert_eq!(code(ok(v)), Code::Invalid, "kind is required");
    assert_eq!(code(parse(b"not json")), Code::Invalid);
    assert_eq!(code(parse(b"{\"schema_version\":1,\"source\":\"p\",\"resources\":[]} x")), Code::Invalid, "trailing text");
    assert_eq!(code(parse(&[0xff, 0xfe])), Code::Invalid, "not UTF-8");
    assert_eq!(code(parse(&vec![b' '; MAX_IMPORT_BYTES + 1])), Code::Invalid, "too large");
}

#[test]
fn a_repeated_key_is_refused_at_every_depth_and_the_error_says_where_not_what() {
    let docs = [
        r#"{"schema_version":1,"schema_version":1,"source":"p","resources":[]}"#,
        r#"{"schema_version":1,"source":"p","resources":[{"id":"a","kind":"k","id":"b"}]}"#,
        r#"{"schema_version":1,"source":"p","resources":[{"id":"a","kind":"k","attributes":{"x":1,"x":2}}]}"#,
        r#"{"schema_version":1,"source":"p","resources":[{"id":"a","kind":"k","capabilities":{"notice":{"mode":"warn","mode":"enforce"}}}]}"#,
        r#"{"schema_version":1,"source":"p","resources":[{"id":"a","kind":"k","labels":{"room":"SECRETVALUE","room":"x"}}]}"#,
    ];
    for d in docs {
        let e = parse(d.as_bytes()).unwrap_err();
        assert_eq!(e.code(), Some(Code::Invalid), "{d}");
        let msg = e.to_string();
        assert!(msg.contains("twice"), "{msg}");
        assert!(!msg.contains("SECRETVALUE"), "{msg}");
    }
}

// --- apply, plan -----------------------------------------------------------------------------------------------

#[test]
fn importing_the_same_file_again_changes_nothing() {
    let core = core();
    let f = file("provisioning", &spec_example());
    core.import(&admin(), &f, false, t(0)).unwrap();
    let before = core.history("ws01").unwrap();
    let plan = core.import(&admin(), &f, false, t(1)).unwrap();
    assert_eq!((plan.created.len(), plan.changed.len(), plan.retired.len(), plan.unretired.len(), plan.unchanged), (0, 0, 0, 0, 3));
    assert_eq!(core.history("ws01").unwrap(), before);
}

#[test]
fn a_changed_resource_names_its_fields_and_keeps_note_and_reservations() {
    let core = core();
    core.import(&admin(), &file("p", &spec_example()), false, t(0)).unwrap();
    core.see("alice", "A", "", &["ws-users".to_owned()], Surface::Web, t(0)).unwrap();
    core.edit_note(&Actor::new("alice", &["ws-users"], Surface::Web), "ws01", "new driver", t(1)).unwrap();
    let r = core.reserve(&Actor::new("alice", &["ws-users"], Surface::Web), "ws01", "work", None, t(2)).unwrap();
    let mut res = spec_example();
    res[0]["capacity"] = json!(2);
    res[0]["labels"] = json!({"room": "r102"});
    res[0]["capabilities"]["notice"]["mode"] = json!("enforce");
    let plan = core.import(&admin(), &file("p", &res), false, t(3)).unwrap();
    assert_eq!(plan.changed.len(), 1);
    assert_eq!(plan.changed[0].id, "ws01");
    assert_eq!(plan.changed[0].fields, vec!["labels", "capacity", "capabilities"]);
    assert_eq!(plan.unchanged, 2);
    let ws = core.resource("ws01").unwrap();
    assert_eq!((ws.note.as_str(), ws.def.capacity), ("new driver", 2));
    assert_eq!(core.reservations("ws01").unwrap(), vec![r]);
    let last = core.history("ws01").unwrap().pop().unwrap();
    assert_eq!((last.kind, last.detail.as_deref()), (EventKind::ResourceEdited, Some("labels capacity capabilities")));
}

#[test]
fn a_resource_missing_from_the_file_is_retired_and_comes_back_un_retired() {
    let core = core();
    core.import(&admin(), &file("p", &spec_example()), false, t(0)).unwrap();
    core.see("alice", "A", "", &["workshop".to_owned()], Surface::Web, t(0)).unwrap();
    let r = core.reserve(&Actor::new("alice", &["workshop"], Surface::Web), "drill1", "", None, t(1)).unwrap();
    let mut two = spec_example();
    two.as_array_mut().unwrap().pop();
    let plan = core.import(&admin(), &file("p", &two), false, t(2)).unwrap();
    assert_eq!((plan.retired.clone(), plan.unchanged), (vec!["drill1".to_owned()], 2));
    assert_eq!(core.resource("drill1").unwrap().retired, Some(t(2)));
    assert_eq!(core.reservations("drill1").unwrap(), vec![r], "open reservation kept");
    // a second import of the same smaller file retires nothing more
    let plan = core.import(&admin(), &file("p", &two), false, t(3)).unwrap();
    assert!(plan.retired.is_empty());
    assert_eq!(core.resource("drill1").unwrap().retired, Some(t(2)), "retirement time not moved");
    // and it comes back
    let plan = core.import(&admin(), &file("p", &spec_example()), false, t(4)).unwrap();
    assert_eq!((plan.unretired.clone(), plan.changed.len()), (vec!["drill1".to_owned()], 0));
    assert_eq!(core.resource("drill1").unwrap().retired, None);
    let kinds: Vec<_> = core.history("drill1").unwrap().iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![EventKind::ResourceCreated, EventKind::Reserved, EventKind::ResourceRetired, EventKind::ResourceUnretired]
    );
}

#[test]
fn other_sources_and_ui_are_not_touched() {
    let core = core();
    core.import(&admin(), &file("p", &json!([{"id": "a", "kind": "k"}])), false, t(0)).unwrap();
    core.import(&admin(), &file("q", &json!([{"id": "b", "kind": "k"}])), false, t(0)).unwrap();
    let ui = serde_json::from_value(json!({"id": "ui1", "kind": "tool"})).unwrap();
    core.create_resource(&admin(), ui, t(0)).unwrap();
    // p now has an empty file: only a is retired
    let plan = core.import(&admin(), &file("p", &json!([])), false, t(1)).unwrap();
    assert_eq!(plan.retired, vec!["a"]);
    assert_eq!(ids(&core), vec![("a".into(), true), ("b".into(), false), ("ui1".into(), false)]);
}

// --- all or nothing ----------------------------------------------------------------------------------------------

#[test]
fn an_id_of_another_source_refuses_the_whole_import_naming_the_id() {
    let core = core();
    core.import(&admin(), &file("q", &json!([{"id": "b", "kind": "k"}])), false, t(0)).unwrap();
    let ui = serde_json::from_value(json!({"id": "ui1", "kind": "tool"})).unwrap();
    core.create_resource(&admin(), ui, t(0)).unwrap();
    for foreign in ["b", "ui1"] {
        let f = file("p", &json!([{"id": "a", "kind": "k"}, {"id": foreign, "kind": "other"}]));
        let e = core.import(&admin(), &f, false, t(1)).unwrap_err();
        assert_eq!(e.code(), Some(Code::Invalid));
        let msg = e.to_string();
        assert!(msg.contains(foreign) && msg.contains("resources[1]") && msg.contains("another source"), "{msg}");
        assert!(core.resource("a").is_err(), "nothing was applied, not even the valid first resource");
        assert_eq!(core.resource(foreign).unwrap().def.kind, if foreign == "b" { "k" } else { "tool" });
    }
}

#[test]
fn any_invalid_resource_refuses_everything() {
    let core = core();
    let cases = [
        json!({"id": "BAD", "kind": "k"}),
        json!({"id": "c", "kind": "k", "capacity": 0}),
        json!({"id": "c", "kind": "k", "capabilities": {"vnc": {}}}),
        json!({"id": "c", "kind": "k", "capabilities": {"notice": "warn"}}),
        json!({"id": "c", "kind": "k", "labels": {"room": "x\u{85}y"}}),
        json!({"id": "c", "kind": "k", "attributes": {"a": ["\u{202e}"]}}),
        json!({"id": "c", "kind": "k", "links": [{"title": "t\u{7}", "url": "https://x"}]}),
        json!({"id": "b", "kind": "k"}), // twice
    ];
    for bad in cases {
        let f = file("p", &json!([{"id": "a", "kind": "k"}, {"id": "b", "kind": "k"}, bad]));
        let e = core.import(&admin(), &f, false, t(0)).unwrap_err();
        assert_eq!(e.code(), Some(Code::Invalid), "{e}");
        assert!(e.to_string().contains("resources[2]"), "{e}");
        assert!(!e.to_string().contains('\u{85}') && !e.to_string().contains('\u{202e}'), "{e}");
        assert!(ids(&core).is_empty(), "{e}");
    }
}

#[test]
fn a_configured_adapter_is_a_known_capability() {
    let core = core();
    let f = file("p", &json!([{"id": "a", "kind": "k", "capabilities": {"dcv": {"host": "h"}}}]));
    assert!(core.import(&admin(), &f, false, t(0)).is_ok());
}

#[test]
fn only_a_server_administrator_imports() {
    let core = core();
    let f = file("p", &json!([{"id": "a", "kind": "k"}]));
    assert_eq!(code(core.import(&user("alice"), &f, false, t(0))), Code::NotAllowed);
    let mut host = Actor::new("x", &["site-admins"], Surface::Host);
    host.credential = Credential::Host { resource: "a".into() };
    assert_eq!(code(core.import(&host, &f, true, t(0))), Code::NotAllowed);
}

// --- --check -----------------------------------------------------------------------------------------------------

#[test]
fn check_returns_the_plan_of_the_real_run_and_writes_nothing() {
    let core = core();
    core.import(&admin(), &file("p", &spec_example()), false, t(0)).unwrap();
    let mut next = spec_example();
    next.as_array_mut().unwrap().pop(); // drill1 retired
    next[1]["kind"] = json!("changed");
    next.as_array_mut().unwrap().push(json!({"id": "new1", "kind": "k"}));
    let f = file("p", &next);
    let events_before = (core.history("rt03").unwrap(), core.history("drill1").unwrap());
    let checked = core.import(&admin(), &f, true, t(1)).unwrap();
    assert_eq!(checked.created, vec!["new1"]);
    assert_eq!(checked.retired, vec!["drill1"]);
    assert_eq!(checked.changed[0].fields, vec!["kind"]);
    assert!(core.resource("new1").is_err());
    assert_eq!(core.resource("rt03").unwrap().def.kind, "realtime-host");
    assert!(core.resource("drill1").unwrap().retired.is_none());
    assert_eq!(events_before, (core.history("rt03").unwrap(), core.history("drill1").unwrap()));
    let applied = core.import(&admin(), &f, false, t(1)).unwrap();
    assert_eq!(checked, applied);
}

#[test]
fn check_also_reports_a_refusal() {
    let core = core();
    core.import(&admin(), &file("q", &json!([{"id": "b", "kind": "k"}])), false, t(0)).unwrap();
    let f = file("p", &json!([{"id": "b", "kind": "k"}]));
    assert_eq!(code(core.import(&admin(), &f, true, t(1))), Code::Invalid);
    assert_eq!(code(core.import(&user("alice"), &f, true, t(1))), Code::NotAllowed);
}

#[test]
fn an_error_names_a_hostile_id_only_escaped() {
    // an id that fails the charset is named by index; the id itself appears escaped and cut
    let core = core();
    let f = file("p", &json!([{"id": "a\u{202e}b\u{85}", "kind": "k"}]));
    let msg = core.import(&admin(), &f, false, t(0)).unwrap_err().to_string();
    assert!(!msg.contains('\u{202e}') && !msg.contains('\u{85}'), "{msg}");
    assert!(msg.contains("resources[0]"));
    let long = "z".repeat(5000);
    let f = file("p", &json!([{"id": long, "kind": "k"}]));
    assert!(core.import(&admin(), &f, false, t(0)).unwrap_err().to_string().len() < 400);
}

// --- link templates (SPEC 3.4) -------------------------------------------------------------------------------------

#[test]
fn a_link_that_does_not_render_to_an_http_url_is_dropped_and_reported_by_the_import() {
    let core = core();
    let f = file(
        "p",
        &json!([{"id": "a", "kind": "k", "links": [
            {"title": "good", "url": "https://x/{{ id }}"},
            {"title": "ftp", "url": "ftp://x/{{ id }}"},
            {"title": "missing", "url": "https://x/{{ labels.nope }}"}
        ]}]),
    );
    let checked = core.import(&admin(), &f, true, t(0)).unwrap();
    let plan = core.import(&admin(), &f, false, t(0)).unwrap();
    assert_eq!(checked, plan, "--check reports the same");
    assert_eq!(plan.created, vec!["a"], "the import went through");
    let dropped: Vec<_> = plan.dropped_links.iter().map(|d| (d.resource.as_str(), d.title.as_str())).collect();
    assert_eq!(dropped, vec![("a", "ftp"), ("a", "missing")]);
    // the stored definition keeps the links as given; what is shown leaves the dropped ones out
    assert_eq!(core.resource("a").unwrap().def.links.len(), 3);
    let shown = core.links("a").unwrap();
    assert_eq!(shown.shown.iter().map(|l| l.url.as_str()).collect::<Vec<_>>(), vec!["https://x/a"]);
    assert_eq!(shown.dropped.len(), 2);
    // the same file again: no change, no event, and the report is still there
    let before = core.history("a").unwrap();
    let again = core.import(&admin(), &f, false, t(1)).unwrap();
    assert_eq!((again.created.len(), again.changed.len(), again.unchanged), (0, 0, 1));
    assert_eq!(again.dropped_links, plan.dropped_links);
    assert_eq!(core.history("a").unwrap(), before);
}

#[test]
fn a_template_that_does_not_parse_refuses_the_whole_import_naming_the_resource() {
    let core = core();
    let f = file(
        "p",
        &json!([{"id": "a", "kind": "k"}, {"id": "b", "kind": "k", "links": [{"title": "t", "url": "https://x/SECRET{{ id "}]}]),
    );
    let e = core.import(&admin(), &f, false, t(0)).unwrap_err();
    assert_eq!(e.code(), Some(Code::Invalid));
    let msg = e.to_string();
    assert!(msg.contains("resources[1]") && msg.contains("links") && !msg.contains("SECRET"), "{msg}");
    assert!(core.resource("a").is_err(), "all or nothing");
}
