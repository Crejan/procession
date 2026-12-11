//! Status sources (SPEC 9): what Prometheus says of a resource, shown and never decided on.
//!
//! **Who asks, and when.** One refresher beside the server ([`crate::server::status_refresh`]) asks for every resource
//! with a source, one round after the other, a round at most every half of `status_cache` (at least a second apart). At
//! most [`MAX_OPEN_QUERIES`] queries are open at once, each ends after [`QUERY_TIMEOUT`] whatever happens, and an answer
//! larger than [`MAX_ANSWER_BYTES`] is dropped. The answers are kept on a [`StatusBoard`]; a read takes what is there
//! and never waits. An answer older than `status_cache`, or made from another source than the resource has now, is
//! `unknown`.
//!
//! **What counts.** An instant query whose answer is exactly what Prometheus gives: HTTP 200, `status` `success`, a
//! `vector`. Anything else (another result type, an error, a body that is not that JSON, a redirect, a refusal, a
//! timeout) is `unknown`. Status: no sample `unknown`, one sample of value 0 `down`, one sample of any other number `up`;
//! `NaN` and more than one sample are `unknown`. A fact is the first sample's value, or its label of that name.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject as _;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::links::render_query;
use crate::model::{Fact, ResourceDef, StatusSource};

/// How long one query may take, from the first byte sent to the last byte read.
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(5);
/// The largest answer read, in bytes.
pub const MAX_ANSWER_BYTES: usize = 64 * 1024;
/// Queries open at once.
pub const MAX_OPEN_QUERIES: usize = 4;
/// The longest fact kept, in characters.
pub const MAX_FACT_CHARS: usize = 200;

/// What a status source says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// A sample that is not 0.
    Up,
    /// A sample of 0.
    Down,
    /// No answer that can be shown as current.
    Unknown,
}

impl State {
    /// The word.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            State::Up => "up",
            State::Down => "down",
            State::Unknown => "unknown",
        }
    }
}

/// What is shown of a resource's source: its state and every fact by name (`None`: unknown).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The state.
    pub state: State,
    /// Fact name to value.
    pub facts: BTreeMap<String, Option<String>>,
}

impl Shown {
    /// Everything `unknown`.
    #[must_use]
    pub fn unknown(source: &StatusSource) -> Self {
        Shown { state: State::Unknown, facts: source.facts.keys().map(|k| (k.clone(), None)).collect() }
    }
}

struct Kept {
    source: StatusSource,
    at: Instant,
    shown: Shown,
}

/// The answers kept for reads. Off: nothing is shown and nothing asks.
pub struct StatusBoard {
    ttl: Option<Duration>,
    kept: Mutex<HashMap<String, Kept>>,
}

impl std::fmt::Debug for StatusBoard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StatusBoard").field("ttl", &self.ttl).finish_non_exhaustive()
    }
}

impl StatusBoard {
    /// No status anywhere (`prometheus_url` empty).
    #[must_use]
    pub fn off() -> Self {
        StatusBoard { ttl: None, kept: Mutex::new(HashMap::new()) }
    }

    /// Answers are shown for `ttl` after they were asked for.
    #[must_use]
    pub fn new(ttl: Duration) -> Self {
        StatusBoard { ttl: Some(ttl), kept: Mutex::new(HashMap::new()) }
    }

