//! The MCP layer of a service: JSON-RPC over HTTP, as a function from a request to a
//! response. It knows nothing of sockets, so it is tested in-process, and the
//! transport that carries it (an HTTP server) is a separate piece
//! (`crate::service::http`; the exchange is the ADR `signed-call-rides-in-the-mcp-tool-call`).
//!
//! **What a refusal says, and to whom.** Toward a model's client, `pact` names what is wrong (a member's path, the rule). Toward
//! its caller, a service says only that the message was not accepted: a message that is not one JSON object, or has a key
//! twice at any depth, is `-32700` "not a JSON object" with `id` null, naming no member and echoing nothing, so that nobody
//! who is not yet trusted can sound out what the service understands (the client's message is read by `p_ermit::json`).
//!
//! Stateless: no session id, no `initialize` needed first. `tools/call`
//! carries the signed call in `params._meta` (`procession/call`,
//! `procession/call_sig`, each base64), and its arguments must equal the call.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::service::outcome::Outcome;
use crate::service::record::Record;
use crate::service::{Actions, Event, Handled, Service, ToolCall};

/// The only protocol revision this layer speaks.
pub const PROTOCOL_VERSION: &str = "2025-06-18";
/// A request body is at most this.
#[doc(hidden)]
pub const BODY_MAX: usize = 64 * 1024;
const CALL_KEY: &str = "procession/call";
const SIG_KEY: &str = "procession/call_sig";
const PREFIX: &str = "procession/";

/// One HTTP request, as the transport hands it over.
#[doc(hidden)]
#[derive(Debug, Default, Clone)]
pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

/// One HTTP response to send.
#[doc(hidden)]
#[derive(Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    fn status(status: u16) -> Self {
        Self { status, headers: Vec::new(), body: Vec::new() }
    }

    fn json(value: &Value) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: value.to_string().into_bytes(),
        }
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// Where a response is written, a piece at a time: what a transport provides.
/// A failing write means the client is gone.
#[doc(hidden)]
pub trait ResponseWriter {
    /// The status line and headers. Called once, before any `body`.
    ///
    /// # Errors
    /// The client is gone.
    fn head(&mut self, status: u16, headers: &[(String, String)]) -> std::io::Result<()>;

    /// A piece of the body, sent at once (not held back): a keepalive that is
    /// buffered is no keepalive.
    ///
    /// # Errors
    /// The client is gone.
    fn body(&mut self, bytes: &[u8]) -> std::io::Result<()>;
}

/// Collects a response whole, for callers that want an [`HttpResponse`].
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct Collect {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl ResponseWriter for Collect {
    fn head(&mut self, status: u16, headers: &[(String, String)]) -> std::io::Result<()> {
        self.status = status;
        self.headers = headers.to_vec();
        Ok(())
    }

    fn body(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.body.extend_from_slice(bytes);
        Ok(())
    }
}

fn send(out: &mut dyn ResponseWriter, response: &HttpResponse) {
    if out.head(response.status, &response.headers).is_ok() {
        let _ = out.body(&response.body);
    }
}

/// How often something is written while a call waits or runs: well inside the
/// 45 seconds of idle time `pact` allows.
#[doc(hidden)]
pub const KEEPALIVE: Duration = Duration::from_secs(15);
/// How often the wait looks at the clock and the cancel flag.
const TICK: Duration = Duration::from_millis(50);
/// What `pact` reads as one message at most (`crates/p-act/doc/pact.md`, "Toward a service"). A verb's
/// answer is capped at the dispatcher's 1 MiB; wrapped in JSON every byte
/// is at most doubled.
#[doc(hidden)]
pub const MESSAGE_MAX: usize = 4 << 20;
const _: () = assert!(2 * crate::service::answer::ANSWER_CAP + 4096 < MESSAGE_MAX);

/// The MCP server of one service.
pub struct Mcp<'a, A: Actions> {
    service: &'a Service<A>,
    /// The interval of the comment lines on a stream.
    keepalive: Duration,
    /// The clock the interval is counted by, if not the machine's: only this crate's unit tests have the member.
    #[cfg(test)]
    monotonic: Option<Box<dyn Fn() -> Instant + Send + Sync>>,
}

