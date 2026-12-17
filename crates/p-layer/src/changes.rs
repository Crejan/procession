//! The change routes of the view socket, for the CLI and the TUI on the host (S1 A):
//!
//! ```text
//! POST /api/threads/<tid>/tuning      { "affinity"?: "0-3", "policy"?: "fifo", "priority"?: 10, "nice"?: 5 }
//! GET  /api/changes
//! POST /api/changes/<id>/revert
//! ```
//!
//! The person is the caller: the uid the kernel read from the socket, as a login. A change is accepted only on a
//! connection that passed a file descriptor with its first message ([`crate::fdpass`]), so a connection that came
//! through a forwarded port changes nothing. The TCP listener has no identity and serves none of these routes.
//!
//! `tuning` reads the thread, takes its live values as `from`, and makes one act through the engine for each knob
//! given, in the order affinity, policy, nice, each checked by the same table as an agent's act. The first refusal
//! ends it; what was applied before it is in `applied` of the refusal's body and can be undone. A knob whose value
//! the thread has already is left alone.
//!
//! ```json
//! 200 {"schema_version":1,"result":"done","tid":4243,"changes":[{ one body of POST /act, done }, ...]}
//! 422 {"schema_version":1,"error":{"check":"...","class":"...","message":"..."},"applied":[...]}
//! ```
//!
//! `changes` lists the caller's acts in the engine's record, oldest first:
//!
//! ```json
//! {"schema_version":1,"changes":[{"id":"<call>","tgid":4242,"tid":4243,"comm":"worker","knob":"nice",
//!   "from":"0","to":"5","effective":"5","time":1767225600}]}
//! ```
//!
//! `revert` takes the call of one of them, or the first eight or more characters of it that no other has.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::response::Response;
use p_roc::sys::SystemKnobs;
use p_roc::{CpuSet, Policy, task};

use crate::act::{self, Knob, Values};
use crate::authz::{NewPolicy, Refusal};
use crate::engine::{Act, Engine, new_call_id};
use crate::person;
use crate::server::{AppState, CHANGE_BODY_TIMEOUT, Caller, Passed, json, refusal};
use crate::view::{SCHEMA_VERSION, shown_comm};

/// The shortest start of a call that `revert` takes.
pub const MIN_ID_CHARS: usize = 8;

/// A route of this module.
pub(crate) enum Route {
    Tuning(i32),
    List,
    Revert(String),
}

/// The route `path` names, if it is one of these.
pub(crate) fn route(path: &str) -> Option<Route> {
    if path == "/api/changes" {
        return Some(Route::List);
    }
    if let Some(rest) = path.strip_prefix("/api/threads/") {
        let tid = rest.strip_suffix("/tuning")?;
        return tid.bytes().all(|b| b.is_ascii_digit()).then(|| tid.parse().ok()).flatten().map(Route::Tuning);
    }
    let id = path.strip_prefix("/api/changes/")?.strip_suffix("/revert")?;
    Some(Route::Revert(id.to_owned()))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Tuning {
    affinity: Option<String>,
    policy: Option<String>,
    priority: Option<u8>,
    nice: Option<i32>,
}

fn bad(why: &str) -> Response {
    refusal(StatusCode::BAD_REQUEST, "malformed", why)
}

fn refused(r: Refusal) -> Response {
    let reply = act::refused(r, "refused before acting; nothing changed");
    json(reply.status, reply.body)
}

/// The route served, or the answer that refuses it.
pub(crate) async fn serve(state: Arc<AppState>, route: Route, req: Request) -> Response {
    let Some(&Caller::Local { uid, .. }) = req.extensions().get::<Caller>() else {
        return refusal(StatusCode::FORBIDDEN, "identity", "this listener has no identity and serves no change route");
    };
    let Some(engine) = state.changes.clone() else {
        return refusal(StatusCode::NOT_FOUND, "path", "no such path, or not built");
    };
    let wanted = if matches!(route, Route::List) { Method::GET } else { Method::POST };
    if req.method() != wanted {
        return refusal(StatusCode::METHOD_NOT_ALLOWED, "method", "wrong method for this route");
    }
    if matches!(route, Route::List) {
        return list(&engine, uid);
    }
    if req.headers().contains_key(header::ORIGIN) {
        return refusal(StatusCode::FORBIDDEN, "origin", "a change with Origin is refused");
    }
    if !req.extensions().get::<Passed>().is_some_and(|p| p.0) {
        return refusal(
            StatusCode::FORBIDDEN,
            "descriptor",
            "a change is accepted only on a connection that passed a file descriptor with its first message",
        );
    }
    match route {
        Route::Tuning(tid) => tuning(engine, uid, tid, req).await,
        Route::Revert(id) => revert(engine, uid, &id),
        Route::List => unreachable!("served above"),
    }
}

fn list(engine: &Engine<person::System>, uid: u32) -> Response {
    let changes: Vec<serde_json::Value> = engine.acts_of(uid).iter().map(shown).collect();
    json(StatusCode::OK, serde_json::json!({ "schema_version": SCHEMA_VERSION, "changes": changes }).to_string())
}

fn shown(a: &Act) -> serde_json::Value {
    let (knob, from, to) = a.describe();
    let time = a.time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    serde_json::json!({
        "id": a.call_id, "tgid": a.tgid, "tid": a.tid, "comm": a.comm, "knob": knob, "from": from, "to": to,
        "effective": a.effective, "time": time,
    })
}

fn revert(engine: Arc<Engine<person::System>>, uid: u32, id: &str) -> Response {
    let hex = id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-');
    if id.len() < MIN_ID_CHARS || id.len() > 36 || !hex {
        return bad("the id is the start of a call: eight or more characters of 0-9, a-f and -");
    }
    let mut knobs = SystemKnobs { root: engine.root().clone() };
    let reply = engine.revert(uid, id, &mut knobs, &mut |line| eprintln!("{line}"));
    json(reply.status, reply.body)
}

async fn tuning(engine: Arc<Engine<person::System>>, uid: u32, tid: i32, req: Request) -> Response {
    let json_body = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) == Some("application/json");
    if !json_body {
        return refusal(StatusCode::UNSUPPORTED_MEDIA_TYPE, "content_type", "not application/json");
    }
    let read = axum::body::to_bytes(req.into_body(), act::MAX_BODY_BYTES);
    let body = match tokio::time::timeout(CHANGE_BODY_TIMEOUT, read).await {
        Ok(Ok(body)) => body,
        _ => return bad("the body did not arrive in time or is too large"),
    };
    let Ok(tuning) = serde_json::from_slice::<Tuning>(&body) else {
        return bad("the body is not a tuning: affinity, policy, priority and nice only");
    };
    let done = tokio::task::spawn_blocking(move || tune(&engine, uid, tid, &tuning)).await;
    done.unwrap_or_else(|_| {
        let reply = act::failed();
        json(reply.status, reply.body)
    })
}

