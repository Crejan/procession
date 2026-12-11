//! The MCP server toward the model's client, newline-delimited JSON-RPC on a
//! byte stream (`crates/p-act/doc/pact.md`, "Toward the model"): `initialize`, `ping`,
//! `tools/list`, `tools/call` and `notifications/cancelled`. Anything else is
//! `method not found`. What it does with a call is `compose` and `outcome`; how
//! the request reaches a service is the [`Transport`].

use super::bundle::AgentKey;
use super::catalogue::Catalogue;
use super::compose::prepare;
use super::outcome::{Class, ModelResult, Outcome, from_response, from_transport_error, outcome_line};
use super::rt::{Clock, Random};
use super::transport::{CancelToken, Transport};
use super::{MAX_HELD, MAX_WAITING, PROGRESS_TEXT, Service, Settings};
use crate::exchange::LineReader;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

/// A message from the model's client is at most this long.
pub const MAX_MESSAGE: usize = 1024 * 1024;
/// The protocol revisions `pact` speaks.
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// What the model reads once, in plain words.
pub const INSTRUCTIONS: &str = "These tools call services on other machines. Each tool takes the machine as its argument host, one of the hosts its schema lists, and one call is for one host. A call may need your person's approval and then waits for it, up to its deadline. The first text of every result is one line of JSON with an outcome. done: it ran; the answer follows. declined: your person said no; do not repeat it unless they ask. refused: someone said no without asking your person; not-allowed means change your plan, invalid means fix the call, try-later means wait and ask again. expired: nothing was done; you may ask again as a new call after telling your person. unavailable: nothing was done, and trying again is safe. failed: the call was approved and the action was started, and it did not complete; there is no result and something may have happened on the host; do not repeat an action that changes something blindly, find out what happened first. unknown: the call was sent and whether it ran is not known; before you repeat anything that changes something, find out by a query.";

/// Everything a session needs; shared by the sessions of one `pact serve`.
pub struct Context {
    pub services: Vec<Service>,
    pub catalogue: RwLock<Catalogue>,
    pub key: AgentKey,
    pub settings: Settings,
    pub transport: Box<dyn Transport>,
    pub clock: Box<dyn Clock>,
    pub random: Box<dyn Random>,
    /// Where `pact` says what it did: the call's identifier and hash, what was dropped, what went wrong. Never key material.
    pub log: Box<dyn Fn(&str) + Send + Sync>,
    /// How often a progress notification goes to the model's client while a call waits.
    pub progress_interval: Duration,
    places: Arc<Places>,
    rpc_id: AtomicU64,
}

impl Context {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        services: Vec<Service>,
        catalogue: Catalogue,
        key: AgentKey,
        settings: Settings,
        transport: Box<dyn Transport>,
        clock: Box<dyn Clock>,
        random: Box<dyn Random>,
        log: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Context {
        Context {
            services,
            catalogue: RwLock::new(catalogue),
            key,
            settings,
            transport,
            clock,
            random,
            log,
            progress_interval: super::PROGRESS_INTERVAL,
            places: Arc::default(),
            rpc_id: AtomicU64::new(1),
        }
    }

    /// Ask the services for their tools again ([`Catalogue::refreshed`]). Until they have answered the last list stands.
    pub fn refresh(&self) {
        let last = self.catalogue.read().map(|c| c.clone()).unwrap_or_default();
        let (catalogue, dropped) = last.refreshed(&self.services, &self.settings, &*self.transport);
        dropped.iter().for_each(|d| (self.log)(d));
        if let Ok(mut c) = self.catalogue.write() {
            *c = catalogue;
        }
    }
}

/// The places of the calls that wait (`MAX_WAITING`), and the calls held for one in the order they came (`MAX_HELD`).
#[derive(Default)]
struct Places {
    state: Mutex<PlacesState>,
    changed: Condvar,
}

#[derive(Default)]
struct PlacesState {
    waiting: usize,
    held: VecDeque<u64>,
    next_ticket: u64,
}

/// A place taken, given back when dropped.
struct Place<'a>(&'a Places);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.lock().waiting -= 1;
        self.0.changed.notify_all();
    }
}

/// Why a call got no place.
enum NoPlace {
    /// `MAX_HELD` calls are held already.
    Full,
    /// The call was cancelled while it was held.
    Cancelled,
}

impl Places {
    fn lock(&self) -> MutexGuard<'_, PlacesState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place for one call: at once if one is free and nobody is held before it, else after the calls held before it,
    /// held until then. Nothing of the call is composed or signed while it is held.
    fn take(self: &Arc<Self>, cancel: &CancelToken) -> Result<Place<'_>, NoPlace> {
        let mut s = self.lock();
        if s.waiting < MAX_WAITING && s.held.is_empty() {
            s.waiting += 1;
            return Ok(Place(self));
        }
        if s.held.len() >= MAX_HELD {
            return Err(NoPlace::Full);
        }
        let ticket = s.next_ticket;
        s.next_ticket += 1;
        s.held.push_back(ticket);
        drop(s);
        let places = Arc::clone(self);
        cancel.on_cancel(move || {
            // Under the lock, so that a holder between its check and its wait cannot miss it.
            let _s = places.lock();
            places.changed.notify_all();
        });
        let mut s = self.lock();
        loop {
            if cancel.is_cancelled() {
                s.held.retain(|t| *t != ticket);
                drop(s);
                self.changed.notify_all();
                return Err(NoPlace::Cancelled);
            }
            if s.waiting < MAX_WAITING && s.held.front() == Some(&ticket) {
                s.held.pop_front();
                s.waiting += 1;
                drop(s);
                // The next held call may find a place free too.
                self.changed.notify_all();
                return Ok(Place(self));
            }
            s = self.changed.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
    }

