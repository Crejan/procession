//! Narrowings end to end inside the process: a service's entry that marks positions, `agents start` with narrowings,
//! and requests of that service over `service.sock` (`SPEC.md`, section 4, "Narrowings").

use p_act::exchange::{Answer, PledgeReason};
use p_act::rating::{Damage, Disruption, Exposure, Rating};
use p_act::sign::sign_call;
use p_act::{Call, CallContent, CallId, ServiceEntry as Entry, ServiceId, Timestamp};
use serde_json::{Value, json};

use crate::agents::StartArgs;
use crate::approvals_tests::{Agent, approval, dialogs, now, refusal, uuid};
use crate::broker_tests::W;
use crate::config::ServiceEntry;
use crate::control::Code;
use crate::known_services_tests::{GOOD, Made, carry, from_entries, take, verified, world};
use crate::narrowing::{Asked, Form};

/// `mail send` with `to` first, `mail reply` with `to` second.
const MARKED: &[(&str, &str, usize)] = &[("mail send", "to", 0), ("mail reply", "id", 0), ("mail reply", "to", 1)];
const PATTERN: &str = r"gastown\.[a-z-]+";

fn narrow(text: &str, form: Form) -> Asked {
    Asked::parse(text, form).expect("a narrowing")
}

/// `agents start` for probe on a.example with `mail_send.to` narrowed to `city.hall` and [`PATTERN`].
fn narrowing_to() -> StartArgs {
    let mut args = from_entries(&["probe@a.example"]);
    args.narrow =
        vec![narrow("mail_send.to=city.hall", Form::Exact), narrow(&format!("mail_send.to={PATTERN}"), Form::Pattern)];
    args
}

/// An agent of [`narrowing_to`], from probe's entry that marks [`MARKED`], and that entry.
fn narrowed(w: &mut W) -> (Agent, Entry) {
    w.ready();
    let entry = take(w, &Made { narrowable: MARKED, ..GOOD });
    (w.start(narrowing_to()).1, entry)
}

/// pledge's answer to a request of `action` with `params`, rated `rating`.
fn ask(w: &mut W, agent: &Agent, action: &str, params: &[&str], rating: Rating) -> Answer {
    let content = CallContent {
        id: CallId::parse(&uuid(w.lab.next_call)).expect("uuid"),
        deadline: Timestamp::from_unix(now() + 120).expect("time"),
        service: ServiceId { host: "a.example".into(), name: "probe".into() },
        action: action.into(),
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        claim: None,
    };
    w.lab.next_call += 1;
    let call = Call::compose(&content).expect("call");
    let sig = sign_call(&agent.signer, &call).expect("call's signature");
    let (request, sig) = w.lab.request(&call, &sig, rating, "svc");
    let mut service = w.lab.connect();
    let answer = service.ask(&request, &sig);
    // A verdict is kept: the same bytes get it again.
    assert_eq!(format!("{:?}", service.ask(&request, &sig).outcome), format!("{:?}", answer.outcome));
    answer
}

fn passes(w: &mut W, agent: &Agent, action: &str, params: &[&str]) {
    approval(&ask(w, agent, action, params, Rating::HARMLESS));
}

fn outside(w: &mut W, agent: &Agent, action: &str, params: &[&str]) {
    let answer = ask(w, agent, action, params, Rating::HARMLESS);
    assert_eq!(refusal(&answer), PledgeReason::ParameterNotDelegated, "{action} {params:?}");
}

fn told(w: &W, words: &str) -> usize {
    w.lab.rig.shown().iter().filter(|s| s.starts_with("tell") && s.contains(words)).count()
}

#[test]
fn a_parameter_outside_its_narrowing_is_refused_without_asking_and_one_inside_passes() {
    let mut w = world(&[]);
    let (agent, carried) = narrowed(&mut w);
    let question = w.lab.rig.shown().into_iter().find(|s| s.contains("start an agent")).expect("question");
    assert!(
        question.ends_with(&format!(
            "\n  narrowed: probe@a.example mail_send.to exactly: city.hall\n  narrowed: probe@a.example mail_send.to a pattern, the whole value matches: {PATTERN}"
        )),
        "{question}"
    );
    let asked = dialogs(&w.lab);
    passes(&mut w, &agent, "mail send", &["city.hall", "a subject"]);
    passes(&mut w, &agent, "mail send", &["gastown.mayor"]);
    // An exact value is never read as a pattern, a pattern holds only the whole value, and no value is none.
    for params in [&["cityXhall"][..], &["gastown.mayor.elsewhere"], &["to gastown.mayor"], &[]] {
        outside(&mut w, &agent, "mail send", params);
    }
    // Whatever the rating: what would be put to the person never reaches them.
    let secret = Rating::new(Exposure::Secret, Damage::None, Disruption::None);
    assert_eq!(refusal(&ask(&mut w, &agent, "mail send", &["eve"], secret)), PledgeReason::ParameterNotDelegated);
    // What is not narrowed is not narrowed.
    passes(&mut w, &agent, "mail reply", &["m-1", "eve"]);
    assert_eq!(dialogs(&w.lab), asked, "nobody was asked");
    assert_eq!(told(&w, "may have been misled"), 1, "told once");
    let refused: Vec<Value> =
        w.lab.entries().into_iter().filter(|e| e["reason"] == "parameter-not-delegated").collect();
    assert_eq!(refused.len(), 5, "a verdict, kept: each recorded once");
    let entry = &refused[0];
    assert_eq!((&entry["action"], &entry["narrowed"]), (&json!("mail send"), &json!("mail send.to")));
    assert!(!entry.to_string().contains("cityXhall") && entry.get("params").is_none(), "never the value: {entry}");
    let listed = crate::agents::page(&w.lab.rig.shared, None);
    assert_eq!(listed["delegations"][0]["narrowings"].as_array().map(Vec::len), Some(2), "{listed}");
    // Read again from disk, the grant is still the certificate's.
    let mut w = w.restart();
    carry(&mut w, &carried);
    verified(&w);
    passes(&mut w, &agent, "mail send", &["city.hall"]);
    outside(&mut w, &agent, "mail send", &["eve"]);
    // Taken out of the file, the narrowing is not gone: the entry is no longer what the certificate fixes.
    let path = w.lab.rig.dir.path().join("delegations.json");
    let mut file: Value = serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    file["delegations"][0].as_object_mut().expect("entry").remove("narrowings").expect("narrowings");
    std::fs::write(&path, file.to_string()).expect("write");
    let mut w = w.restart();
    assert_eq!(refusal(&ask(&mut w, &agent, "mail send", &["eve"], Rating::HARMLESS)), PledgeReason::Unavailable);
}

