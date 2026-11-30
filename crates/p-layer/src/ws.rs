//! The WebSocket at `/ws`. Without a query: one JSON envelope per message, `subscribe`, `unsubscribe` and `ping` in,
//! `snapshot`, `error` and `pong` out; a subscribed topic gets its record every sample interval (`format: "json"`,
//! the only one). A page connects to `/ws?format=html&topic=<topic>` ([`page_url`]), `topic` once per topic it shows:
//! every sample interval each topic's live part comes as a message of its own, bare, marked `hx-swap-oob`, and no
//! message of the client is read.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use tokio::time::{Interval, MissedTickBehavior};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::create_response_with_body;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

use crate::server::{AppState, Shape, Slot, View, refusal, render_blocking};
use crate::ui::{self, Part};
use crate::view::ThreadFilter;

/// The envelope version.
pub const ENVELOPE_VERSION: u32 = 1;

const MAX_MESSAGE_BYTES: usize = 64 * 1024;
const MAX_SUBSCRIPTIONS: usize = 32;
const MAX_ID_CHARS: usize = 128;
const MAX_TOPIC_CHARS: usize = 256;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Incoming {
    v: u32,
    #[serde(rename = "type")]
    kind: String,
    id: Option<String>,
    /// Part of the envelope; no message of a client uses it.
    #[serde(rename = "topic")]
    _topic: Option<String>,
    #[serde(default)]
    data: Data,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    topics: Option<Vec<String>>,
    format: Option<String>,
}