impl<'a, A: Actions> Mcp<'a, A> {
    #[must_use]
    pub fn new(service: &'a Service<A>) -> Self {
        Self {
            service,
            keepalive: KEEPALIVE,
            #[cfg(test)]
            monotonic: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_monotonic(mut self, clock: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        self.monotonic = Some(Box::new(clock));
        self
    }

    /// The machine's clock; in a unit test, the one it put in.
    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(clock) = &self.monotonic {
            return clock();
        }
        Instant::now()
    }

    /// The same layer with another interval between the comment lines of a stream: for tests with a short one. A service
    /// does not set it (`http::Limits` explains why it stays under 45 seconds).
    #[doc(hidden)]
    #[must_use]
    pub fn with_keepalive(mut self, keepalive: Duration) -> Self {
        self.keepalive = keepalive;
        self
    }
}

fn rpc_error(id: &Value, code: i64, message: &str) -> HttpResponse {
    HttpResponse::json(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}))
}

fn rpc_result(id: &Value, result: &Value) -> HttpResponse {
    HttpResponse::json(&json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

impl<A: Actions> Mcp<'_, A> {
    /// Handles one HTTP request and returns the response whole. A call that
    /// streams is collected: its body is the event stream.
    pub fn handle(&self, request: &HttpRequest, cancel: &AtomicBool) -> HttpResponse {
        let mut collected = Collect::default();
        self.serve(request, cancel, &mut collected);
        HttpResponse { status: collected.status, headers: collected.headers, body: collected.body }
    }

    /// Handles one HTTP request, writing the response to `out` as it comes.
    /// `cancel` is set by the transport when the client's connection goes away
    /// while a call waits; a write that fails has the same effect.
    pub fn serve(&self, request: &HttpRequest, cancel: &AtomicBool, out: &mut dyn ResponseWriter) {
        if request.path != "/mcp" {
            return send(out, &HttpResponse::status(404));
        }
        if request.method != "POST" {
            return send(out, &HttpResponse::status(405).with("Allow", "POST"));
        }
        if request.header("Origin").is_some() {
            return send(out, &HttpResponse::status(403));
        }
        if request.header("MCP-Protocol-Version").is_some_and(|v| v != PROTOCOL_VERSION) {
            return send(out, &HttpResponse::status(400));
        }
        let accepts = request.header("Accept").unwrap_or("");
        if !(accepts.contains("application/json") && accepts.contains("text/event-stream")) {
            return send(out, &HttpResponse::status(406));
        }
        if !request.header("Content-Type").is_some_and(|t| t.starts_with("application/json")) {
            return send(out, &HttpResponse::status(415));
        }
        if request.body.len() > BODY_MAX {
            return send(out, &HttpResponse::status(413));
        }
        // The agent's message is decided on (the call in `_meta`, the arguments): read by the one strict reader, which refuses a
        // repeated key at any depth (never the first, never the last) and echoes nothing. Refused like any malformed message.
        let Ok(Value::Object(message)) = p_ermit::json::parse_slice(&request.body) else {
            return send(out, &rpc_error(&Value::Null, -32700, "not a JSON object"));
        };
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            // A response from the client, or nonsense: nothing to answer.
            return send(out, &HttpResponse::status(202));
        };
        let Some(id) = message.get("id").cloned() else {
            // A notification (`initialized`, `cancelled`): accepted, no body.
            return send(out, &HttpResponse::status(202));
        };
        if !matches!(id, Value::String(_) | Value::Number(_)) {
            return send(out, &rpc_error(&Value::Null, -32600, "bad id"));
        }
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let plain = match method {
            "initialize" => rpc_result(
                &id,
                &json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": self.service.actions.name(), "version": env!("CARGO_PKG_VERSION")},
                    "instructions": self.service.actions.instructions(),
                }),
            ),
            "ping" => rpc_result(&id, &json!({})),
            "tools/list" => rpc_result(&id, &json!({"tools": self.service.actions.listing()})),
            "tools/call" => return self.call(&id, &params, cancel, out),
            _ => rpc_error(&id, -32601, "method not found"),
        };
        send(out, &plain);
    }

    fn call(&self, id: &Value, params: &Value, cancel: &AtomicBool, out: &mut dyn ResponseWriter) {
        let bad = |out: &mut dyn ResponseWriter, why: &str| send(out, &rpc_error(id, -32602, why));
        let Some(params) = params.as_object() else { return bad(out, "params must be an object") };
        let Some(name) = params.get("name").and_then(Value::as_str) else { return bad(out, "name is needed") };
        if !self.service.actions.catalogue().iter().any(|tool| tool.tool_name() == name) {
            return bad(out, "unknown tool");
        }
        let empty = Map::new();
        let arguments = match params.get("arguments") {
            None => &empty,
            Some(Value::Object(arguments)) => arguments,
            Some(_) => return bad(out, "arguments must be an object"),
        };
        // `additionalProperties: false`: `wait_seconds` is not ours (`pact` adds it to the schema it shows the model
        // and strips it before it composes the call), so a call that carries it is refused like any unknown argument.
        if arguments.keys().any(|key| !matches!(key.as_str(), "params" | "claim")) {
            return bad(out, "an argument that the tool does not have");
        }
        let Some(Value::Array(list)) = arguments.get("params") else {
            return bad(out, "params is needed, an array of strings");
        };
        let Some(call_params) = list.iter().map(|v| v.as_str().map(String::from)).collect::<Option<Vec<_>>>() else {
            return bad(out, "params must be strings");
        };
        let claim = match arguments.get("claim") {
            None => None,
            Some(Value::String(text)) => Some(text.as_str()),
            Some(_) => return bad(out, "claim must be a string"),
        };
        let Some(Value::Object(meta)) = params.get("_meta") else { return bad(out, "_meta with the call is needed") };
        if meta.keys().any(|key| key.starts_with(PREFIX) && key != CALL_KEY && key != SIG_KEY) {
            return bad(out, "a procession/ key that does not exist");
        }
        let (Some(Value::String(call)), Some(Value::String(call_sig))) = (meta.get(CALL_KEY), meta.get(SIG_KEY)) else {
            return bad(out, "procession/call and procession/call_sig are needed, as strings");
        };
        let token = match meta.get("progressToken") {
            Some(token @ (Value::String(_) | Value::Number(_))) => Some(token.clone()),
            _ => None,
        };
        let tool = ToolCall { name, params: &call_params, claim, call, call_sig };
        self.run(id, &tool, token, cancel, out);
    }

    /// Runs the call on a worker and streams from here. The response head is
    /// sent **as soon as the service has accepted the call** (it passed its
    /// first checks and has a place to wait), when the client sent a
    /// `progressToken`; from then a comment line goes out at least every
    /// `keepalive`, while the person is asked and while the verb runs, so that
    /// a client that treats silence as a dead connection does not. A call
    /// refused before that is answered as plain JSON. A write that fails, or
    /// `cancel`, cancels the call.
    fn run(
        &self,
        id: &Value,
        tool: &ToolCall<'_>,
        token: Option<Value>,
        cancel: &AtomicBool,
        out: &mut dyn ResponseWriter,
    ) {
        enum Msg {
            Event(Event),
            Done(Handled),
        }
        let gone = AtomicBool::new(false);
        let (tx, rx) = mpsc::channel();
        let done = std::thread::scope(|scope| {
            let (tx_events, gone_ref) = (tx.clone(), &gone);
            scope.spawn(move || {
                let handled = self.service.handle_with(tool, gone_ref, &|event| {
                    let _ = tx_events.send(Msg::Event(event));
                });
                let _ = tx.send(Msg::Done(handled));
            });
            let (mut streaming, mut last) = (false, self.now());
            loop {
                let write = |out: &mut dyn ResponseWriter, bytes: &[u8]| {
                    if out.body(bytes).is_err() {
                        gone.store(true, Ordering::SeqCst);
                    }
                };
                match rx.recv_timeout(TICK) {
                    Ok(Msg::Event(event)) => {
                        if token.is_none() {
                            continue;
                        }
                        if !streaming {
                            if event != Event::Accepted {
                                continue;
                            }
                            let headers = [
                                ("Content-Type".to_string(), "text/event-stream".to_string()),
                                ("Cache-Control".to_string(), "no-cache".to_string()),
                            ];
                            if out.head(200, &headers).is_err() {
                                gone.store(true, Ordering::SeqCst);
                            }
                            streaming = true;
                            last = self.now();
                        }
                    }
                    Ok(Msg::Done(handled)) => break (handled, streaming),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if cancel.load(Ordering::SeqCst) {
                            gone.store(true, Ordering::SeqCst);
                        }
                        if streaming && self.now().saturating_duration_since(last) >= self.keepalive {
                            write(out, b": keepalive\n\n");
                            last = self.now();
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        break (Handled::BadParams("the call could not be handled"), streaming);
                    }
                }
            }
        });
        let (handled, streaming) = done;
        let response = match handled {
            Handled::Cancelled => return,
            Handled::BadParams(why) => rpc_error(id, -32602, why),
            Handled::Busy => HttpResponse::status(503).with("Retry-After", "5"),
            Handled::Outcome { outcome, id: call_id } => rpc_result(id, &tool_result(&outcome, &call_id)),
        };
        if streaming {
            let _ =
                out.body(format!("event: message\ndata: {}\n\n", String::from_utf8_lossy(&response.body)).as_bytes());
        } else {
            send(out, &response);
        }
    }
}

