//! An adapter with no target (SPEC 7): every verb, every kind of status field, of result and of `requires`, every
//! source of choices and every event. The tests of the contract run against it; it also shows how an adapter in Rust is
//! written with `p-lace-adapter`. It is not packaged.
//!
//! Its settings in the configuration: `state_dir` (optional), a directory where it appends every call to `calls.log`
//! and reads what to report: `<resource>.in_use` (the file is there), `<resource>.foreign` (a login seen on the
//! target), `<resource>.differs` (how the target is not as asked), `reconcile.exit` (the code `reconcile` ends with: 1
//! or 2, anything else a failure).

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use p_lace_adapter::{Answer, Call, Describe, Reservation, Resource, clean, read_call};
use serde_json::{Map, Value, json};

fn description() -> Result<Describe, serde_json::Error> {
    let rating = json!({"exposure": "internal", "damage": "none", "disruption": "none"});
    let nothing = json!({"type": "object", "properties": {}, "additionalProperties": false});
    serde_json::from_value(json!({
        "schema_version": 1,
        "capability": "dummy",
        "settings": {"type": "object",
                     "properties": {"label": {"type": "string", "minLength": 1},
                                    "accounts": {"type": "array", "items": {"type": "string"}},
                                    "sessions": {"type": "array", "items": {"type": "string"}}},
                     "required": ["label"], "additionalProperties": false},
        "status": [
            {"name": "ready", "title": "Ready", "type": "bool"},
            {"name": "message", "title": "Message", "type": "text"},
            {"name": "count", "title": "Reservations", "type": "number"},
            {"name": "since", "title": "Held since", "type": "timestamp"},
            {"name": "page", "title": "Page", "type": "url"},
            {"name": "mode", "title": "Mode", "type": "enum", "values": ["idle", "busy"]}
        ],
        "actions": [
            {"name": "ping", "title": "Ping", "requires": "holder-or-sharee",
             "params": {"type": "object", "properties": {"note": {"type": "string", "maxLength": 100}},
                        "additionalProperties": false},
             "result": "text", "rating": rating, "params_order": ["note"]},
            {"name": "open", "title": "Open", "requires": "holder", "params": nothing, "result": "url", "rating": rating},
            {"name": "link", "title": "New link", "requires": "holder-or-sharee", "params": nothing,
             "result": "secret-url", "confirm": "Make a new link?",
             "rating": {"exposure": "secret", "damage": "none", "disruption": "none"}},
            {"name": "reset", "title": "Reset", "requires": "admin", "params": nothing, "result": "none",
             "rating": {"exposure": "open", "damage": "recoverable", "disruption": "brief"}},
            {"name": "share account", "title": "Use a shared account", "requires": "reserve-group",
             "params": {"type": "object", "properties": {"as": {"enum": ["shared01", "shared02"]}},
                        "required": ["as"], "additionalProperties": false},
             "result": "none", "rating": rating},
            {"name": "start", "title": "Start", "requires": "holder-or-sharee",
             "params": {"type": "object",
                        "properties": {"as": {"type": "string"}, "session": {"type": "string"},
                                       "by": {"type": "string"}},
                        "required": ["as"], "additionalProperties": false},
             "choices": {"as": [{"from": "holder"}, {"from": "settings", "pointer": "/accounts"}],
                         "session": [{"from": "settings", "pointer": "/sessions"}],
                         "by": [{"from": "caller"}]},
             "result": "none", "rating": rating}
        ],
        "events": ["reserved", "released", "handed-over"]
    }))
}

struct State(Option<PathBuf>);

impl State {
    fn of(config: &Map<String, Value>) -> Self {
        State(config.get("state_dir").and_then(Value::as_str).map(PathBuf::from))
    }

    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.0.as_ref()?.join(name)).ok().map(|s| s.trim().to_owned())
    }

    fn log(&self, call: &Call) -> Result<(), String> {
        let Some(dir) = &self.0 else { return Ok(()) };
        let input = call.to_input().map_err(|e| e.to_string())?;
        let line = format!("{} {}\n", call.verb().as_str(), String::from_utf8_lossy(&input));
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("calls.log"))
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .map_err(|e| format!("calls.log: {}", e.kind()))
    }
}

fn status(state: &State, resource: &Resource, reservations: &[Reservation]) -> Answer {
    let in_use = state.read(&format!("{}.in_use", resource.id)).is_some();
    // Text from a target is escaped by the adapter before it answers.
    let foreign = state.read(&format!("{}.foreign", resource.id)).map(|f| clean(&f));
    let label = resource.settings["label"].as_str().map(clean);
    let fields = Map::from_iter([
        ("ready".to_owned(), json!(true)),
        ("message".to_owned(), json!(label)),
        ("count".to_owned(), json!(reservations.len())),
        ("since".to_owned(), json!(reservations.first().map(|r| r.since))),
        ("page".to_owned(), json!(format!("https://dummy.invalid/{}", resource.id))),
        ("mode".to_owned(), json!(if in_use { "busy" } else { "idle" })),
    ]);
    let differs = state.read(&format!("{}.differs", resource.id)).map(|d| clean(&d));
    let foreign = foreign.as_deref().filter(|f| !f.is_empty());
    Answer::status(fields, in_use, foreign, differs.as_deref().filter(|d| !d.is_empty()))
}

fn act(description: &Describe, call: &Call, resource: &Resource, action: &str, params: &Value) -> Answer {
    // The core has checked; an adapter checks again what it relies on.
    if let Err(w) = description.check_params(call) {
        return Answer::refused(&clean(&w.to_string()));
    }
    match action {
        "ping" => Answer::acted(json!(clean(&format!("pong {}", params["note"].as_str().unwrap_or("")))), &[]),
        "open" => Answer::acted(json!(format!("https://dummy.invalid/open/{}", resource.id)), &[]),
        // No secret: there is nothing it opens.
        "link" => Answer::acted(json!(format!("https://dummy.invalid/link/{}#not-a-real-token", resource.id)), &[]),
        "reset" | "start" => Answer::acted(Value::Null, &[]),
        "share account" => Answer::acted(Value::Null, &[params["as"].as_str().unwrap_or_default()]),
        _ => Answer::refused("no such action"),
    }
}

fn answer(call: &Call, state: &State) -> Answer {
    let description = match description() {
        Ok(d) => d,
        Err(e) => return Answer::failed(&e.to_string()),
    };
    match call {
        Call::Describe { .. } => Answer::describe(&description),
        Call::Status { resource, reservations, .. } => status(state, resource, reservations),
        Call::Act { resource, action, params, .. } => act(&description, call, resource, action, params),
        Call::Reconcile { .. } => match state.read("reconcile.exit").as_deref() {
            None => Answer::reconciled(),
            Some("1") => Answer::refused("the dummy refuses"),
            Some("2") => Answer::unreachable("the dummy is away"),
            Some(_) => Answer::failed("the dummy fails"),
        },
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let answer = match read_call(&args, std::io::stdin()) {
        Ok(call) => {
            let state = State::of(match &call {
                Call::Describe { config }
                | Call::Status { config, .. }
                | Call::Act { config, .. }
                | Call::Reconcile { config, .. } => config,
            });
            match state.log(&call) {
                Ok(()) => answer(&call, &state),
                Err(why) => Answer::failed(&why),
            }
        }
        Err(e) => Answer::failed(&e.to_string()),
    };
    answer.emit()
}
