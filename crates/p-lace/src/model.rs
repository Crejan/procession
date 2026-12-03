//! The register's records (SPEC 3.1, 3.2, 3.3 events) and who is calling.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// A link of a resource; `url` is a template (SPEC 3.4), checked by the import step, not here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// Shown text.
    pub title: String,
    /// The URL template.
    pub url: String,
}

/// A status source (SPEC 9).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusSource {
    /// PromQL instant query template.
    pub query: String,
    /// Name to query.
    #[serde(default)]
    pub facts: BTreeMap<String, Fact>,
}

/// A fact of a status source: a query whose first sample's value is shown, or `{query, label}`, whose first sample's
/// label of that name is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Fact {
    /// The first sample's value.
    Value(String),
    /// The first sample's label.
    Label(LabelFact),
}

/// A fact shown from a label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelFact {
    /// PromQL instant query template.
    pub query: String,
    /// The label's name.
    pub label: String,
}

impl Fact {
    /// The query template.
    #[must_use]
    pub fn query(&self) -> &str {
        match self {
            Fact::Value(q) | Fact::Label(LabelFact { query: q, .. }) => q,
        }
    }
}

fn one() -> u32 {
    1
}

/// What an import or an administrator defines of a resource (everything of SPEC 3.1 except `note`, `source`,
/// `retired`). Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceDef {
    /// `[a-z0-9][a-z0-9._-]{0,62}`.
    pub id: String,
    /// Same charset.
    pub kind: String,
    /// Display name, 1-100 chars; `None` means the id.
    #[serde(default)]
    pub name: Option<String>,
    /// Filters and link templates.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// Facts shown, never interpreted.
    #[serde(default)]
    pub attributes: BTreeMap<String, Value>,
    /// Links.
    #[serde(default)]
    pub links: Vec<Link>,
    /// Status source.
    #[serde(default)]
    pub status: Option<StatusSource>,
    /// Groups that may reserve; empty: nobody but administrators.
    #[serde(default)]
    pub reserve_groups: Vec<String>,
    /// Groups that administer this resource.
    #[serde(default)]
    pub admin_groups: Vec<String>,
    /// Places; at least 1.
    #[serde(default = "one")]
    pub capacity: u32,
    /// Capability name to settings object.
    #[serde(default)]
    pub capabilities: BTreeMap<String, Value>,
}

/// The source name of resources made by an administrator in the UI or by `place resource add`.
pub const SOURCE_UI: &str = "ui";

/// A resource as the register keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resource {
    /// The definition.
    pub def: ResourceDef,
    /// Free note, at most 200 chars; not part of any import.
    pub note: String,
    /// `ui` or an import source's name.
    pub source: String,
    /// When it was retired.
    pub retired: Option<Timestamp>,
}

impl Resource {
    /// The display name (the id when none was given).
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.def.name.as_deref().unwrap_or(&self.def.id)
    }
}

/// One person holding one place of one resource (SPEC 3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reservation {
    /// UUID v7.
    pub id: Uuid,
    /// The resource's id.
    pub resource: String,
    /// The holder's login.
    pub holder: String,
    /// What the holder says they do.
    pub purpose: String,
    /// Since when.
    pub since: Timestamp,
    /// The end, or `None`: never expires.
    pub until: Option<Timestamp>,
    /// Sharees.
    pub shared_with: Vec<String>,
    /// Further accounts the holder uses (set by an adapter action, never by the core).
    pub logins: Vec<String>,
}

/// A person the server has seen (SPEC 5.4): a cache for display and for picking sharees, never a source of rights.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// Login.
    pub login: String,
    /// Display name.
    pub name: String,
    /// Mail.
    pub mail: String,
    /// Groups as last asserted through the proxy (or the local socket).
    pub groups: Vec<String>,
    /// When `groups` were last asserted that way; `None` if never (a person only a host or an adoption named).
    pub groups_at: Option<Timestamp>,
    /// Last seen.
    pub last_seen: Timestamp,
}

impl Person {
    /// The cached groups, if they were asserted at most `max_age` ago. This is one of the two places where the cache
    /// stands in for a request's own groups (person tokens, hand-over target); a `None` means "no group".
    #[must_use]
    pub fn fresh_groups(&self, now: Timestamp, max_age: jiff::SignedDuration) -> Option<&[String]> {
        let at = self.groups_at?;
        (now.duration_since(at) <= max_age).then_some(self.groups.as_slice())
    }
}

/// Through which surface a call came (SPEC 3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Surface {
    /// Browser behind the proxy.
    Web,
    /// HTTP API with a token.
    Api,
    /// Command line on the server.
    Cli,
    /// A host, by its host token.
    Host,
    /// An agent through the approval system; the call's identifier is in [`Actor::call_id`].
    Mcp,
    /// The server itself (expiry).
    Server,
}

/// What the caller presented, which bounds what it may do whatever groups it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    /// The proxy, the local socket or an approved agent call: the person's own rights.
    Full,
    /// A host token: this one resource, reserve and release only, never an administrator (SPEC 5.3).
    Host {
        /// The resource of the token.
        resource: String,
    },
    /// A person token: the API as that person, but never an administrator (SPEC 5.3).
    PersonToken,
}

