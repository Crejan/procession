//! The two pages that are made for the person who asks: Units (their workspaces and the state of each unit, read by the
//! helper as them) and Changes (what the engine's record holds of them, each with its undo). Both are the daemon's, for
//! any local account like the JSON routes they are made of (`GET /api/workspaces`, `GET /api/units/<ws>`,
//! `GET /api/changes`); a session of `player web` asks for them with the controls of [`Part::Session`].

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde_json::Value;

use crate::server::{AppState, Caller, SESSION_PAGES_HEADER, for_browser, refusal};
use crate::table::plain;
use crate::ui::{self, ChangeRow, Part, UnitRow, UnitsView, WsRow};
use crate::units::{self, Request as HelperRequest};

/// The pages of this module.
pub(crate) const PATHS: [&str; 2] = ["/units", "/changes"];

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// The first second that has no four-digit year (`10000-01-01T00:00:00Z`): the formatter panics from there on, and a
/// time of a helper is not trusted to stay below it.
const YEAR_10000: u64 = 253_402_300_800;

/// A time in seconds since the epoch as `YYYY-MM-DDTHH:MM:SSZ`; `-` where there is none, or none that can be shown.
fn when(v: &Value) -> String {
    v.as_u64().filter(|&s| s < YEAR_10000).map_or_else(
        || "-".into(),
        |s| humantime::format_rfc3339_seconds(UNIX_EPOCH + std::time::Duration::from_secs(s)).to_string(),
    )
}

/// The tuning keys of a unit's file as one cell: `cpus=0-3 fifo/10 nice=-5`, `-` where it sets none.
fn tuning(t: &Value) -> String {
    let mut words = Vec::new();
    if t["affinity"].is_string() {
        words.push(format!("cpus={}", plain(&t["affinity"])));
    }
    match (t["policy"].is_string(), t["priority"].is_number()) {
        (true, true) => words.push(format!("{}/{}", plain(&t["policy"]), plain(&t["priority"]))),
        (true, false) => words.push(plain(&t["policy"])),
        (false, true) => words.push(format!("priority={}", plain(&t["priority"]))),
        (false, false) => {}
    }
    if t["nice"].is_number() {
        words.push(format!("nice={}", plain(&t["nice"])));
    }
    if words.is_empty() { "-".into() } else { words.join(" ") }
}

fn unit_row(ws: &str, u: &Value) -> UnitRow {
    let linked = u["linked"].as_bool() == Some(true);
    let conflict = u["link"] == "conflict";
    let state = if linked {
        format!("{} {}", plain(&u["active_state"]), plain(&u["sub_state"]))
    } else if conflict {
        format!("conflict with {}", plain(&u["conflicts_with"]))
    } else {
        "not linked".into()
    };
    UnitRow {
        ws: ws.to_owned(),
        name: plain(&u["name"]),
        link: plain(&u["link"]),
        state,
        pid: plain(&u["main_pid"]),
        restarts: plain(&u["restarts"]),
        since: when(&u["active_since"]),
        tuning: tuning(&u["tuning"]),
        debug: u["debug"].is_string().then(|| plain(&u["debug"])),
        conflict,
    }
}

/// The units page's data for `uid`: the workspaces, then each one's units. What cannot be read is said in its place.
fn units_view(state: &AppState, uid: u32) -> UnitsView {
    let mut view = UnitsView::default();
    let (Some(engine), Some(helper)) = (state.changes.as_ref(), state.units.as_ref()) else {
        view.error = Some("the unit routes are not served by this daemon".into());
        return view;
    };
    let listed = match units::read(engine, helper, uid, &HelperRequest::Workspaces) {
        Ok(listed) => listed,
        Err(why) => {
            view.error = Some(format!("the workspaces could not be read ({why})"));
            return view;
        }
    };
    view.lingering = listed["lingering"].as_bool();
    for w in rows(&listed["workspaces"]) {
        let name = plain(&w["name"]);
        let mut row = WsRow { name: name.clone(), dir: plain(&w["units_dir"]), units: Vec::new(), error: None };
        if w["problem"].is_object() {
            row.error = Some(format!("{}: {}", plain(&w["problem"]["check"]), plain(&w["problem"]["message"])));
        } else if !rows(&w["units"]).is_empty() {
            match units::read(engine, helper, uid, &HelperRequest::Units { ws: name.clone() }) {
                Ok(record) => row.units = rows(&record["units"]).iter().map(|u| unit_row(&name, u)).collect(),
                Err(why) => row.error = Some(format!("the units could not be read ({why})")),
            }
        }
        view.workspaces.push(row);
    }
    view.presets = crate::unitfile::PRESETS
        .iter()
        .map(|(id, _)| (*id).to_owned())
        .chain(state.debug_wrappers.iter().map(|w| w.id.clone()))
        .collect();
    view
}

fn changes_view(state: &AppState, uid: u32) -> Vec<ChangeRow> {
    let Some(engine) = state.changes.as_ref() else { return Vec::new() };
    engine
        .acts_of(uid)
        .iter()
        .rev()
        .map(|a| {
            let (knob, from, to) = a.describe();
            let subject = match a.irq() {
                Some(irq) => format!("IRQ {irq}"),
                None => format!("{} (thread {})", a.comm, a.tid),
            };
            let time = a.time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            ChangeRow {
                id: a.call_id.clone(),
                subject,
                knob: knob.to_owned(),
                from,
                to,
                effective: a.effective.clone(),
                time: when(&Value::from(time)),
            }
        })
        .collect()
}

/// The page `path` for the caller of `req`.
pub(crate) async fn serve(state: Arc<AppState>, path: &str, req: Request) -> Response {
    let Some(&Caller::Local { uid, .. }) = req.extensions().get::<Caller>() else {
        return refusal(StatusCode::FORBIDDEN, "identity", "this listener has no identity and serves no page of yours");
    };
    if req.method() != Method::GET {
        return refusal(StatusCode::METHOD_NOT_ALLOWED, "method", "only GET is built");
    }
    let part = if req.headers().contains_key(SESSION_PAGES_HEADER) { Part::Session } else { Part::Page };
    let units_page = path == "/units";
    let built = tokio::task::spawn_blocking(move || {
        if units_page {
            ui::units(&units_view(&state, uid), part)
        } else {
            ui::changes(&changes_view(&state, uid), part)
        }
    })
    .await;
    match built {
        Ok(Ok(body)) => for_browser("text/html; charset=utf-8", "no-store", body.into()),
        _ => refusal(StatusCode::INTERNAL_SERVER_ERROR, "read", "the page could not be made"),
    }
}