    /// Whether status is shown at all.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.ttl.is_some()
    }

    /// How long an answer is shown.
    #[must_use]
    pub fn ttl(&self) -> Option<Duration> {
        self.ttl
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Kept>> {
        self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Keep `shown` for resource `id`, asked for at `at` from `source`.
    pub fn keep(&self, id: &str, source: &StatusSource, at: Instant, shown: Shown) {
        if self.is_on() {
            self.lock().insert(id.to_owned(), Kept { source: source.clone(), at, shown });
        }
    }

    /// Forget every resource but `ids`.
    pub fn retain(&self, ids: &HashSet<String>) {
        self.lock().retain(|k, _| ids.contains(k));
    }

    /// What a read shows of resource `id` with `source` at `now`: `None` if the board is off or there is no source.
    #[must_use]
    pub fn shown(&self, id: &str, source: Option<&StatusSource>, now: Instant) -> Option<Shown> {
        let (ttl, source) = (self.ttl?, source?);
        let kept = self.lock();
        Some(match kept.get(id) {
            Some(k) if k.source == *source && now.saturating_duration_since(k.at) <= ttl => k.shown.clone(),
            _ => Shown::unknown(source),
        })
    }
}

// --- an answer of Prometheus ----------------------------------------------------------------------------------------

/// One sample of a vector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    /// Its labels.
    pub labels: BTreeMap<String, String>,
    /// Its value as Prometheus wrote it.
    pub value: String,
}

#[derive(Deserialize)]
struct Body {
    status: String,
    #[serde(default)]
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    #[serde(rename = "resultType")]
    result_type: String,
    result: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSample {
    metric: BTreeMap<String, String>,
    value: (f64, String),
}

/// The samples of an instant query's answer body, or `None` if it is not a successful vector answer.
#[must_use]
pub fn parse_answer(body: &[u8]) -> Option<Vec<Sample>> {
    let b: Body = p_ermit::json::from_slice(body).ok()?;
    let data = b.data?;
    if b.status != "success" || data.result_type != "vector" {
        return None;
    }
    let raw: Vec<RawSample> = serde_json::from_value(data.result).ok()?;
    Some(raw.into_iter().map(|s| Sample { labels: s.metric, value: s.value.1 }).collect())
}

/// The state of a status query's samples.
#[must_use]
pub fn state_of(samples: &[Sample]) -> State {
    let [one] = samples else { return State::Unknown };
    match one.value.parse::<f64>() {
        Ok(v) if v.is_nan() => State::Unknown,
        Ok(0.0) => State::Down,
        Ok(_) => State::Up,
        Err(_) => State::Unknown,
    }
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_FACT_CHARS).collect()
}

/// A fact from a fact query's samples.
#[must_use]
pub fn fact_of(fact: &Fact, samples: &[Sample]) -> Option<String> {
    let first = samples.first()?;
    match fact {
        Fact::Value(_) => Some(clip(&first.value)),
        Fact::Label(l) => first.labels.get(&l.label).map(|v| clip(v)),
    }
}

// --- asking ---------------------------------------------------------------------------------------------------------

/// The client of one Prometheus.
pub struct Prometheus {
    client: reqwest::Client,
    endpoint: reqwest::Url,
    limit: Duration,
}

