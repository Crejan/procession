//! The command line's way to the server: HTTP/1.1 over the server's Unix socket (SPEC 5.2, 11.3). A [`crate::api::Request`]
//! becomes one or more calls of the API (a reservation named by resource and holder is first looked up) and the answer is
//! read back into a [`crate::api::Reply`], so the command line renders the same records whichever way it got them.

use std::path::{Path, PathBuf};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::Request as HttpRequest;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::UnixStream;

use crate::api::{ApiError, ListFilter, Reply, Request, ResourceRecord, StateFilter, Which};
use crate::token::Scope;

/// Largest answer the client reads, in bytes.
pub const MAX_ANSWER_BYTES: usize = 16 * 1024 * 1024;

/// Why a request got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The server could not be reached or did not speak HTTP.
    Unreachable(String),
    /// The server answered with a refusal or a failure.
    Api(ApiError),
}

fn closed_code(code: &str) -> &'static str {
    [
        "held",
        "full",
        "not-allowed",
        "retired",
        "unknown-resource",
        "unknown-reservation",
        "unknown-person",
        "invalid",
        "adapter-refused",
        "adapter-failed",
        "unauthenticated",
        "not-found",
    ]
    .into_iter()
    .find(|c| *c == code)
    .unwrap_or("unavailable")
}

/// The server's socket.
#[derive(Debug, Clone)]
pub struct Client {
    socket: PathBuf,
}

struct Http {
    status: u16,
    body: Value,
}

impl Client {
    /// A client of the server at `socket`.
    #[must_use]
    pub fn new(socket: &Path) -> Self {
        Self { socket: socket.to_owned() }
    }

    fn unreachable(&self, what: &str) -> ClientError {
        ClientError::Unreachable(format!("{}: {what}", self.socket.display()))
    }

    async fn http(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Http, ClientError> {
        let stream = UnixStream::connect(&self.socket)
            .await
            .map_err(|e| self.unreachable(&format!("cannot connect: {}", e.kind())))?;
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|_| self.unreachable("not an HTTP server"))?;
        tokio::spawn(conn);
        let payload = body.map_or_else(String::new, Value::to_string);
        let mut b = HttpRequest::builder().method(method).uri(path).header("host", "localhost");
        if method != "GET" {
            b = b.header("content-type", "application/json");
        }
        let request =
            b.body(Full::new(Bytes::from(payload))).map_err(|_| self.unreachable("the request could not be built"))?;
        let response = sender.send_request(request).await.map_err(|_| self.unreachable("the request failed"))?;
        let status = response.status().as_u16();
        let bytes = Limited::new(response.into_body(), MAX_ANSWER_BYTES)
            .collect()
            .await
            .map_err(|_| self.unreachable("the answer is too large or was cut"))?
            .to_bytes();
        let body = serde_json::from_slice(&bytes).map_err(|_| self.unreachable("the answer is not JSON"))?;
        Ok(Http { status, body })
    }

    async fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, ClientError> {
        let r = self.http(method, path, body).await?;
        if (200..300).contains(&r.status) {
            return Ok(r.body);
        }
        let e = &r.body["error"];
        Err(ClientError::Api(ApiError {
            code: closed_code(e["code"].as_str().unwrap_or("")),
            message: e["message"].as_str().unwrap_or("the server refused the request").to_owned(),
        }))
    }