/// The check that refused, and why.
type Refusal = (&'static str, String);

fn quoted(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

/// One outgoing envelope; `data` is JSON already.
fn envelope(kind: &str, id: Option<&str>, topic: Option<&str>, data: &str) -> String {
    let member = |name: &str, v: Option<&str>| v.map(|v| format!(",\"{name}\":{}", quoted(v))).unwrap_or_default();
    format!(
        "{{\"v\":{ENVELOPE_VERSION},\"type\":{}{}{},\"data\":{data}}}",
        quoted(kind),
        member("id", id),
        member("topic", topic)
    )
}

fn error(id: Option<&str>, topic: Option<&str>, (check, message): &Refusal) -> String {
    envelope("error", id, topic, &serde_json::json!({ "check": check, "message": message }).to_string())
}

/// A string of the client's that is sent back: bounded, and without what p-ermit's rule refuses.
fn echoable(s: &str, max_chars: usize) -> bool {
    s.chars().count() <= max_chars && p_ermit::text::check(s).is_ok()
}

fn parse_topic(topic: &str) -> Result<View, Refusal> {
    match topic {
        "host" => Ok(View::Host),
        "irqs" => Ok(View::Irqs),
        "kernel" => Ok(View::Kernel),
        "threads" => Ok(View::Threads(ThreadFilter::default())),
        "events" => Err(("topic", "this topic is not built".into())),
        t if ["units/", "unit/", "logs/"].iter().any(|p| t.starts_with(p)) => {
            Err(("topic", "this topic is not built".into()))
        }
        t => match t.strip_prefix("threads?") {
            Some(query) => ThreadFilter::parse(query).map(View::Threads).map_err(|why| ("filter", why)),
            None => Err(("topic", "no such topic".into())),
        },
    }
}

/// The topics of a connection, each with its view.
type Subscriptions = BTreeMap<String, View>;

/// Adds `topic`, up to [`MAX_SUBSCRIPTIONS`].
fn subscribe(subs: &mut Subscriptions, topic: &str) -> Result<(), Refusal> {
    let view = parse_topic(topic)?;
    if subs.len() >= MAX_SUBSCRIPTIONS && !subs.contains_key(topic) {
        return Err(("topic", "too many subscriptions on this connection".into()));
    }
    subs.insert(topic.to_owned(), view);
    Ok(())
}

const BAD_TOPIC_TEXT: &str = "a topic is too long, or has a character that is not allowed";

/// The topics a page names in the query of its upgrade; `None` without a query: that client speaks the envelope.
fn page_topics(query: &str) -> Result<Option<Subscriptions>, Refusal> {
    if query.is_empty() {
        return Ok(None);
    }
    let fields: Vec<(String, String)> =
        serde_urlencoded::from_str(query).map_err(|_| ("query", "not a query string".to_owned()))?;
    let (mut format, mut topics) = (None, Subscriptions::new());
    for (key, value) in fields {
        match key.as_str() {
            "format" if format.is_none() => format = Some(value),
            "format" => return Err(("format", "more than one format".into())),
            "topic" if echoable(&value, MAX_TOPIC_CHARS) => subscribe(&mut topics, &value)?,
            "topic" => return Err(("topic", BAD_TOPIC_TEXT.into())),
            _ => return Err(("query", "the query takes format and topic".into())),
        }
    }
    if format.as_deref() != Some("html") {
        return Err(("format", "format in the query is html".into()));
    }
    if topics.is_empty() {
        return Err(("topic", "no topic in the query".into()));
    }
    Ok(Some(topics))
}

/// Where a page that shows `topic` connects; `None` for a topic the upgrade would refuse.
#[must_use]
pub fn page_url(topic: &str) -> Option<String> {
    let query = serde_urlencoded::to_string([("format", "html"), ("topic", topic)]).ok()?;
    page_topics(&query).ok()?.map(|_| format!("/ws?{query}"))
}

/// Handles one message of the client; returns what to send back.
fn handle(text: &str, subs: &mut Subscriptions) -> Vec<String> {
    let Ok(msg) = serde_json::from_str::<Incoming>(text) else {
        let why = "not an envelope: one JSON object with v, type and optionally id, topic, data { topics, format }";
        return vec![error(None, None, &("envelope", why.into()))];
    };
    if msg.id.as_deref().is_some_and(|id| !echoable(id, MAX_ID_CHARS)) {
        return vec![error(None, None, &("envelope", "id: too long, or a character that is not allowed".into()))];
    }
    let id = msg.id.as_deref();
    let fail = |check: &'static str, why: &str| vec![error(id, None, &(check, why.to_owned()))];
    if msg.v != ENVELOPE_VERSION {
        return fail("envelope", "v: this server speaks version 1");
    }
    match msg.kind.as_str() {
        "ping" => vec![envelope("pong", id, None, "{}")],
        "subscribe" | "unsubscribe" => {
            let Some(topics) = msg.data.topics else { return fail("envelope", "data.topics is missing") };
            if topics.iter().any(|t| !echoable(t, MAX_TOPIC_CHARS)) {
                return fail("topic", BAD_TOPIC_TEXT);
            }
            if msg.kind == "unsubscribe" {
                topics.iter().for_each(|t| drop(subs.remove(t)));
                return Vec::new();
            }
            if msg.data.format.as_deref() != Some("json") {
                return fail("format", "data.format is \"json\"");
            }
            let refused = |topic: &String| Some(error(id, Some(topic), &subscribe(subs, topic).err()?));
            topics.iter().filter_map(refused).collect()
        }
        "command" => fail("type", "commands over the socket are not built"),
        _ => fail("type", "type is subscribe, unsubscribe or ping"),
    }
}

fn ticks(state: &AppState) -> Interval {
    let mut tick = tokio::time::interval(state.sample_interval);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    tick
}

async fn session<S>(state: Arc<AppState>, mut ws: WebSocketStream<S>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut subs = Subscriptions::new();
    let mut tick = ticks(&state);
    loop {
        let out = tokio::select! {
            msg = ws.next() => match msg {
                Some(Ok(Message::Text(text))) => handle(&text, &mut subs),
                Some(Ok(Message::Binary(_))) => vec![error(None, None, &("envelope", "text messages only".into()))],
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                Some(Ok(_)) => Vec::new(),
            },
            _ = tick.tick(), if !subs.is_empty() => {
                let mut out = Vec::with_capacity(subs.len());
                for (topic, view) in &subs {
                    out.push(match render_blocking(&state, view.clone(), Shape::Json).await {
                        Ok(record) => envelope("snapshot", None, Some(topic), &record),
                        Err(why) => error(None, Some(topic), &("read", why)),
                    });
                }
                out
            }
        };
        for text in out {
            if ws.send(Message::Text(text)).await.is_err() {
                return;
            }
        }
    }
}

/// Sends a page the live part of each of its topics at every tick. The stream is polled for the protocol's own sake (a
/// close, a ping); a message of the client is dropped unread.
async fn page_session<S>(state: Arc<AppState>, mut ws: WebSocketStream<S>, topics: Subscriptions)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut tick = ticks(&state);
    loop {
        tokio::select! {
            msg = ws.next() => match msg {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
            _ = tick.tick() => {
                for view in topics.values() {
                    let part = match render_blocking(&state, view.clone(), Shape::Html(Part::Fragment)).await {
                        Ok(part) => part,
                        Err(why) => match ui::unreadable(view.live_id(), &why) {
                            Ok(part) => part,
                            Err(_) => return,
                        },
                    };
                    if ws.send(Message::Text(part)).await.is_err() {
                        return;
                    }
                }
            }
        }
    }
}

/// Answers the upgrade request and runs the session on the upgraded connection.
pub(crate) fn upgrade(state: Arc<AppState>, mut req: Request) -> Response {
    let Ok(response) = create_response_with_body(&req, Body::empty) else {
        return refusal(StatusCode::BAD_REQUEST, "websocket", "not a WebSocket upgrade of version 13");
    };
    let page = match page_topics(req.uri().query().unwrap_or_default()) {
        Ok(page) => page,
        Err((check, why)) => return refusal(StatusCode::BAD_REQUEST, check, &why),
    };
    let upgraded = hyper::upgrade::on(&mut req);
    let slot = req.extensions().get::<Slot>().cloned();
    tokio::spawn(async move {
        let _slot = slot;
        let Ok(io) = upgraded.await else { return };
        let limit = Some(MAX_MESSAGE_BYTES);
        let config = WebSocketConfig { max_message_size: limit, max_frame_size: limit, ..Default::default() };
        let ws = WebSocketStream::from_raw_socket(TokioIo::new(io), Role::Server, Some(config)).await;
        match page {
            Some(topics) => page_session(state, ws, topics).await,
            None => session(state, ws).await,
        }
    });
    response
}