fn tls_config(root_pem: Option<&str>) -> Result<rustls::ClientConfig, String> {
    let mut roots = rustls::RootCertStore::empty();
    if let Some(pem) = root_pem {
        let cert = CertificateDer::from_pem_slice(pem.as_bytes())
            .map_err(|_| "the TLS root is not a certificate in PEM".to_owned())?;
        roots.add(cert).map_err(|_| "the TLS root is not a usable certificate".to_owned())?;
    }
    let mut config = rustls::ClientConfig::builder_with_provider(p_act::https::tls13_only_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| "TLS 1.3 is not available".to_owned())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

impl Prometheus {
    /// A client of the Prometheus at `base` (`prometheus_url`). For https, `tls_root` is the PEM of the one certificate
    /// trusted; there are no other roots. No redirect is followed, no proxy is taken from the environment.
    ///
    /// # Errors
    /// The URL breaks the workspace URL rule (the message never holds it), https without a root, or a root that is not
    /// one certificate.
    pub fn new(base: &str, tls_root: Option<&str>) -> Result<Self, String> {
        Self::with_limit(base, tls_root, QUERY_TIMEOUT)
    }

    /// As [`Prometheus::new`], with another limit for one query than [`QUERY_TIMEOUT`].
    ///
    /// # Errors
    /// As [`Prometheus::new`].
    pub fn with_limit(base: &str, tls_root: Option<&str>, limit: Duration) -> Result<Self, String> {
        p_act::url_rule::check_url(base).map_err(|why| format!("server.prometheus_url: {why}"))?;
        if base.contains('?') {
            return Err("server.prometheus_url: has a query string".to_owned());
        }
        let https = base.starts_with("https://");
        if https && tls_root.is_none() {
            return Err("server.prometheus_tls_root is required for an https server".to_owned());
        }
        let endpoint = reqwest::Url::parse(&format!("{}/api/v1/query", base.trim_end_matches('/')))
            .map_err(|_| "server.prometheus_url: not a URL".to_owned())?;
        let tls =
            tls_config(if https { tls_root } else { None }).map_err(|e| format!("server.prometheus_tls_root: {e}"))?;
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .https_only(https)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .referer(false)
            .http1_only()
            .connect_timeout(limit)
            .timeout(limit)
            .pool_max_idle_per_host(MAX_OPEN_QUERIES)
            .build()
            .map_err(|_| "the Prometheus client could not be made".to_owned())?;
        Ok(Prometheus { client, endpoint, limit })
    }

    /// The samples of instant query `query`, or `None` (unknown). Ends within the client's limit.
    pub async fn ask(&self, query: &str) -> Option<Vec<Sample>> {
        tokio::time::timeout(self.limit, self.fetch(query)).await.ok().flatten()
    }

    async fn fetch(&self, query: &str) -> Option<Vec<Sample>> {
        let mut url = self.endpoint.clone();
        url.query_pairs_mut().append_pair("query", query);
        let mut response =
            self.client.get(url).header(reqwest::header::ACCEPT, "application/json").send().await.ok()?;
        if response.status() != reqwest::StatusCode::OK
            || response.content_length().is_some_and(|n| n > MAX_ANSWER_BYTES as u64)
        {
            return None;
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if body.len() + chunk.len() > MAX_ANSWER_BYTES {
                return None;
            }
            body.extend_from_slice(&chunk);
        }
        parse_answer(&body)
    }
}

async fn ask_bounded(prom: &Prometheus, slots: &Semaphore, query: Result<String, &'static str>) -> Option<Vec<Sample>> {
    let query = query.ok()?;
    let _slot = slots.acquire().await.ok()?;
    prom.ask(&query).await
}

async fn one_resource(
    prom: Arc<Prometheus>,
    slots: Arc<Semaphore>,
    def: ResourceDef,
    source: StatusSource,
) -> (String, StatusSource, Instant, Shown) {
    let at = Instant::now();
    let state =
        ask_bounded(&prom, &slots, render_query(&source.query, &def)).await.map_or(State::Unknown, |s| state_of(&s));
    let mut facts = BTreeMap::new();
    for (name, fact) in &source.facts {
        let value = ask_bounded(&prom, &slots, render_query(fact.query(), &def)).await.and_then(|s| fact_of(fact, &s));
        facts.insert(name.clone(), value);
    }
    (def.id, source, at, Shown { state, facts })
}

/// Ask once for every resource of `defs` that has a source, at most [`MAX_OPEN_QUERIES`] queries at once, and keep the
/// answers on `board`; forget every other resource. A query that does not render is not sent and is `unknown`.
pub async fn round(prom: &Arc<Prometheus>, board: &StatusBoard, defs: Vec<ResourceDef>) {
    let slots = Arc::new(Semaphore::new(MAX_OPEN_QUERIES));
    let mut tasks = JoinSet::new();
    let mut ids = HashSet::new();
    for def in defs {
        let Some(source) = def.status.clone() else { continue };
        ids.insert(def.id.clone());
        tasks.spawn(one_resource(Arc::clone(prom), Arc::clone(&slots), def, source));
    }
    while let Some(done) = tasks.join_next().await {
        if let Ok((id, source, at, shown)) = done {
            board.keep(&id, &source, at, shown);
        }
    }
    board.retain(&ids);
}