/// What a tuning asks for, read against the thread's values.
fn wanted(tuning: &Tuning, now: &task::ThreadFacts) -> Result<Vec<Knob>, Box<Response>> {
    let (bad, refused) = (|why: &str| Box::new(bad(why)), |r: Refusal| Box::new(refused(r)));
    let mut knobs = Vec::new();
    if let Some(list) = &tuning.affinity {
        let to = CpuSet::parse_list(list).map_err(|_| bad("affinity is not a CPU list"))?;
        if to != now.cpus {
            knobs.push(Knob::Affinity(Values { from: now.cpus.clone(), to }));
        }
    }
    if tuning.policy.is_some() || tuning.priority.is_some() {
        let current = now.scheduling;
        let policy = match tuning.policy.as_deref() {
            Some(word) => Policy::from_short(word).filter(|p| matches!(p, Policy::Other | Policy::Fifo | Policy::Rr)),
            None => Some(current.policy),
        };
        let policy = policy.ok_or_else(|| bad("policy is other, fifo or rr"))?;
        let priority = match (tuning.priority, policy) {
            (Some(p), _) => p,
            (None, Policy::Other) => 0,
            (None, _) => return Err(bad("a realtime policy needs a priority")),
        };
        let to = NewPolicy::from_parts(policy, priority)
            .ok_or_else(|| bad("a priority is for fifo and rr; other has none"))?;
        let from = NewPolicy::from_parts(current.policy, current.rt_priority)
            .ok_or_else(|| refused(Refusal::PolicyNotOffered))?;
        if to != from {
            knobs.push(Knob::Policy(Values { from, to }));
        }
    }
    if let Some(to) = tuning.nice
        && to != now.scheduling.nice
    {
        knobs.push(Knob::Nice(Values { from: now.scheduling.nice, to }));
    }
    Ok(knobs)
}

fn tune(engine: &Engine<person::System>, uid: u32, tid: i32, tuning: &Tuning) -> Response {
    if tid <= 0 {
        return bad("the tid is above 0");
    }
    let root = engine.root();
    let gone = |e: &p_roc::Error| refused(if e.is_gone() { Refusal::ThreadGone } else { Refusal::FactsUnreadable });
    let tgid = match task::read_status(root, tid, tid) {
        Ok(status) => status.tgid,
        Err(e) => return gone(&e),
    };
    let facts = match task::read_thread_facts(root, tgid, tid) {
        Ok(facts) => facts,
        Err(e) => return gone(&e),
    };
    let knobs = match wanted(tuning, &facts) {
        Ok(knobs) => knobs,
        Err(response) => return *response,
    };
    let login = match engine.login_of(uid) {
        Ok(login) => login,
        Err(r) => return refused(r),
    };
    let mut sysknobs = SystemKnobs { root: root.clone() };
    let mut applied: Vec<serde_json::Value> = Vec::new();
    for knob in knobs {
        let request = act::Request {
            login: login.clone(),
            call_id: new_call_id(),
            tgid,
            tid,
            start_time: facts.start_time,
            comm: shown_comm(&facts.stat_comm),
            knob,
        };
        let reply = engine.act_as(Some(uid), &request, &mut sysknobs, &mut |line| eprintln!("{line}"));
        let Ok(mut body) = serde_json::from_str::<serde_json::Value>(&reply.body) else {
            return json(reply.status, reply.body);
        };
        if reply.status == StatusCode::OK {
            applied.push(body);
            continue;
        }
        if !applied.is_empty() {
            body["applied"] = applied.into();
        }
        return json(reply.status, body.to_string());
    }
    let body =
        serde_json::json!({ "schema_version": SCHEMA_VERSION, "result": "done", "tid": tid, "changes": applied });
    json(StatusCode::OK, body.to_string())
}
