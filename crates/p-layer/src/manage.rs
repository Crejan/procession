//! The unit acts and the undo of an approved call, on the change socket (`POST /unit` and `POST /undo`).
//!
//! The service posts here what the person's agent or browser session asked and the approval system let through. The
//! daemon does not decide again who may: the person's login is resolved to a uid exactly as for a thread act, and then
//! the request goes the way the CLI's request goes, through the same functions as the view socket's routes
//! (`crate::units`, `crate::engine`), so the checks are the same ones. What differs is the person: a member of
//! `user_group` and no more (an administrator's act is not built for the service), and the journal line carries the
//! call.
//!
//! ```json
//! {"schema_version":1,"login":"jan","call_id":"3f1c2a4e-9b7d-4c2e-8f10-2a3b4c5d6e7f","op":"start","ws":"lab","unit":"a.service"}
//! {"schema_version":1,"login":"jan","call_id":"...","op":"tune","ws":"lab","unit":"a.service","nice":5}
//! {"schema_version":1,"login":"jan","call_id":"...","op":"debug","ws":"lab","unit":"a.service","preset":"strace"}
//! {"schema_version":1,"login":"jan","call_id":"...","op":"undo"}
//! {"schema_version":1,"login":"jan","call_id":"...","op":"undo","id":"3f1c2a4e"}
//! ```
//!
//! `op` is `start`, `stop`, `restart`, `enable`, `disable`, `force-enable` (members `ws` and `unit` only), `tune`
//! (`ws`, `unit` and at least one of `affinity`, `policy`, `priority`, `nice`), `debug` (`ws`, `unit`, `preset`),
//! `debug-clear` (`ws`, `unit`) or `undo` (`id`, the start of a call of the person's record, eight characters or more;
//! without it the person's last act). Every member but those named is refused.
//!
//! The reply is the view socket's reply for the same act: the helper's record, or an error body that names the check.
//! An undo is answered as a thread act is (`result: done` and the call of the request), for it is one.

use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::Response;
use p_roc::sys::SystemKnobs;
use serde::Deserialize;

use crate::act;
use crate::authz::Refusal;
use crate::changes::MIN_ID_CHARS;
use crate::engine::Engine;
use crate::person;
use crate::server::{json, refusal};
use crate::unitfile::Wrapper;
use crate::units::{self, By, Request, Route, Units, Verb};
use crate::workspaces;

/// What the unit and undo routes of the change socket need besides the engine.
#[derive(Clone)]
pub struct Manage {
    /// The helper the unit routes run as the person.
    pub units: Arc<Units>,
    /// The site's debug wrappers, in addition to the presets.
    pub wrappers: Vec<Wrapper>,
}

/// The paths of this module on the change socket.
pub(crate) const PATHS: [&str; 2] = ["/unit", "/undo"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    schema_version: u32,
    login: String,
    call_id: String,
    op: String,
    ws: Option<String>,
    unit: Option<String>,
    affinity: Option<String>,
    policy: Option<String>,
    priority: Option<u8>,
    nice: Option<i32>,
    preset: Option<String>,
    id: Option<String>,
}

fn malformed(why: &str) -> Response {
    refusal(StatusCode::BAD_REQUEST, "malformed", why)
}

fn refused(r: Refusal) -> Response {
    let reply = act::refused(r, "refused before acting; nothing changed");
    json(reply.status, reply.body)
}

/// What an op takes of the optional members: `ws` and `unit` are always there for a unit op.
struct Shape {
    tuning: bool,
    preset: bool,
}

fn shape(op: &str) -> Option<Shape> {
    Some(match op {
        "start" | "stop" | "restart" | "enable" | "disable" | "force-enable" | "debug-clear" => {
            Shape { tuning: false, preset: false }
        }
        "tune" => Shape { tuning: true, preset: false },
        "debug" => Shape { tuning: false, preset: true },
        _ => return None,
    })
}