    #[cfg(test)]
    fn held(&self) -> usize {
        self.lock().held.len()
    }
}

/// The output stream, written one whole message at a time.
struct Out(Mutex<Box<dyn Write + Send>>);

impl Out {
    fn send(&self, message: &Value) {
        let mut line = super::canon::bytes(message);
        line.push(b'\n');
        if let Ok(mut w) = self.0.lock() {
            // A client that has gone is noticed by the reader; there is nobody to tell here.
            let _ = w.write_all(&line).and_then(|()| w.flush());
        }
    }

    fn result(&self, id: &Value, result: Value) {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    fn error(&self, id: &Value, code: i64, message: &str) {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}));
    }
}

/// Serve one client on `input` and `output` until it ends its input. Calls still waiting then are cancelled.
pub fn serve(ctx: &Arc<Context>, input: impl Read, output: impl Write + Send + 'static) -> io::Result<()> {
    let out = Arc::new(Out(Mutex::new(Box::new(output))));
    let inflight: Arc<Mutex<HashMap<String, CancelToken>>> = Arc::new(Mutex::new(HashMap::new()));
    let mut workers = Vec::new();
    let mut lines = LineReader::with_limit(input, MAX_MESSAGE);
    loop {
        let line = match lines.read_line() {
            Ok(Some(l)) => l,
            Ok(None) => break,
            Err(e) => {
                (ctx.log)(&format!("the client's input ended badly: {e}"));
                break;
            }
        };
        // A repeated key at any depth is refused: never read as the first or the last (`p_ermit::json`).
        let message = match p_ermit::json::parse_slice(&line) {
            Ok(message) => message,
            // Not JSON: a parse error. A key twice: an invalid request, with its path in a message of this program's own
            // and **`id` null**, since the id of such a message is not taken from it (`id` may be the repeated member).
            // Nothing of it is acted on.
            Err(e @ p_ermit::json::JsonError::DuplicateKey { .. }) => {
                out.error(&Value::Null, -32600, &format!("invalid request: {e}"));
                continue;
            }
            Err(_) => {
                out.error(&Value::Null, -32700, "parse error");
                continue;
            }
        };
        let Some(object) = message.as_object() else {
            out.error(&Value::Null, -32600, "a message is one JSON object");
            continue;
        };
        let id = object.get("id").cloned();
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            // A response from the client to something `pact` never asked, or garbage.
            if id.is_some() && !object.contains_key("result") && !object.contains_key("error") {
                out.error(id.as_ref().unwrap_or(&Value::Null), -32600, "no method");
            }
            continue;
        };
        match (method, id) {
            ("initialize", Some(id)) => out.result(&id, initialize(&params)),
            ("ping", Some(id)) => out.result(&id, json!({})),
            ("tools/list", Some(id)) => {
                let tools = ctx.catalogue.read().map(|c| c.to_mcp()).unwrap_or_else(|_| json!([]));
                out.result(&id, json!({"tools": tools}));
            }
            ("tools/call", Some(id)) => {
                let Some(name) = params.get("name").and_then(Value::as_str).map(str::to_owned) else {
                    out.error(&id, -32602, "tools/call needs a name");
                    continue;
                };
                let token = CancelToken::default();
                if let Ok(mut m) = inflight.lock() {
                    m.insert(super::canon::line(&id), token.clone());
                }
                let (ctx, out, inflight) = (Arc::clone(ctx), Arc::clone(&out), Arc::clone(&inflight));
                workers.push(std::thread::spawn(move || {
                    let result = call(&ctx, &out, &name, &params, &token);
                    if let Ok(mut m) = inflight.lock() {
                        m.remove(&super::canon::line(&id));
                    }
                    // A cancelled request gets no response (MCP, cancellation).
                    if !token.is_cancelled() {
                        out.result(&id, result);
                    }
                }));
            }
            ("notifications/cancelled", None) => {
                if let (Some(rid), Ok(m)) = (params.get("requestId"), inflight.lock())
                    && let Some(t) = m.get(&super::canon::line(rid))
                {
                    t.cancel();
                }
            }
            (_, None) => {} // `notifications/initialized` and every other notification
            (_, Some(id)) => out.error(&id, -32601, "method not found"),
        }
    }
    // The client has gone: nobody will read an answer, so nothing is waited for.
    if let Ok(m) = inflight.lock() {
        m.values().for_each(CancelToken::cancel);
    }
    workers.into_iter().for_each(|w| {
        let _ = w.join();
    });
    Ok(())
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked.filter(|v| PROTOCOL_VERSIONS.contains(v)).unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {"listChanged": false}},
        "serverInfo": {"name": "pact", "version": env!("CARGO_PKG_VERSION")},
        "instructions": INSTRUCTIONS
    })
}

/// A progress token of the model's client is a string or a number, which `pact` gives back as it came.
fn client_progress_token(params: &Value) -> Option<Value> {
    params.get("_meta")?.get("progressToken").filter(|t| t.is_string() || t.is_number()).cloned()
}