    async fn reply(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Reply, ClientError> {
        let v = self.call(method, path, body).await?;
        serde_json::from_value(v).map_err(|_| self.unreachable("an answer this program does not understand"))
    }

    async fn rid(&self, which: &Which) -> Result<String, ClientError> {
        match which {
            Which::Id(id) => Ok(id.to_string()),
            Which::Held { resource, holder } => {
                let who = match holder {
                    Some(h) => {
                        crate::validate::login(h, "holder").map_err(|r| ClientError::Api(r.into()))?;
                        h.clone()
                    }
                    None => {
                        self.call("GET", "/api/v1/me", None).await?["login"].as_str().unwrap_or_default().to_owned()
                    }
                };
                let rec: ResourceRecord =
                    match self.reply("GET", &format!("/api/v1/resources/{}", enc(resource)), None).await? {
                        Reply::Resource(r) => *r,
                        _ => return Err(self.unreachable("an answer this program does not understand")),
                    };
                rec.reservations.into_iter().find(|r| r.holder == who).map(|r| r.id).ok_or_else(|| {
                    ClientError::Api(ApiError {
                        code: "unknown-reservation",
                        message: "holder: holds no place of this resource".into(),
                    })
                })
            }
        }
    }

    /// Do `request` through the server.
    ///
    /// # Errors
    /// [`ClientError`].
    pub fn perform(&self, request: &Request) -> Result<Reply, ClientError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| self.unreachable("no runtime"))?;
        rt.block_on(self.perform_async(request))
    }

    #[allow(clippy::too_many_lines)]
    async fn perform_async(&self, request: &Request) -> Result<Reply, ClientError> {
        let until = |u: &Option<jiff::Timestamp>| u.map_or(Value::Null, |t| Value::String(t.to_string()));
        let res = |r: &str| format!("/api/v1/resources/{}", enc(r));
        match request {
            Request::List(f) => self.reply("GET", &format!("/api/v1/resources{}", list_query(f)), None).await,
            Request::Get { resource } => self.reply("GET", &res(resource), None).await,
            Request::Show { resource, history } => {
                let Reply::Resource(r) = self.reply("GET", &res(resource), None).await? else {
                    return Err(self.unreachable("an answer this program does not understand"));
                };
                let events = if *history == 0 {
                    vec![]
                } else {
                    match self.reply("GET", &format!("{}/history?limit={history}", res(resource)), None).await? {
                        Reply::History { events, .. } => events,
                        _ => return Err(self.unreachable("an answer this program does not understand")),
                    }
                };
                Ok(Reply::Show { resource: r, history: events })
            }
            Request::Who { resource } => match self.reply("GET", &res(resource), None).await? {
                Reply::Resource(r) => Ok(Reply::Who { resource: r.id, holders: r.reservations }),
                _ => Err(self.unreachable("an answer this program does not understand")),
            },
            Request::History { resource, limit, before } => {
                let b = before.map_or_else(String::new, |b| format!("&before={b}"));
                self.reply("GET", &format!("{}/history?limit={limit}{b}", res(resource)), None).await
            }
            Request::Reserve { resource, purpose, until: u } => {
                self.reply(
                    "POST",
                    &format!("{}/reservations", res(resource)),
                    Some(&json!({"purpose": purpose, "until": until(u)})),
                )
                .await
            }
            Request::Extend { which, until: u } => {
                self.reply(
                    "PATCH",
                    &format!("/api/v1/reservations/{}", self.rid(which).await?),
                    Some(&json!({"until": until(u)})),
                )
                .await
            }
            Request::Share { which, logins } => {
                self.reply(
                    "PATCH",
                    &format!("/api/v1/reservations/{}", self.rid(which).await?),
                    Some(&json!({"share": logins})),
                )
                .await
            }
            Request::Unshare { which, logins } => {
                self.reply(
                    "PATCH",
                    &format!("/api/v1/reservations/{}", self.rid(which).await?),
                    Some(&json!({"unshare": logins})),
                )
                .await
            }
            Request::HandOver { which, to } => {
                self.reply(
                    "PATCH",
                    &format!("/api/v1/reservations/{}", self.rid(which).await?),
                    Some(&json!({"hand_over": to})),
                )
                .await
            }
            Request::Release { which } => {
                self.reply("DELETE", &format!("/api/v1/reservations/{}", self.rid(which).await?), Some(&json!({})))
                    .await
            }
            Request::Adopt { resource, login, purpose, until: u } => {
                self.reply(
                    "POST",
                    &format!("{}/adopt", res(resource)),
                    Some(&json!({"login": login, "purpose": purpose, "until": until(u)})),
                )
                .await
            }
            Request::EditNote { resource, note } => {
                self.reply("PUT", &format!("{}/note", res(resource)), Some(&json!({"note": note}))).await
            }
            Request::Busy { resources, labels } => {
                if let ([one], true) = (resources.as_slice(), labels.is_empty()) {
                    return self.reply("GET", &format!("{}/busy", res(one)), None).await;
                }
                let mut pairs: Vec<(String, String)> =
                    resources.iter().map(|r| ("resource".to_owned(), r.clone())).collect();
                pairs.extend(labels.iter().map(|(k, v)| ("label".to_owned(), format!("{k}={v}"))));
                let q = serde_urlencoded::to_string(&pairs).unwrap_or_default();
                self.reply("GET", &format!("/api/v1/busy?{q}"), None).await
            }
            Request::Import { file, check } => {
                let body = serde_json::to_value(file).map_err(|_| self.unreachable("the file could not be sent"))?;
                self.reply("PUT", &format!("/api/v1/import/{}?check={check}", enc(&file.source)), Some(&body)).await
            }
            Request::ResourceCreate(def) => {
                self.reply("POST", "/api/v1/resources", Some(&serde_json::to_value(def).unwrap_or(Value::Null))).await
            }
            Request::ResourceReplace(def) => {
                self.reply("PUT", &res(&def.id), Some(&serde_json::to_value(def).unwrap_or(Value::Null))).await
            }
            Request::ResourcePatch { id, patch } => {
                self.reply("PATCH", &res(id), Some(&serde_json::to_value(patch).unwrap_or(Value::Null))).await
            }
            Request::ResourceRetire { id, retire: true } => self.reply("DELETE", &res(id), Some(&json!({}))).await,
            Request::ResourceRetire { id, retire: false } => {
                self.reply("PATCH", &res(id), Some(&json!({"retired": false}))).await
            }
            Request::TokenCreate { scope, expires } => {
                let scope = match scope {
                    Scope::Person { login } if login.is_empty() => Scope::Person {
                        login: self.call("GET", "/api/v1/me", None).await?["login"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned(),
                    },
                    other => other.clone(),
                };
                self.reply(
                    "POST",
                    "/api/v1/tokens",
                    Some(&json!({"scope": scope.to_string(), "expires": until(expires)})),
                )
                .await
            }
            Request::TokenList => self.reply("GET", "/api/v1/tokens", None).await,
            Request::TokenRevoke { id } => {
                self.reply("DELETE", &format!("/api/v1/tokens/{}", enc(id)), Some(&json!({}))).await
            }
            Request::Me => self.reply("GET", "/api/v1/me", None).await,
            Request::Act { resource, capability, action, params } => {
                let path = format!("{}/actions/{}/{}", res(resource), enc(capability), enc(action));
                self.reply("POST", &path, Some(params)).await
            }
            Request::Retry { resource, capability } => {
                let path = format!("{}/adapters/{}/retry", res(resource), enc(capability));
                self.reply("POST", &path, Some(&json!({}))).await
            }
            Request::Adapters => self.reply("GET", "/api/v1/adapters", None).await,
        }
    }
}

/// Percent-encode a path segment.
pub(crate) fn enc(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        out
    })
}

fn list_query(f: &ListFilter) -> String {
    let mut pairs: Vec<(&str, String)> = Vec::new();
    if let Some(k) = &f.kind {
        pairs.push(("kind", k.clone()));
    }
    pairs.extend(f.labels.iter().map(|(k, v)| ("label", format!("{k}={v}"))));
    if let Some(s) = f.state {
        pairs.push((
            "state",
            match s {
                StateFilter::Free => "free",
                StateFilter::Held => "held",
                StateFilter::Mine => "mine",
                StateFilter::Retired => "retired",
                StateFilter::Drift => "drift",
                StateFilter::Differs => "differs",
            }
            .to_owned(),
        ));
    }
    if pairs.is_empty() {
        String::new()
    } else {
        format!("?{}", serde_urlencoded::to_string(&pairs).unwrap_or_default())
    }
}