/// The result of a tool call: the outcome object first, then the verb's answer.
#[doc(hidden)]
pub fn tool_result(outcome: &Outcome, call_id: &str) -> Value {
    // The records, as objects: what the structured result carries, and what the counts are made of.
    let records: Vec<Value> = match outcome {
        Outcome::Done { answer, .. } => answer.lines().filter_map(|l| p_ermit::json::parse(l).ok()).collect(),
        _ => Vec::new(),
    };
    let counted = |member: &str| records.iter().filter(|r| r.get(member).is_some()).count() as u64;
    let mut line = Record::new("outcome").str("outcome", outcome.word());
    let mut structured = serde_json::Map::new();
    structured.insert("outcome".into(), json!(outcome.word()));
    if let Some(reason) = outcome.reason() {
        line = line.str("reason", reason);
        structured.insert("reason".into(), json!(reason));
    }
    if let Outcome::Done { rc, .. } = outcome {
        line = line.num("rc", u64::from(*rc));
        structured.insert("rc".into(), json!(rc));
    }
    line = line.str("id", call_id);
    structured.insert("id".into(), json!(call_id));
    if matches!(outcome, Outcome::Done { .. }) {
        // The counts of the answer, in the text line as well as in the structured result.
        let (n, escaped, clipped) = (records.len() as u64, counted("escaped"), counted("clipped"));
        line = line.num("records", n).num("escaped_records", escaped).num("clipped_records", clipped);
        structured.insert("records".into(), Value::Array(records));
        structured.insert("escaped_records".into(), json!(escaped));
        structured.insert("clipped_records".into(), json!(clipped));
    }
    let mut content = vec![json!({"type": "text", "text": line.line()})];
    if RECORDS_IN_TEXT
        && let Outcome::Done { answer, .. } = outcome
        && !answer.is_empty()
    {
        content.push(json!({"type": "text", "text": answer.trim_end()}));
    }
    json!({
        "content": content,
        "structuredContent": Value::Object(structured),
        "isError": !matches!(outcome, Outcome::Done { rc: 0, .. })
    })
}