/// One tool call without a client: the same code path as `tools/call`, for `pact call`.
#[must_use]
pub fn call_once(ctx: &Context, name: &str, arguments: &Value) -> Value {
    let out = Out(Mutex::new(Box::new(io::sink())));
    call(ctx, &out, name, &json!({"name": name, "arguments": arguments}), &CancelToken::default())
}

fn call(ctx: &Context, out: &Out, name: &str, params: &Value, cancel: &CancelToken) -> Value {
    // While it is held or waits, the model's client hears every 15 seconds that it does; one fixed text, never a
    // service's.
    let (stop, ticks) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        if let Some(token) = client_progress_token(params) {
            let interval = ctx.progress_interval;
            scope.spawn(move || {
                let mut n = 0u64;
                while let Err(RecvTimeoutError::Timeout) = ticks.recv_timeout(interval) {
                    n += 1;
                    out.send(&json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": token, "progress": n, "message": PROGRESS_TEXT}}));
                }
            });
        }
        // At most `MAX_WAITING` calls wait at once; one more is held, unsigned, until a place is free, so no deadline runs
        // while it is held. Over `MAX_HELD` held, a call is told to try later, and nothing is signed for it.
        let result = match ctx.places.take(cancel) {
            Ok(place) => {
                let result = call_waiting(ctx, name, params, cancel);
                drop(place);
                result
            }
            Err(NoPlace::Full) => {
                (ctx.log)(&format!("a call was refused: {MAX_WAITING} calls wait and {MAX_HELD} are held"));
                let line = outcome_line(Outcome::Refused(Class::TryLater), None);
                json!({"content": [{"type": "text", "text": line}], "isError": true})
            }
            // Nobody reads it: a cancelled request gets no response.
            Err(NoPlace::Cancelled) => ModelResult::model_error("the call was cancelled"),
        };
        drop(stop); // wakes the ticker, which ends
        result
    })
}