/// Who is calling and with which rights. Built by an entrance (SPEC 5); the core trusts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// The person's login (for the host surface: the login the request names).
    pub login: String,
    /// The groups of this request.
    pub groups: Vec<String>,
    /// The surface.
    pub surface: Surface,
    /// The call's identifier (MCP).
    pub call_id: Option<String>,
    /// Root on the server's socket: an administrator everywhere.
    pub is_root: bool,
    /// What was presented.
    pub credential: Credential,
}

impl Actor {
    /// A caller of `surface` with `groups`.
    #[must_use]
    pub fn new(login: &str, groups: &[&str], surface: Surface) -> Self {
        Self {
            login: login.to_owned(),
            groups: groups.iter().map(|g| (*g).to_owned()).collect(),
            surface,
            call_id: None,
            is_root: false,
            credential: Credential::Full,
        }
    }

    /// Whether this credential may ever carry an administrator's rights.
    #[must_use]
    pub fn can_administer(&self) -> bool {
        self.credential == Credential::Full
    }

    pub(crate) fn in_any(&self, groups: &[String]) -> bool {
        self.groups.iter().any(|g| groups.contains(g))
    }
}

/// What an event is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    /// A reservation was made.
    Reserved,
    /// `until` set, moved or removed.
    Extended,
    /// Sharees added.
    Shared,
    /// Sharees removed.
    Unshared,
    /// The holder changed; `detail` is the new holder.
    HandedOver,
    /// A reservation ended; see [`ReleaseReason`]; `detail` is the holder.
    Released,
    /// An administrator made a reservation for a holder an adapter reported.
    Adopted,
    /// The note changed.
    NoteEdited,
    /// A `ui` resource was created.
    ResourceCreated,
    /// A `ui` resource was edited.
    ResourceEdited,
    /// A resource was retired.
    ResourceRetired,
    /// A resource was un-retired.
    ResourceUnretired,
    /// An adapter's action ran; `detail` is the capability, the action and how it ended, never its result.
    Acted,
    /// No longer written (a queue of events that could not be delivered); kept for the events already recorded.
    NeedsAttention,
    /// A target was found not to be as the register asks; `detail` is the capability, how it differs and how the call
    /// ended.
    Differs,
    /// A target is as the register asks again, or was found to be after a call that did not end well; `detail` is the
    /// capability and how that is known.
    Matches,
}

/// Where one resource stands with one adapter (SPEC 7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SyncState {
    /// The adapter was in step with the register at the last change it asked for.
    #[default]
    InStep,
    /// A change waits.
    Pending,
    /// The target was found not to be as the register asks.
    Differs,
}

/// What the register holds of one resource and one adapter: one row, never more (SPEC 7.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncRow {
    /// The resource.
    pub resource: String,
    /// The adapter.
    pub adapter: String,
    /// What the register held open since the adapter was last in step, as a call sends it: one entry per reservation
    /// and holder. `None` only in a row an earlier version left so.
    pub applied: Option<Vec<p_lace_adapter::Reservation>>,
    /// What came since the running (or last) try read the register: a try that ends well makes it, with what it sent,
    /// the new `applied`.
    pub came: Vec<p_lace_adapter::Reservation>,
    /// Counts the changes the adapter asked for.
    pub generation: u64,
    /// The generation the adapter was last in step with; in step when it is `generation`.
    pub wanted: u64,
    /// Where it stands.
    pub state: SyncState,
    /// When it left `in-step`.
    pub since: Option<Timestamp>,
    /// Tries since the last change the adapter asked for.
    pub tries: u32,
    /// Not tried before this.
    pub next_at: Timestamp,
    /// `status` found it differing and the adapter asked for no change since: no backoff, and every try that does not
    /// end well asks `status` again.
    pub judged: bool,
    /// How the target differs; empty unless `differs`.
    pub reason: String,
    /// How the last try ended; empty before the first.
    pub error: String,
    /// The adapter's standard error of that try.
    pub log: String,
}

impl SyncRow {
    /// The row of a resource and adapter that has none yet: in step, with nothing applied.
    #[must_use]
    pub fn new(resource: &str, adapter: &str, now: Timestamp) -> Self {
        Self {
            resource: resource.to_owned(),
            adapter: adapter.to_owned(),
            applied: None,
            came: Vec::new(),
            generation: 0,
            wanted: 0,
            state: SyncState::InStep,
            since: None,
            tries: 0,
            next_at: now,
            judged: false,
            reason: String::new(),
            error: String::new(),
            log: String::new(),
        }
    }
}

/// Why a reservation ended (SPEC 3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReleaseReason {
    /// The holder released it.
    Holder,
    /// An administrator released it.
    Admin,
    /// Its end time came.
    Ended,
    /// Its resource was retired (unused: see the open question).
    Retired,
}

/// One line of the append-only history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Position in the history, from 1.
    pub seq: u64,
    /// When.
    pub at: Timestamp,
    /// What.
    pub kind: EventKind,
    /// The resource.
    pub resource: String,
    /// The reservation, if any.
    pub reservation: Option<Uuid>,
    /// By whom (`server` for `ended`).
    pub by: String,
    /// Through which surface.
    pub surface: Surface,
    /// The call's identifier (MCP).
    pub call_id: Option<String>,
    /// For a release.
    pub reason: Option<ReleaseReason>,
    /// A login concerned (new holder, sharees, adopted or released holder), comma-free logins joined by a space; for
    /// an adapter's event, what it was.
    pub detail: Option<String>,
}