/// The route `path` names on the change socket, served with `body`.
pub(crate) async fn serve(engine: Arc<Engine<person::System>>, manage: &Manage, path: &str, body: &[u8]) -> Response {
    let Ok(body) = serde_json::from_slice::<Body>(body) else {
        return malformed("the body is not one of the unit or undo acts");
    };
    if body.schema_version != crate::view::SCHEMA_VERSION || !act::is_call_id(&body.call_id) {
        return malformed("schema_version is not 1, or call_id is not a version 4 UUID in lower case");
    }
    let undo = body.op == "undo";
    if undo != (path == "/undo") {
        return malformed("the op is not one of this path");
    }
    let by = By { call: Some(body.call_id.clone()) };
    let uid_of = {
        let (engine, login) = (Arc::clone(&engine), body.login.clone());
        tokio::task::spawn_blocking(move || engine.person_uid(&login)).await
    };
    let uid = match uid_of {
        Ok(Ok(uid)) => uid,
        Ok(Err(r)) => return refused(r),
        Err(_) => return failed(),
    };
    if undo {
        return undone(engine, uid, &body).await;
    }
    let Some(shape) = shape(&body.op) else { return malformed("no such op") };
    let (Some(ws), Some(unit)) = (body.ws.clone(), body.unit.clone()) else {
        return malformed("ws and unit are members of a unit act");
    };
    if !workspaces::valid_name(&ws) || !workspaces::valid_unit(&unit) || body.id.is_some() {
        return malformed("ws or unit is not a name");
    }
    let tuning = [body.affinity.is_some(), body.policy.is_some(), body.priority.is_some(), body.nice.is_some()];
    if (tuning.iter().any(|&t| t) && !shape.tuning) || (shape.tuning && !tuning.iter().any(|&t| t)) {
        return malformed("a tune names at least one of affinity, policy, priority, nice; no other act names any");
    }
    if body.preset.is_some() != shape.preset {
        return malformed("a debug act names a preset; no other act does");
    }
    let manage = manage.clone();
    match body.op.as_str() {
        "tune" => {
            let ask = serde_json::json!({
                "affinity": body.affinity, "policy": body.policy, "priority": body.priority, "nice": body.nice,
            });
            let bytes = serde_json::to_vec(&ask).unwrap_or_default();
            units::made_with_body(engine, manage, uid, by, Route::Tuning { ws, unit }, false, &bytes).await
        }
        "debug" => {
            let bytes = serde_json::to_vec(&serde_json::json!({ "preset": body.preset })).unwrap_or_default();
            units::made_with_body(engine, manage, uid, by, Route::Debug { ws, unit }, false, &bytes).await
        }
        "debug-clear" => units::made_with_body(engine, manage, uid, by, Route::Debug { ws, unit }, true, &[]).await,
        verb => {
            let Some(verb) = [Verb::Start, Verb::Stop, Verb::Restart, Verb::Enable, Verb::Disable, Verb::ForceEnable]
                .into_iter()
                .find(|v| v.as_str() == verb)
            else {
                return malformed("no such op");
            };
            let request = Request::Act { ws, unit, verb };
            tokio::task::spawn_blocking(move || units::make(&engine, &manage.units, uid, &by, &request))
                .await
                .unwrap_or_else(|_| failed())
        }
    }
}

fn failed() -> Response {
    let reply = act::failed();
    json(reply.status, reply.body)
}

/// The undo of the person's act `id`, or of their last one, as a change of their own record, by the same rules as the
/// CLI's: an act made as an administrator is refused `not_admin`.
async fn undone(engine: Arc<Engine<person::System>>, uid: u32, body: &Body) -> Response {
    if body.ws.is_some()
        || body.unit.is_some()
        || body.affinity.is_some()
        || body.policy.is_some()
        || body.priority.is_some()
        || body.nice.is_some()
        || body.preset.is_some()
    {
        return malformed("an undo names an id or nothing");
    }
    let call = body.call_id.clone();
    let id = body.id.clone();
    let done = tokio::task::spawn_blocking(move || {
        let id = match id {
            Some(id) => id,
            None => match engine.last_call_of(uid) {
                Some(id) => id,
                None => return act::refused(Refusal::NotOwnChange, "refused before acting; nothing changed"),
            },
        };
        let hex = id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-');
        if id.len() < MIN_ID_CHARS || id.len() > 36 || !hex {
            let why = "the id is the start of a call: eight or more characters of 0-9, a-f and -";
            let body = serde_json::json!({ "schema_version": crate::view::SCHEMA_VERSION,
                                           "error": { "check": "malformed", "message": why } });
            return act::Reply { status: StatusCode::BAD_REQUEST, body: body.to_string() };
        }
        let mut knobs = SystemKnobs { root: engine.root().clone() };
        engine.revert_with(uid, &id, Some(&call), true, &mut knobs, &mut |line| eprintln!("{line}"))
    })
    .await;
    match done {
        Ok(reply) => json(reply.status, reply.body),
        Err(_) => failed(),
    }
}