#[test]
fn a_narrowed_name_is_resolved_by_the_entry_of_now_so_a_release_cannot_widen_a_delegation() {
    let mut w = world(&[]);
    let (agent, _) = narrowed(&mut w);
    passes(&mut w, &agent, "mail send", &["city.hall", "eve"]);
    // `to` moved to the second place.
    take(&mut w, &Made { narrowable: &[("mail send", "to", 1)], plus: -30, ..GOOD });
    outside(&mut w, &agent, "mail send", &["city.hall", "eve"]);
    passes(&mut w, &agent, "mail send", &["eve", "city.hall"]);
    // The action renamed: the narrowed name is gone, and nothing of the service passes.
    take(&mut w, &Made { narrowable: &[("mail post", "to", 0)], plus: -10, ..GOOD });
    outside(&mut w, &agent, "mail post", &["city.hall"]);
    outside(&mut w, &agent, "rt procs", &[]);
}

#[test]
fn a_narrowed_name_is_placed_only_by_an_entry_verified_since_start() {
    let mut w = world(&[]);
    let (agent, entry) = narrowed(&mut w);
    // A writer of the file alone moves `to` to where the subject is, and keeps the entry's `at`.
    let path = w.lab.rig.dir.path().join("services.json");
    let mut file: Value = serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    file["services"][0]["narrowable"]["mail send"]["to"] = json!(1);
    std::fs::write(&path, file.to_string()).expect("write");
    let mut w = w.restart();
    // Signed in, with no entry come yet.
    w.ready();
    // The recipient is outside the narrowing, the subject inside: by the file's places it would be approved.
    let moved = ["eve", "city.hall"];
    let answer = ask(&mut w, &agent, "mail send", &moved, Rating::HARMLESS);
    assert_eq!(refusal(&answer), PledgeReason::Unavailable);
    let refused = crate::agents::start(&w.lab.rig.shared, narrowing_to()).err();
    assert_eq!(refused, Some(Code::NarrowingNotOffered));
    // The same entry, carried again, is verified and takes the file's place.
    carry(&mut w, &entry);
    verified(&w);
    outside(&mut w, &agent, "mail send", &moved);
    passes(&mut w, &agent, "mail send", &["city.hall", "eve"]);
}

#[test]
fn a_narrowing_that_cannot_be_held_to_issues_nothing_and_asks_nobody() {
    let mut w = world(&[]);
    w.ready();
    take(&mut w, &Made { narrowable: MARKED, ..GOOD });
    take(&mut w, &Made { name: "other", signer: "other", ..GOOD });
    let one = |asked: Asked| {
        let mut args = from_entries(&["probe@a.example"]);
        args.narrow = vec![asked];
        args
    };
    let mut by_url = one(narrow("mail_send.to=x", Form::Exact));
    by_url.entries = None;
    by_url.services = vec![ServiceEntry {
        host: "a.example".into(),
        name: "probe".into(),
        url: "https://a.home.example:8444/mcp".into(),
    }];
    let mut which_of_two = one(narrow("mail_send.to=x", Form::Exact));
    which_of_two.entries = Some(vec!["probe@a.example".into(), "other@a.example".into()]);
    for (args, code) in [
        (one(narrow("mail_send.subject=x", Form::Exact)), Code::NarrowingNotOffered),
        (one(narrow("rt_procs.to=x", Form::Exact)), Code::NarrowingNotOffered),
        (by_url, Code::NarrowingNotOffered),
        (which_of_two, Code::NarrowingService),
        (one(narrow("other@a.example/mail_send.to=x", Form::Exact)), Code::NarrowingService),
        (one(narrow("mail_send.to=a)|(?:b", Form::Pattern)), Code::BadPattern),
        (one(narrow("mail_send.to=a\u{202e}b", Form::Exact)), Code::BadArguments),
    ] {
        let what: Value = json!(args.narrow);
        assert_eq!(crate::agents::start(&w.lab.rig.shared, args).err(), Some(code), "{what}");
    }
    assert_eq!(dialogs(&w.lab), 0, "nobody was asked");
    assert!(w.written().iter().all(|line| !String::from_utf8_lossy(line).contains("delegation")), "nothing registered");
}