/// Whether the records are also in the text blocks of a result. They are not: structured content carries them,
/// and the text block only the outcome line with the counts. (`pact` reads `structuredContent`, and frames the
/// records itself; the text shape would be escaped by it as a whole.)
#[doc(hidden)]
pub const RECORDS_IN_TEXT: bool = false;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_that_is_not_one_json_object_or_has_a_key_twice_is_only_not_accepted() {
        // The answer is the same for every such message: a code, a fixed message, `id` null, nothing of the message.
        let service = crate::service::tests::demo_rig();
        let mcp = Mcp::new(&service);
        let headers = vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("Accept".to_owned(), "application/json, text/event-stream".to_owned()),
        ];
        for body in [
            "",
            "[]",
            "not json",
            r#"{"jsonrpc":"2.0","id":1,"method":"ping","method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":1,"id":2,"method":"ping"}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"_meta":{"a":1,"a":2}}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"x","arguments":{"params":[],"params":[]}}}"#,
        ] {
            let request = HttpRequest {
                method: "POST".into(),
                path: "/mcp".into(),
                headers: headers.clone(),
                body: body.as_bytes().to_vec(),
            };
            let response = mcp.handle(&request, &AtomicBool::new(false));
            assert_eq!(response.status, 200, "{body}");
            let answer: Value = serde_json::from_slice(&response.body).unwrap();
            assert_eq!(
                answer,
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "not a JSON object"}}),
                "{body}"
            );
        }
    }

    #[test]
    fn a_record_with_a_repeated_key_is_never_read_as_the_first_or_the_last() {
        // The answer writer refuses such a record upstream; this is the second line of defence, one reader for outside JSON.
        let answer = "{\"type\":\"a\",\"x\":1,\"x\":2}\n{\"type\":\"b\",\"n\":{\"k\":1,\"k\":1}}\n{\"type\":\"c\"}\n";
        let done = tool_result(&Outcome::Done { rc: 0, answer: answer.into() }, "i");
        assert_eq!(
            done["structuredContent"]["records"],
            json!([{"type": "c"}]),
            "only the record that has no key twice"
        );
    }

    #[test]
    fn the_result_of_a_tool_call_starts_with_the_outcome_object() {
        let done = tool_result(&Outcome::Done { rc: 0, answer: "{\"type\":\"header\"}\n".into() }, "i");
        assert_eq!(done["isError"], false);
        assert_eq!(
            done["content"][0]["text"],
            "{\"type\":\"outcome\",\"outcome\":\"done\",\"rc\":0,\"id\":\"i\",\"records\":1,\"escaped_records\":0,\"clipped_records\":0}"
        );
        // The structured result: named fields, the records as objects.
        assert_eq!(
            done["structuredContent"],
            json!({"outcome": "done", "rc": 0, "id": "i", "records": [{"type": "header"}], "escaped_records": 0, "clipped_records": 0})
        );
        // The records are in the structured content only; the text is the outcome line and the counts.
        assert_eq!(done["content"].as_array().unwrap().len(), 1);
        let refused = tool_result(&Outcome::Refused(crate::service::outcome::Why::TryLater), "i");
        assert_eq!(refused["isError"], true);
        assert_eq!(
            refused["content"][0]["text"],
            "{\"type\":\"outcome\",\"outcome\":\"refused\",\"reason\":\"try-later\",\"id\":\"i\"}"
        );
        assert_eq!(refused["content"].as_array().unwrap().len(), 1);
        // A call that was carried out and did not complete: an error, no code, no result.
        let failed = tool_result(&Outcome::Failed, "i");
        assert_eq!(failed["isError"], true);
        assert_eq!(failed["content"][0]["text"], "{\"type\":\"outcome\",\"outcome\":\"failed\",\"id\":\"i\"}");
        assert_eq!(failed["content"].as_array().unwrap().len(), 1);
        assert_eq!(failed["structuredContent"], json!({"outcome": "failed", "id": "i"}), "no records, no code");
        assert_eq!(
            tool_result(&Outcome::Declined, "i")["content"][0]["text"],
            "{\"type\":\"outcome\",\"outcome\":\"declined\",\"id\":\"i\"}"
        );
    }
}