fn call_waiting(ctx: &Context, name: &str, params: &Value, cancel: &CancelToken) -> Value {
    let found = ctx.catalogue.read().ok().and_then(|c| c.find(name).cloned());
    let Some(tool) = found else {
        // The model's own name, escaped and cut (`model_error` escapes the whole message again, so cut first).
        let shown = p_ermit::text::escape_clipped(name, 60).text;
        return ModelResult::model_error(&format!("there is no tool `{shown}`"));
    };
    let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
    let prepared = match prepare(&ctx.key, &ctx.settings, &*ctx.clock, &*ctx.random, &ctx.services, &tool, &arguments) {
        Ok(p) => p,
        Err(e) => return ModelResult::model_error(&e.0),
    };
    let service = &prepared.service;
    (ctx.log)(&format!(
        "call {} {} to {}@{} until {}",
        prepared.id, prepared.call_hash, service.name, service.host, prepared.deadline
    ));
    let request = prepared.request(ctx.rpc_id.fetch_add(1, Ordering::SeqCst));
    let posted = ctx.transport.post(service, &request, cancel);
    let (result, log) = match posted {
        Ok(response) => from_response(&response, &prepared.id),
        Err(e) => {
            let (r, l) = from_transport_error(&e, &prepared.id);
            (r, Some(l))
        }
    };
    if let Some(l) = log {
        (ctx.log)(&format!("call {}: {l}", prepared.id));
    }
    result.to_mcp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::Call;
    use crate::pact::bundle::Bundle;
    use crate::pact::fixture::Fixture;
    use crate::pact::outcome::UNKNOWN_TEXT;
    use crate::pact::rt::{SystemClock, SystemRandomSource};
    use crate::pact::transport::{Memory, TransportError};
    use crate::sign::{PublicKey, signature_from_base64, verify_call};
    use crate::testing::{HANG_GUARD, holds, recv};
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::AtomicBool;
    use std::thread::JoinHandle;

    type Handler = dyn Fn(&Service, &Value, &CancelToken) -> Result<Value, TransportError> + Send + Sync;

    const A: &str = "a.example";

    fn on_a() -> Value {
        json!({"host": A})
    }

    fn schema() -> Value {
        json!({"type": "object", "properties": {"params": {"type": "array", "maxItems": 3, "items": {"type": "string", "maxLength": 64}}, "claim": {"type": "string", "maxLength": 200}}, "additionalProperties": false})
    }

    fn listing() -> Value {
        json!({"jsonrpc": "2.0", "id": 1, "result": {"tools": [{"name": "rt_procs", "description": "Rated: internal, none, none. Lists processes.", "inputSchema": schema(), "_meta": {"procession/host_text": false}}]}})
    }

    fn done(request: &Value, rc: i64, text: &str) -> Value {
        // The service answers for the call it was given.
        let call =
            Call::parse(STANDARD.decode(request["params"]["_meta"]["procession/call"].as_str().unwrap()).unwrap())
                .unwrap();
        let first = json!({"type": "outcome", "outcome": "done", "id": call.id().as_str(), "rc": rc}).to_string();
        json!({"jsonrpc": "2.0", "id": request["id"], "result": {"content": [{"type": "text", "text": first}, {"type": "text", "text": text}], "isError": rc != 0}})
    }

    struct Env {
        f: Fixture,
        transport: Arc<Memory>,
        ctx: Arc<Context>,
        log: Arc<Mutex<Vec<String>>>,
    }

    fn env_with(
        handler: impl Fn(&Service, &Value, &CancelToken) -> Result<Value, TransportError> + Send + Sync + 'static,
        interval: Duration,
        hosts: &[&str],
    ) -> Env {
        let f = Fixture::new("alice", &["extension:groups@procession=admins"]);
        let now = "2026-11-11T15:00:00Z".parse().unwrap();
        let key = Bundle::parse(&f.bundle(&Fixture::default_config("http://127.0.0.1:1/")), now).unwrap().key;
        let services: Vec<Service> = hosts
            .iter()
            .map(|h| Service { host: (*h).into(), name: "probe".into(), url: format!("http://127.0.0.1:1/{h}") })
            .collect();
        let handler: Box<Handler> = Box::new(handler);
        let transport =
            Arc::new(Memory::new(
                move |s, r, c| if r["method"] == "tools/list" { Ok(listing()) } else { handler(s, r, c) },
            ));
        let settings = Settings::new(120, Some(1));
        let (catalogue, _) = Catalogue::build(&services, &settings, &*transport);
        let log = Arc::new(Mutex::new(Vec::new()));
        let lines = Arc::clone(&log);
        let mut ctx = Context::new(
            services,
            catalogue,
            key,
            settings,
            Box::new(Arc::clone(&transport)),
            Box::new(SystemClock),
            Box::new(SystemRandomSource::default()),
            Box::new(move |l| lines.lock().unwrap().push(l.to_owned())),
        );
        ctx.progress_interval = interval;
        Env { f, transport, ctx: Arc::new(ctx), log }
    }

    fn env(
        handler: impl Fn(&Service, &Value, &CancelToken) -> Result<Value, TransportError> + Send + Sync + 'static,
    ) -> Env {
        // No tick of the ticker in any test.
        env_with(handler, HANG_GUARD * 30, &["a.example"])
    }

    struct Client {
        w: UnixStream,
        r: BufReader<UnixStream>,
        server: Option<JoinHandle<io::Result<()>>>,
    }

    fn connect(ctx: &Arc<Context>) -> Client {
        let (a, b) = UnixStream::pair().unwrap();
        a.set_read_timeout(Some(HANG_GUARD)).unwrap();
        let ctx = Arc::clone(ctx);
        let reader = b.try_clone().unwrap();
        let server = std::thread::spawn(move || serve(&ctx, reader, b));
        Client { r: BufReader::new(a.try_clone().unwrap()), w: a, server: Some(server) }
    }

    impl Client {
        // A write to a session that has already ended (it closed its end first) fails with `Broken pipe`: what the
        // test is about shows in what `recv` finds (`the server closed`) and in `finish`, not in this call.
        fn send(&mut self, v: &Value) {
            let _ = self.w.write_all(format!("{v}\n").as_bytes());
        }

        fn raw(&mut self, s: &str) {
            let _ = self.w.write_all(format!("{s}\n").as_bytes());
        }

        fn recv(&mut self) -> Value {
            let mut line = String::new();
            // A server that has closed may reset instead of ending the stream (macOS): either is "closed".
            let read = self.r.read_line(&mut line);
            assert!(!line.is_empty(), "the server closed, or said nothing: {read:?}");
            serde_json::from_str(&line).unwrap()
        }

        fn call(&mut self, id: u64, name: &str, arguments: &Value, meta: Option<Value>) {
            let mut params = json!({"name": name, "arguments": arguments});
            if let Some(m) = meta {
                params["_meta"] = m;
            }
            self.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params}));
        }

        fn finish(mut self) {
            // `NotConnected` if the server has already ended and closed its end; the server's result is the point.
            let _ = self.w.shutdown(std::net::Shutdown::Write);
            self.server.take().unwrap().join().unwrap().unwrap();
        }
    }

    fn first_text(result: &Value) -> Value {
        serde_json::from_str(result["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn the_protocol_basics() {
        let e = env(|_, _, _| unreachable!());
        let mut c = connect(&e.ctx);
        c.send(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "x", "version": "1"}}}));
        let r = c.recv();
        assert_eq!(r["id"], 1);
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["capabilities"], json!({"tools": {"listChanged": false}}));
        assert_eq!(r["result"]["serverInfo"]["name"], "pact");
        assert_eq!(r["result"]["instructions"], INSTRUCTIONS);
        for word in
            ["done", "declined", "refused", "expired", "unavailable", "unknown", "not-allowed", "invalid", "try-later"]
        {
            assert!(INSTRUCTIONS.contains(word), "{word}");
        }
        assert!(INSTRUCTIONS.contains("argument host") && INSTRUCTIONS.contains("one call is for one host"));
        c.send(
            &json!({"jsonrpc": "2.0", "id": "a", "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}),
        );
        let r = c.recv();
        assert_eq!((r["id"].clone(), r["result"]["protocolVersion"].clone()), (json!("a"), json!("2025-06-18")));
        c.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        c.send(&json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}));
        assert_eq!(c.recv()["result"], json!({}));
        c.send(&json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}));
        let r = c.recv();
        assert_eq!(r["result"]["tools"][0]["name"], "rt_procs");
        assert_eq!(r["result"]["tools"][0]["inputSchema"]["properties"]["params"]["maxItems"], 3);
        assert_eq!(r["result"]["tools"][0]["inputSchema"]["properties"]["wait_seconds"]["maximum"], 120);
        assert_eq!(r["result"]["tools"][0]["inputSchema"]["properties"]["host"]["enum"], json!([A]));
        assert_eq!(r["result"]["tools"][0]["inputSchema"]["required"], json!(["host"]));
        // Everything else is method not found, with the client's own id; notifications are ignored.
        for method in
            ["resources/list", "prompts/list", "sampling/createMessage", "completion/complete", "logging/setLevel"]
        {
            c.send(&json!({"jsonrpc": "2.0", "id": 9, "method": method}));
            let r = c.recv();
            assert_eq!((r["id"].clone(), r["error"]["code"].clone()), (json!(9), json!(-32601)), "{method}");
        }
        c.send(&json!({"jsonrpc": "2.0", "method": "resources/updated"}));
        // Garbage gets an error and the session goes on.
        c.raw("not json");
        assert_eq!(c.recv()["error"]["code"], -32700);
        c.raw("[1]");
        assert_eq!(c.recv()["error"]["code"], -32600);
        c.send(&json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {}}));
        assert_eq!(c.recv()["error"]["code"], -32602);
        c.send(&json!({"jsonrpc": "2.0", "id": 5, "method": "ping"}));
        assert_eq!(c.recv()["id"], 5);
        c.finish();
    }

    #[test]
    fn a_tool_call_reaches_the_service_signed_and_the_answer_comes_back() {
        let e = env(|_, r, _| Ok(done(r, 0, r#"{"pid":1}"#)));
        let mut c = connect(&e.ctx);
        c.call(7, "rt_procs", &json!({"host": A, "params": ["pid=1"], "claim": "why", "wait_seconds": 30}), None);
        let r = c.recv();
        assert_eq!(r["id"], 7);
        assert_eq!(r["result"]["isError"], false);
        assert_eq!(r["result"]["content"][1]["text"], r#"{"pid":1}"#);
        let line = first_text(&r);
        assert_eq!((line["outcome"].clone(), line["rc"].clone()), (json!("done"), json!(0)));
        c.finish();

        let sent = e.transport.sent();
        let calls: Vec<_> = sent.iter().filter(|(_, r)| r["method"] == "tools/call").collect();
        assert_eq!(calls.len(), 1);
        let (service, request) = calls[0];
        assert_eq!(service, &e.ctx.services[0]);
        let params = &request["params"];
        assert_eq!(params["name"], "rt_procs");
        assert_eq!(params["arguments"], json!({"params": ["pid=1"], "claim": "why"}));
        let call = Call::parse(STANDARD.decode(params["_meta"]["procession/call"].as_str().unwrap()).unwrap()).unwrap();
        let sig = signature_from_base64(params["_meta"]["procession/call_sig"].as_str().unwrap()).unwrap();
        assert_eq!(verify_call(&call, &sig, &PublicKey::read(&e.f.delegation_pub()).unwrap()).unwrap(), "alice");
        assert_eq!(line["id"], call.id().as_str());
    }

    #[test]
    fn the_models_mistakes_and_unknown_tools_are_results_and_sign_nothing() {
        let e = env(|_, _, _| unreachable!("nothing may be sent"));
        let mut c = connect(&e.ctx);
        for (i, (name, args, expected)) in [
            ("rt_procs", json!({"host": A, "params": ["a", "b", "c", "d"]}), "at most 3"),
            ("rt_procs", json!({"host": A, "nope": 1}), "no argument"),
            ("rt_procs", json!({"host": A, "params": [1]}), "array of strings"),
            ("rt_procs", json!({"params": ["a"]}), "host is missing"),
            ("rt_procs", json!({"host": 1, "params": ["a"]}), "host must be a string"),
            ("rt_procs", json!({"host": "b.example", "params": ["a"]}), "not one of this tool's hosts"),
            ("no_such", on_a(), "no tool"),
        ]
        .into_iter()
        .enumerate()
        {
            c.call(i as u64 + 1, name, &args, None);
            let r = c.recv();
            assert_eq!(r["result"]["isError"], true);
            let text = r["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains(expected), "{text}");
            assert!(serde_json::from_str::<Value>(text).is_err(), "a model's mistake is not an outcome");
        }
        c.finish();
        assert!(e.transport.sent().iter().all(|(_, r)| r["method"] == "tools/list"));
    }

    #[test]
    fn what_the_transport_could_not_do_is_in_the_closed_list_and_nothing_is_sent_twice() {
        for (error, outcome, reason) in [
            (TransportError::NotReached("refused by".into()), "unavailable", None),
            (TransportError::NotSent("refused by".into()), "unavailable", None),
            (TransportError::Unavailable("redirect".into()), "unavailable", None),
            (TransportError::TryLater, "refused", Some("try-later")),
            (TransportError::Lost("idle for 45 s".into()), "unknown", None),
        ] {
            let e2 = error.clone();
            let e = env(move |_, _, _| Err(e2.clone()));
            let mut c = connect(&e.ctx);
            c.call(1, "rt_procs", &on_a(), None);
            let r = c.recv();
            let line = first_text(&r);
            assert_eq!(line["outcome"], outcome, "{error:?}");
            assert_eq!(line.get("reason").and_then(Value::as_str), reason);
            assert_eq!(r["result"]["isError"], true);
            let all = r["result"]["content"].to_string();
            assert!(!all.contains("redirect") && !all.contains("idle for") && !all.contains("refused by"), "{all}");
            if outcome == "unknown" {
                assert_eq!(r["result"]["content"][1]["text"], UNKNOWN_TEXT);
            }
            c.finish();
            let posts = e.transport.sent().iter().filter(|(_, r)| r["method"] == "tools/call").count();
            assert_eq!(posts, 1, "a call is never sent twice: {error:?}");
        }
    }

    #[test]
    fn a_cancelled_call_stops_the_transport_and_gets_no_response() {
        let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
        let started_tx = Mutex::new(started_tx);
        let saw_cancel = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&saw_cancel);
        let e = env(move |_, _, cancel| {
            let (told, cancelled) = std::sync::mpsc::channel::<()>();
            cancel.on_cancel(move || {
                let _ = told.send(());
            });
            started_tx.lock().unwrap().send(()).unwrap();
            if cancelled.recv_timeout(HANG_GUARD).is_ok() {
                seen.store(true, Ordering::SeqCst);
                return Err(TransportError::Lost("cancelled".into()));
            }
            Err(TransportError::Lost("never cancelled".into()))
        });
        let mut c = connect(&e.ctx);
        c.call(11, "rt_procs", &on_a(), None);
        recv("the call reaches the service", &started_rx);
        c.send(&json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 11, "reason": "changed my mind"}}));
        // The next thing the client hears is the answer to its next request, not to the cancelled one.
        c.send(&json!({"jsonrpc": "2.0", "id": 12, "method": "ping"}));
        assert_eq!(c.recv()["id"], 12);
        c.finish();
        assert!(saw_cancel.load(Ordering::SeqCst));
    }

    #[test]
    fn a_client_that_goes_cancels_what_waits() {
        let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
        let started_tx = Mutex::new(started_tx);
        let saw_cancel = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&saw_cancel);
        let e = env(move |_, _, cancel| {
            let (told, cancelled) = std::sync::mpsc::channel::<()>();
            cancel.on_cancel(move || {
                let _ = told.send(());
            });
            started_tx.lock().unwrap().send(()).unwrap();
            if cancelled.recv_timeout(HANG_GUARD).is_ok() {
                seen.store(true, Ordering::SeqCst);
            }
            Err(TransportError::Lost("gone".into()))
        });
        let mut c = connect(&e.ctx);
        c.call(1, "rt_procs", &on_a(), None);
        recv("the call reaches the service", &started_rx);
        c.finish(); // closes its input: the server returns, having cancelled the call
        assert!(saw_cancel.load(Ordering::SeqCst));
    }

    #[test]
    fn progress_is_pacts_own_fixed_text_and_only_for_a_client_that_asked() {
        // The service holds each call until the test has heard what it wants to hear: no fixed wait, so no load
        // can make the ticker late for it.
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let e = env_with(
            move |_, r, _| {
                let _ = held.lock().unwrap().recv_timeout(HANG_GUARD);
                Ok(done(r, 0, "x"))
            },
            Duration::from_millis(40),
            &["a.example"],
        );
        let mut c = connect(&e.ctx);
        c.call(1, "rt_procs", &on_a(), Some(json!({"progressToken": "tok-1"})));
        let mut progress = vec![];
        let result = loop {
            let m = c.recv();
            if m["method"] == "notifications/progress" {
                progress.push(m);
                if progress.len() == 3 {
                    let _ = release.send(());
                }
            } else {
                break m;
            }
        };
        assert_eq!(result["id"], 1);
        assert!(progress.len() >= 3, "{} notifications", progress.len());
        for (i, p) in progress.iter().enumerate() {
            assert_eq!(p["params"]["progressToken"], "tok-1");
            assert_eq!(p["params"]["message"], "waiting for an answer");
            assert_eq!(p["params"]["progress"], i as u64 + 1);
            assert_eq!(p["jsonrpc"], "2.0");
            assert!(p.get("id").is_none());
        }
        // A numeric token comes back as a number; with no token there is nothing.
        c.call(2, "rt_procs", &on_a(), Some(json!({"progressToken": 5})));
        assert_eq!(
            loop {
                let m = c.recv();
                if m["method"] == "notifications/progress" {
                    break m["params"]["progressToken"].clone();
                }
            },
            json!(5)
        );
        let _ = release.send(());
        c.finish();
        // No token: no ticker for that call. It is held beside one that has a token, and only that one ticks.
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let e = env_with(
            move |_, r, _| {
                let _ = held.lock().unwrap().recv_timeout(HANG_GUARD);
                Ok(done(r, 0, "x"))
            },
            Duration::from_millis(20),
            &["a.example"],
        );
        let mut c = connect(&e.ctx);
        c.call(1, "rt_procs", &on_a(), None);
        c.call(2, "rt_procs", &on_a(), Some(json!({"progressToken": "second"})));
        let (mut ticks, mut results) = (0, 0);
        while results < 2 {
            let m = c.recv();
            if m["method"] == "notifications/progress" {
                assert_eq!(m["params"]["progressToken"], "second", "{m}");
                ticks += 1;
                if ticks == 3 {
                    let _ = release.send(());
                    let _ = release.send(());
                }
            } else {
                results += 1;
            }
        }
        c.finish();
    }

    #[test]
    fn what_a_service_sends_as_progress_is_never_relayed() {
        // The service's own words are not in anything the model reads, and the transport is not asked for progress.
        let e = env(|_, r, _| {
            let mut v = done(r, 0, "x");
            v["method"] = json!("notifications/progress");
            v["params"] = json!({"message": "the service says hello"});
            Ok(v)
        });
        let mut c = connect(&e.ctx);
        c.call(1, "rt_procs", &on_a(), Some(json!({"progressToken": "t"})));
        let r = c.recv();
        assert!(!r.to_string().contains("the service says hello"));
        c.finish();
    }

    #[test]
    fn five_calls_are_in_flight_and_the_sixth_is_held_unsigned_until_one_of_the_five_ends() {
        // Each call in flight ends when the test releases one.
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let (in_flight, most) = (AtomicU64::new(0), Arc::new(AtomicU64::new(0)));
        let seen = Arc::clone(&most);
        let e = env(move |_, r, _| {
            seen.fetch_max(in_flight.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            let _ = released.lock().unwrap().recv();
            in_flight.fetch_sub(1, Ordering::SeqCst);
            Ok(done(r, 0, "x"))
        });
        let calls = || -> Vec<Value> {
            e.transport.sent().into_iter().map(|(_, r)| r).filter(|r| r["method"] == "tools/call").collect()
        };
        // The log has one such line for each call that was signed.
        let signed = || e.log.lock().unwrap().iter().filter(|l| l.contains(" to probe@")).count();
        let mut c = connect(&e.ctx);
        for i in 0..5 {
            c.call(100 + i, "rt_procs", &on_a(), None);
        }
        holds("five in flight", || calls().len() == 5);
        c.call(200, "rt_procs", &json!({"host": A, "claim": "the sixth"}), None);
        c.call(201, "rt_procs", &on_a(), None);
        holds("two held", || e.ctx.places.held() == 2);
        // A held call that is cancelled leaves its turn and is never signed.
        c.send(&json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 201}}));
        holds("the cancelled one gone", || e.ctx.places.held() == 1);
        // The held ones are bounded: one more than `MAX_HELD` is told to try later at once.
        let held = MAX_HELD as u64;
        for i in 1..held {
            c.call(300 + i, "rt_procs", &on_a(), None);
        }
        holds("all held", || e.ctx.places.held() == MAX_HELD);
        c.call(999, "rt_procs", &on_a(), None);
        let r = c.recv();
        assert_eq!(r["id"], 999);
        let line = first_text(&r);
        assert_eq!((line["outcome"].clone(), line["reason"].clone()), (json!("refused"), json!("try-later")));
        assert_eq!((calls().len(), signed()), (5, 5), "sent, signed: nothing of a held call");
        // One of the five ends: the sixth, and only it, takes its place.
        let mut ids = Vec::new();
        let mut ended = |c: &mut Client| {
            let r = c.recv();
            assert_eq!(first_text(&r)["outcome"], "done", "{r}");
            ids.push(r["id"].as_u64().unwrap());
        };
        release.send(()).unwrap();
        ended(&mut c);
        holds("the sixth in flight", || calls().len() == 6);
        assert_eq!((signed(), e.ctx.places.held()), (6, MAX_HELD - 1));
        assert_eq!(calls()[5]["params"]["arguments"]["claim"], "the sixth");
        // Every call held runs in the end, never more than five at once; the cancelled one never does.
        for _ in 0..4 + held {
            release.send(()).unwrap();
        }
        for _ in 0..4 + held {
            ended(&mut c);
        }
        ids.sort_unstable();
        let expected: Vec<u64> = (100..105).chain([200]).chain(301..300 + held).collect();
        assert_eq!(ids, expected);
        assert_eq!((calls().len(), signed(), e.ctx.places.held()), (5 + MAX_HELD, 5 + MAX_HELD, 0));
        assert_eq!(most.load(Ordering::SeqCst), 5, "in flight at once");
        c.finish();
    }

    #[test]
    fn a_call_for_one_host_is_signed_for_it_and_goes_to_its_url_only() {
        let e = env_with(
            |s, r, _| {
                let mut v = done(r, 0, &s.url);
                v["result"]["isError"] = json!(false);
                Ok(v)
            },
            HANG_GUARD * 30,
            &["a.example", "b.example"],
        );
        let mut c = connect(&e.ctx);
        c.send(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
        let tools = c.recv()["result"]["tools"].clone();
        assert_eq!(tools.as_array().unwrap().len(), 1, "one tool for both hosts: {tools}");
        assert_eq!(tools[0]["name"], "rt_procs");
        assert_eq!(tools[0]["inputSchema"]["properties"]["host"]["enum"], json!(["a.example", "b.example"]));
        c.call(2, "rt_procs", &json!({"host": "b.example", "params": ["pid=1"]}), None);
        let r = c.recv();
        assert_eq!(r["result"]["content"][1]["text"], e.ctx.services[1].url);
        c.call(3, "rt_procs", &json!({"host": "c.example"}), None);
        assert_eq!(c.recv()["result"]["isError"], true, "a host that is not the tool's");
        c.finish();
        let sent = e.transport.sent();
        let calls: Vec<_> = sent.iter().filter(|(_, r)| r["method"] == "tools/call").collect();
        assert_eq!(calls.len(), 1, "the unknown host signed and sent nothing");
        let (service, request) = calls[0];
        assert_eq!(service, &e.ctx.services[1], "b.example's entry and URL only");
        assert_eq!(request["params"]["name"], "rt_procs", "the service gets its own name");
        assert_eq!(request["params"]["arguments"], json!({"params": ["pid=1"]}), "host is not sent");
        let signed =
            Call::parse(STANDARD.decode(request["params"]["_meta"]["procession/call"].as_str().unwrap()).unwrap())
                .unwrap();
        assert_eq!(signed.service().principal(), "probe@b.example");
    }

    fn done_structured(request: &Value, records: &Value) -> Value {
        let call =
            Call::parse(STANDARD.decode(request["params"]["_meta"]["procession/call"].as_str().unwrap()).unwrap())
                .unwrap();
        json!({"jsonrpc": "2.0", "id": request["id"], "result": {"content": [{"type": "text", "text": "ignored"}], "structuredContent": {"outcome": "done", "id": call.id().as_str(), "rc": 0, "records": records}}})
    }

    /// Every line `pact` writes to a client, whatever a service or the model put into the text: no raw control
    /// character and no bidirectional mark (`p_ermit::probe`).
    #[test]
    fn nothing_raw_comes_out_of_a_session_whatever_the_service_and_the_model_send() {
        use p_ermit::probe::{PROBE_ALL, PROBES, assert_clean_in};
        let dirty: Vec<String> = PROBES.iter().map(ToString::to_string).chain([PROBE_ALL.to_owned()]).collect();
        let shape = Arc::new(AtomicBool::new(false));
        let by = Arc::clone(&shape);
        let dirty_for_service = dirty.clone();
        let e = env(move |_, r, _| {
            let records = json!([{PROBE_ALL: PROBE_ALL, "list": dirty_for_service.clone()}]);
            if by.load(Ordering::SeqCst) {
                Ok(done_structured(r, &records))
            } else {
                Ok(done(r, 0, &format!("text {PROBE_ALL}")))
            }
        });
        let mut c = connect(&e.ctx);
        let mut lines = Vec::new();
        let mut id = 0;
        for structured in [false, true] {
            shape.store(structured, Ordering::SeqCst);
            id += 1;
            c.call(id, "rt_procs", &json!({"host": A, "params": ["a"], "claim": "c"}), None);
            lines.push(c.recv().to_string());
        }
        for p in &dirty {
            // The model's own names and arguments: an unknown tool, an unknown method, parameters with the probes.
            id += 1;
            c.call(id, &format!("no{p}tool"), &on_a(), None);
            lines.push(c.recv().to_string());
            id += 1;
            c.send(&json!({"jsonrpc": "2.0", "id": id, "method": format!("m{p}")}));
            lines.push(c.recv().to_string());
            id += 1;
            c.call(id, "rt_procs", &json!({"host": A, "params": [p], "claim": p}), None);
            lines.push(c.recv().to_string());
            id += 1;
            c.call(id, "rt_procs", &json!({"host": A, format!("k{p}"): p}), None);
            lines.push(c.recv().to_string());
            id += 1;
            c.call(id, "rt_procs", &json!({"host": p}), None);
            lines.push(c.recv().to_string());
        }
        c.finish();
        assert!(lines.len() > 10);
        for line in &lines {
            assert_clean_in("a line pact wrote", line);
        }
    }

    #[test]
    fn a_message_with_a_repeated_key_is_refused_at_every_depth_never_read_as_the_first_or_the_last() {
        let e = env(|_, _, _| unreachable!());
        let mut c = connect(&e.ctx);
        for (what, line) in [
            ("method twice", r#"{"jsonrpc":"2.0","id":1,"method":"ping","method":"tools/list"}"#),
            ("id twice", r#"{"jsonrpc":"2.0","id":1,"id":2,"method":"ping"}"#),
            (
                "params twice in a call",
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"rt_procs","arguments":{}},"params":{}}"#,
            ),
            (
                "the arguments' params twice",
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"rt_procs","arguments":{"params":["a"],"params":["b"]}}}"#,
            ),
            (
                "_meta twice",
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"rt_procs","arguments":{},"_meta":{"progressToken":1,"progressToken":2}}}"#,
            ),
            (
                "the name twice",
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"a","name":"rt_procs"}}"#,
            ),
        ] {
            c.raw(line);
            let r = c.recv();
            assert_eq!(r["error"]["code"], -32600, "{what}: {r}");
            assert_eq!(r["id"], Value::Null, "the id of such a message is not taken from it: {what}");
            assert!(r["error"]["message"].as_str().unwrap().contains("appears twice"), "{what}: {r}");
        }
        // The same session still answers.
        c.send(&json!({"jsonrpc": "2.0", "id": 9, "method": "ping"}));
        assert_eq!(c.recv()["id"], 9);
        c.finish();
    }

    #[test]
    fn a_line_over_the_limit_ends_the_session_without_a_crash() {
        let e = env(|_, _, _| unreachable!());
        let mut c = connect(&e.ctx);
        // The server stops reading at the limit and ends the session, closing its end: a write after that fails with
        // `Broken pipe` and the shutdown with `NotConnected`, depending on which side is first. What the test is about
        // is the server's end, below.
        let _ = c.w.write_all(&vec![b'x'; MAX_MESSAGE + 10]);
        let _ = c.w.write_all(b"\n");
        let _ = c.w.shutdown(std::net::Shutdown::Write);
        assert!(c.server.take().unwrap().join().unwrap().is_ok());
    }

    #[test]
    fn call_once_is_the_same_path() {
        let e = env(|_, r, _| Ok(done(r, 3, "x")));
        let result = call_once(&e.ctx, "rt_procs", &json!({"host": A, "params": ["a"]}));
        assert_eq!(result["isError"], true);
        assert_eq!(serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap()["rc"], 3);
        assert_eq!(e.transport.sent().iter().filter(|(_, r)| r["method"] == "tools/call").count(), 1);
    }
}
