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
    pub facts: BTreeMap<String, String>,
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
    /// Groups as last asserted.
    pub groups: Vec<String>,
    /// Last seen.
    pub last_seen: Timestamp,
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
    /// A host token: this actor may only reserve and release this one resource, and is never an administrator
    /// (SPEC 5.3; see the question in `proposals/REPORT.md`).
    pub only_resource: Option<String>,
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
            only_resource: None,
        }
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
    /// A reservation ended; see [`ReleaseReason`].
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
    /// A login concerned (new holder, sharees, adopted holder), comma-free logins joined by a space.
    pub detail: Option<String>,
}
