//! The one place that turns a surface's request into core operations and core results into records (SPEC 11.1: JSON,
//! `schema_version` in every body, one record type per object). The command line runs it in process; the HTTP API and
//! the local socket will parse their requests into [`Request`] and call the same [`execute`], so no surface decides
//! anything and they cannot disagree.

use std::collections::BTreeMap;
use std::time::Duration;

use jiff::Timestamp;
use p_lace_adapter::{Describe, ResultKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::acts::AdapterPanel;
use crate::adapters::Known;
use crate::error::Error;
use crate::host::{NoticeHolder, busy_from_holders};
use crate::import::{ImportFile, Plan};
use crate::links::{DroppedLink, ShownLink, render_links};
use crate::model::{Actor, Event, ReleaseReason, Reservation, Resource, ResourceDef, SyncState};
use crate::ops::Core;
use crate::status::State;
use crate::store::Store;
use crate::token::{Scope, TokenView};
use crate::views::ResourceView;
use uuid::Uuid;

/// `schema_version` of every body.
pub const SCHEMA_VERSION: u32 = 1;

/// The states a list can be filtered by (SPEC 11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateFilter {
    /// Nobody holds it.
    Free,
    /// Somebody holds it.
    Held,
    /// The caller holds it.
    Mine,
    /// Retired (otherwise hidden, except from whoever still holds one).
    Retired,
    /// An adapter reports a holder who holds no reservation.
    Drift,
    /// An adapter's target was found not to be as the register asks.
    Differs,
}

/// What `list` asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListFilter {
    /// Only this kind.
    pub kind: Option<String>,
    /// Only resources with all of these labels.
    pub labels: Vec<(String, String)>,
    /// Only this state.
    pub state: Option<StateFilter>,
}

/// A change to the definition of a `ui` resource, applied to what is stored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourcePatch {
    /// New kind.
    pub kind: Option<String>,
    /// New display name.
    pub name: Option<String>,
    /// Labels to set.
    pub set_labels: BTreeMap<String, String>,
    /// Labels to remove.
    pub unset_labels: Vec<String>,
    /// Replace `reserve_groups`.
    pub reserve_groups: Option<Vec<String>>,
    /// Replace `admin_groups`.
    pub admin_groups: Option<Vec<String>>,
    /// New capacity.
    pub capacity: Option<u32>,
    /// Capabilities to set (name to settings).
    pub set_capabilities: BTreeMap<String, Value>,
    /// Capabilities to remove.
    pub unset_capabilities: Vec<String>,
}

/// Which reservation: the one of `holder` (default: the caller) on `resource`, or one by its identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Which {
    /// By resource and holder (the command line).
    Held {
        /// The resource.
        resource: String,
        /// Whose; `None` is the caller's.
        holder: Option<String>,
    },
    /// By the reservation's identifier (the API).
    Id(Uuid),
}

/// What a surface asks.
#[derive(Debug, Clone)]
pub enum Request {
    /// List resources.
    List(ListFilter),
    /// One resource as a record.
    Get {
        /// Which.
        resource: String,
    },
    /// One resource, with the last `history` events.
    Show {
        /// Which.
        resource: String,
        /// How many events.
        history: usize,
    },
    /// Who holds it.
    Who {
        /// Which.
        resource: String,
    },
    /// A page of the history, newest page first in the sense of `before`: the `limit` events before `before`.
    History {
        /// Which.
        resource: String,
        /// At most this many (at most 500).
        limit: usize,
        /// Only events with a smaller sequence number.
        before: Option<u64>,
    },
    /// Reserve.
    Reserve {
        /// Which.
        resource: String,
        /// Purpose.
        purpose: String,
        /// End.
        until: Option<Timestamp>,
    },
    /// Set, move or remove the end.
    Extend {
        /// Which reservation.
        which: Which,
        /// New end or none.
        until: Option<Timestamp>,
    },
    /// Release.
    Release {
        /// Which reservation.
        which: Which,
    },
    /// Share.
    Share {
        /// Which reservation.
        which: Which,
        /// With whom.
        logins: Vec<String>,
    },
    /// Stop sharing.
    Unshare {
        /// Which reservation.
        which: Which,
        /// With whom.
        logins: Vec<String>,
    },
    /// Hand over.
    HandOver {
        /// Which reservation.
        which: Which,
        /// To whom.
        to: String,
    },
    /// Adopt a holder.
    Adopt {
        /// Which.
        resource: String,
        /// The holder.
        login: String,
        /// Purpose.
        purpose: String,
        /// End.
        until: Option<Timestamp>,
    },
    /// Edit the note.
    EditNote {
        /// Which.
        resource: String,
        /// The note.
        note: String,
    },
    /// Is it reserved: these resources and those with all these labels.
    Busy {
        /// Which.
        resources: Vec<String>,
        /// Label filter.
        labels: Vec<(String, String)>,
    },
    /// Import a file (or check it).
    Import {
        /// The file.
        file: ImportFile,
        /// Only plan.
        check: bool,
    },
    /// Create a `ui` resource.
    ResourceCreate(ResourceDef),
    /// Replace the definition of a `ui` resource.
    ResourceReplace(ResourceDef),
    /// Change some members of the definition of a `ui` resource.
    ResourcePatch {
        /// Which.
        id: String,
        /// The change.
        patch: ResourcePatch,
    },
    /// Retire or un-retire a `ui` resource.
    ResourceRetire {
        /// Which.
        id: String,
        /// `true` retires.
        retire: bool,
    },
    /// Make a token.
    TokenCreate {
        /// What it is for.
        scope: Scope,
        /// Its end.
        expires: Option<Timestamp>,
    },
    /// The caller's view of the tokens.
    TokenList,
    /// Revoke a token.
    TokenRevoke {
        /// Its short id.
        id: String,
    },
    /// Who the server thinks the caller is.
    Me,
    /// Run an adapter's action.
    Act {
        /// Which resource.
        resource: String,
        /// The capability.
        capability: String,
        /// The action.
        action: String,
        /// Its parameters, an object.
        params: Value,
    },
    /// Have an adapter's row that waits or differs tried at once.
    Retry {
        /// Which resource.
        resource: String,
        /// The capability.
        capability: String,
    },
    /// Every adapter's description.
    Adapters,
}

/// A reservation as a surface shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReservationRecord {
    /// Identifier.
    pub id: String,
    /// The resource.
    pub resource: String,
    /// Holder's login.
    pub holder: String,
    /// Holder's name.
    pub holder_name: String,
    /// Purpose.
    pub purpose: String,
    /// Since.
    pub since: Timestamp,
    /// End.
    pub until: Option<Timestamp>,
    /// Sharees.
    pub shared_with: Vec<String>,
    /// Further accounts.
    pub logins: Vec<String>,
}

fn reservation_record(r: &Reservation, name: &str) -> ReservationRecord {
    ReservationRecord {
        id: r.id.to_string(),
        resource: r.resource.clone(),
        holder: r.holder.clone(),
        holder_name: name.to_owned(),
        purpose: r.purpose.clone(),
        since: r.since,
        until: r.until,
        shared_with: r.shared_with.clone(),
        logins: r.logins.clone(),
    }
}

/// A resource as a surface shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceRecord {
    /// Id.
    pub id: String,
    /// Kind.
    pub kind: String,
    /// Display name.
    pub name: String,
    /// Labels.
    pub labels: BTreeMap<String, String>,
    /// Attributes.
    pub attributes: BTreeMap<String, Value>,
    /// Links that can be shown.
    pub links: Vec<ShownLink>,
    /// Links that could not be shown.
    pub dropped_links: Vec<DroppedLink>,
    /// Who may reserve.
    pub reserve_groups: Vec<String>,
    /// Who administers.
    pub admin_groups: Vec<String>,
    /// Places.
    pub capacity: u32,
    /// Capabilities and their settings.
    pub capabilities: BTreeMap<String, Value>,
    /// The note.
    pub note: String,
    /// `ui` or an import source.
    pub source: String,
    /// When retired.
    pub retired: Option<Timestamp>,
    /// `free`, `held` or `retired`.
    pub state: String,
    /// Whether the caller holds a place.
    pub mine: bool,
    /// Open reservations.
    pub reservations: Vec<ReservationRecord>,
    /// What the status source says (`up`, `down`, `unknown`); absent for a resource without one, or with no
    /// `prometheus_url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<State>,
    /// The status source's facts by name, `null` where unknown; present exactly when `status` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<BTreeMap<String, Option<String>>>,
    /// One per capability that is an adapter: its status, the actions the caller may run, where it stands with the
    /// register.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adapters: Vec<AdapterPanel>,
}

impl ResourceRecord {
    /// Whether an adapter's target was found not to be as the register asks.
    #[must_use]
    pub fn differs(&self) -> bool {
        self.adapters.iter().any(|a| a.sync.state == SyncState::Differs)
    }
}

/// One event of the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRecord {
    /// Position.
    pub seq: u64,
    /// When.
    pub at: Timestamp,
    /// What.
    pub kind: String,
    /// The resource.
    pub resource: String,
    /// The reservation.
    pub reservation: Option<String>,
    /// By whom.
    pub by: String,
    /// Through which surface.
    pub surface: String,
    /// The call's identifier.
    pub call_id: Option<String>,
    /// Why a release.
    pub reason: Option<String>,
    /// Logins concerned.
    pub detail: Option<String>,
}

fn word<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(Value::String(s)) => kebab(&s),
        _ => String::new(),
    }
}

/// Text from the register for a person's eyes: control and bidirectional characters made visible, cut to `max` characters.
#[must_use]
pub fn shown(s: &str, max: usize) -> String {
    p_ermit::text::escape_clipped(s, max).text
}

/// `HandedOver` as `handed-over`.
fn kebab(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for (i, c) in s.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// An event as a surface shows it.
#[must_use]
pub fn event_record(e: &Event) -> EventRecord {
    EventRecord {
        seq: e.seq,
        at: e.at,
        kind: word(&e.kind),
        resource: e.resource.clone(),
        reservation: e.reservation.map(|u| u.to_string()),
        by: e.by.clone(),
        surface: word(&e.surface),
        call_id: e.call_id.clone(),
        reason: e.reason.as_ref().map(word),
        detail: e.detail.clone(),
    }
}

/// One resource's answer to "is it reserved".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusyItem {
    /// The resource.
    pub resource: String,
    /// Reserved now.
    pub held: bool,
    /// The one line `place busy` prints.
    pub line: String,
}

/// What a `busy` request answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusyRecord {
    /// Exit code: 0 all free, 3 at least one reserved.
    pub code: u8,
    /// Per resource.
    pub resources: Vec<BusyItem>,
}

/// What a request answers: one record type per object, tagged `type` in JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Reply {
    /// `resources`
    Resources {
        /// The matches.
        resources: Vec<ResourceRecord>,
    },
    /// One resource with its history.
    Show {
        /// The resource.
        resource: Box<ResourceRecord>,
        /// The last events, oldest first.
        history: Vec<EventRecord>,
    },
    /// A resource.
    Resource(Box<ResourceRecord>),
    /// A page of a resource's history, oldest first.
    History {
        /// The resource.
        resource: String,
        /// The events.
        events: Vec<EventRecord>,
        /// Pass this as `before` for the page before; `None` if this is the first.
        next_before: Option<u64>,
    },
    /// Who holds a resource.
    Who {
        /// The resource.
        resource: String,
        /// Its open reservations.
        holders: Vec<ReservationRecord>,
    },
    /// A reservation.
    Reservation(ReservationRecord),
    /// A reservation ended.
    Released {
        /// The resource.
        resource: String,
        /// Why: `holder` or `admin`.
        reason: String,
    },
    /// "Is it reserved".
    Busy(BusyRecord),
    /// What an import did or would do.
    Plan(Plan),
    /// Done, nothing to show.
    Done {
        /// What.
        what: String,
    },
    /// A token that was just made: the only time its secret is shown.
    Token {
        /// Short id (for `list` and `revoke`).
        id: String,
        /// What it is for.
        scope: String,
        /// The secret.
        secret: String,
        /// Its end.
        expires: Option<Timestamp>,
    },
    /// Tokens.
    Tokens {
        /// What the caller may see.
        tokens: Vec<TokenOut>,
    },
    /// An action ran.
    Action {
        /// The resource.
        resource: String,
        /// The capability.
        capability: String,
        /// The action.
        action: String,
        /// The result's kind.
        result_kind: ResultKind,
        /// The result; `null` for kind `none`. A `secret-url` is here, for the caller, and nowhere else.
        result: Option<ResultText>,
    },
    /// Every adapter.
    Adapters {
        /// By name.
        adapters: Vec<AdapterOut>,
    },
    /// The caller.
    Me {
        /// Login.
        login: String,
        /// Groups of this request.
        groups: Vec<String>,
        /// Whether the caller is an administrator of the server.
        admin: bool,
        /// The caller's reservations an administrator ended lately (`views::RELEASE_NOTICE_DAYS`), oldest first.
        #[serde(default)]
        released_by_admin: Vec<EventRecord>,
    },
}

/// An action's result. It may be a bearer secret: it is in no debug line.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ResultText(pub String);

impl std::fmt::Debug for ResultText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("..")
    }
}

/// An adapter as the server knows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdapterOut {
    /// The capability's name.
    pub name: String,
    /// Why it is broken; `null` if it is described.
    pub broken: Option<String>,
    /// The standard error of a failed `describe`, for the server's administrators.
    pub log: Option<String>,
    /// Its description.
    pub describe: Option<Describe>,
}

/// A token as a surface lists it (never the secret).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenOut {
    /// Short id.
    pub id: String,
    /// What it is for.
    pub scope: String,
    /// Who made it.
    pub created_by: String,
    /// Its end.
    pub expires: Option<Timestamp>,
    /// For a person token: when the groups it would act with were last asserted through the proxy.
    pub groups_as_of: Option<Timestamp>,
}

impl From<TokenView> for TokenOut {
    fn from(v: TokenView) -> Self {
        TokenOut {
            id: v.id,
            scope: v.scope.to_string(),
            created_by: v.created_by,
            expires: v.expires,
            groups_as_of: v.groups_as_of,
        }
    }
}

impl Reply {
    /// The body of the reply with `schema_version`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Value::Object(o) = &mut v {
            o.insert("schema_version".into(), SCHEMA_VERSION.into());
        }
        v
    }
}

/// A refusal or failure as a surface reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    /// The closed code (`held`, `full`, `not-allowed`, ...; `unavailable` for a store that failed).
    pub code: &'static str,
    /// Words, never a value that came from outside unchecked.
    pub message: String,
}

impl ApiError {
    /// The body with `schema_version`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        serde_json::json!({"schema_version": SCHEMA_VERSION, "type": "error", "error": {"code": self.code, "message": self.message}})
    }
}

impl From<Error> for ApiError {
    fn from(e: Error) -> Self {
        let code = e.code().map_or("unavailable", crate::error::Code::as_str);
        let message = match &e {
            Error::Refused(r) => format!("{}: {}", r.member, r.why),
            Error::RefusedAt { at, refusal } => format!("{}: {} (at {at})", refusal.member, refusal.why),
            Error::Adapter { message, .. } => message.clone(),
            Error::Storage(m) => m.clone(),
        };
        ApiError { code, message }
    }
}

impl From<crate::error::Refusal> for ApiError {
    fn from(r: crate::error::Refusal) -> Self {
        Error::from(r).into()
    }
}

type Done = Result<Reply, ApiError>;

fn resource_record<S: Store>(
    core: &Core<S>,
    actor: &Actor,
    v: &ResourceView,
    adapters: Vec<AdapterPanel>,
) -> ResourceRecord {
    let res: &Resource = &v.resource;
    let links = render_links(&res.def, &core.policy.kind_links);
    let state = if res.retired.is_some() {
        "retired"
    } else if v.held.is_empty() {
        "free"
    } else {
        "held"
    };
    let shown = core.status.shown(&res.def.id, res.def.status.as_ref(), std::time::Instant::now());
    let (status, facts) = shown.map_or((None, None), |s| (Some(s.state), Some(s.facts)));
    ResourceRecord {
        id: res.def.id.clone(),
        kind: res.def.kind.clone(),
        name: res.display_name().to_owned(),
        labels: res.def.labels.clone(),
        attributes: res.def.attributes.clone(),
        links: links.shown,
        dropped_links: links.dropped,
        reserve_groups: res.def.reserve_groups.clone(),
        admin_groups: res.def.admin_groups.clone(),
        capacity: res.def.capacity,
        capabilities: res.def.capabilities.clone(),
        note: res.note.clone(),
        source: res.source.clone(),
        retired: res.retired,
        state: state.to_owned(),
        mine: v.held.iter().any(|h| h.reservation.holder == actor.login),
        reservations: v.held.iter().map(|h| reservation_record(&h.reservation, &h.name)).collect(),
        status,
        facts,
        adapters,
    }
}

/// The records of `views` with their adapter panels, `status` calls waited for up to `wait`.
fn records<S: Store>(
    core: &Core<S>,
    actor: &Actor,
    views: &[ResourceView],
    wait: Duration,
) -> Result<Vec<ResourceRecord>, ApiError> {
    let panels = core.panels(actor, views, wait)?;
    Ok(views.iter().zip(panels).map(|(v, p)| resource_record(core, actor, v, p)).collect())
}

fn record<S: Store>(
    core: &Core<S>,
    actor: &Actor,
    id: &str,
    now: Timestamp,
    wait: Duration,
) -> Result<Box<ResourceRecord>, ApiError> {
    let view = core.view(id, now)?;
    let panels = core.panels(actor, std::slice::from_ref(&view), wait)?.pop().unwrap_or_default();
    Ok(Box::new(resource_record(core, actor, &view, panels)))
}

fn matches(v: &ResourceView, actor: &Actor, f: &ListFilter) -> bool {
    let res = &v.resource;
    let retired = res.retired.is_some();
    let mine = v.held.iter().any(|h| h.reservation.holder == actor.login);
    f.kind.as_ref().is_none_or(|k| *k == res.def.kind)
        && f.labels.iter().all(|(k, val)| res.def.labels.get(k) == Some(val))
        && match f.state {
            Some(StateFilter::Retired) => retired,
            Some(StateFilter::Free) => !retired && v.held.is_empty(),
            Some(StateFilter::Held) => !retired && !v.held.is_empty(),
            // A retired resource stays in view of whoever still holds it (SPEC 4).
            Some(StateFilter::Mine) => mine,
            // Drift is in the adapters' panels: filtered once those are made.
            None | Some(StateFilter::Drift) => !retired || mine,
            // Every resource that differs, retired ones too (SPEC 7.4): nobody may hold it any more, and no other list
            // would show it.
            Some(StateFilter::Differs) => true,
        }
}

fn apply_patch(mut def: ResourceDef, p: ResourcePatch) -> ResourceDef {
    if let Some(k) = p.kind {
        def.kind = k;
    }
    if let Some(n) = p.name {
        def.name = Some(n);
    }
    def.labels.extend(p.set_labels);
    for k in &p.unset_labels {
        def.labels.remove(k);
    }
    if let Some(g) = p.reserve_groups {
        def.reserve_groups = g;
    }
    if let Some(g) = p.admin_groups {
        def.admin_groups = g;
    }
    if let Some(c) = p.capacity {
        def.capacity = c;
    }
    def.capabilities.extend(p.set_capabilities);
    for k in &p.unset_capabilities {
        def.capabilities.remove(k);
    }
    def
}

fn holders_record<S: Store>(
    core: &Core<S>,
    resource: &str,
    now: Timestamp,
) -> Result<Vec<ReservationRecord>, ApiError> {
    Ok(core.view(resource, now)?.held.iter().map(|h| reservation_record(&h.reservation, &h.name)).collect())
}

/// The open reservation a request means.
fn reserved<S: Store>(core: &Core<S>, actor: &Actor, which: &Which, now: Timestamp) -> Result<Reservation, ApiError> {
    Ok(match which {
        Which::Held { resource, holder } => {
            core.open_reservation(resource, holder.as_deref().unwrap_or(&actor.login), now)?
        }
        Which::Id(id) => core.reservation_by_id(*id, now)?,
    })
}

fn busy_item(resource: &str, holders: &[NoticeHolder]) -> BusyItem {
    let b = busy_from_holders(holders);
    BusyItem { resource: resource.to_owned(), held: b.code != crate::host::EXIT_FREE, line: b.stdout }
}

/// Run `request` as `actor` at `now`: first release what has ended, then do it, as one core operation (or a read).
///
/// # Errors
/// The core's refusal as [`ApiError`] (closed `code`), or `unavailable` if the store failed.
pub fn execute<S: Store>(core: &Core<S>, actor: &Actor, now: Timestamp, request: Request) -> Done {
    core.expire(now)?;
    match request {
        Request::List(f) => {
            let mut views = core.overview(now)?;
            views.retain(|v| matches(v, actor, &f));
            if f.state == Some(StateFilter::Differs) {
                // Before any panel is made: no other adapter is asked for its status.
                let differing = core.differing()?;
                views.retain(|v| differing.contains(&v.resource.def.id));
            }
            let mut resources = records(core, actor, &views, core.adapters().status_wait())?;
            if f.state == Some(StateFilter::Drift) {
                resources.retain(|r| r.adapters.iter().any(|a| a.foreign_holder.is_some()));
            }
            if f.state == Some(StateFilter::Differs) {
                resources.retain(ResourceRecord::differs);
            }
            Ok(Reply::Resources { resources })
        }
        Request::Get { resource } => {
            Ok(Reply::Resource(record(core, actor, &resource, now, core.adapters().status_wait())?))
        }
        Request::Show { resource, history } => {
            let shown = record(core, actor, &resource, now, core.adapters().status_wait())?;
            let mut events = core.history(&resource)?;
            let skip = events.len().saturating_sub(history);
            events.drain(..skip);
            Ok(Reply::Show { resource: shown, history: events.iter().map(event_record).collect() })
        }
        Request::Who { resource } => Ok(Reply::Who { holders: holders_record(core, &resource, now)?, resource }),
        Request::History { resource, limit, before } => {
            core.resource(&resource)?;
            let all = core.history(&resource)?;
            let mut page: Vec<_> = all.iter().filter(|e| before.is_none_or(|b| e.seq < b)).collect();
            let limit = limit.clamp(1, 500);
            let more = page.len() > limit;
            page = page.split_off(page.len().saturating_sub(limit));
            let next_before = if more { page.first().map(|e| e.seq) } else { None };
            Ok(Reply::History { resource, events: page.into_iter().map(event_record).collect(), next_before })
        }
        Request::Reserve { resource, purpose, until } => {
            let r = core.reserve(actor, &resource, &purpose, until, now)?;
            Ok(Reply::Reservation(reservation_record(&r, &actor.login)))
        }
        Request::Extend { which, until } => {
            let r = reserved(core, actor, &which, now)?;
            let r = core.extend(actor, r.id, until, now)?;
            Ok(Reply::Reservation(reservation_record(&r, &r.holder)))
        }
        Request::Release { which } => {
            let r = reserved(core, actor, &which, now)?;
            let reason = core.release(actor, r.id, now)?;
            Ok(Reply::Released { resource: r.resource, reason: word(&reason) })
        }
        Request::Share { which, logins } => {
            let r = reserved(core, actor, &which, now)?;
            let r = core.share(actor, r.id, &logins, now)?;
            Ok(Reply::Reservation(reservation_record(&r, &r.holder)))
        }
        Request::Unshare { which, logins } => {
            let r = reserved(core, actor, &which, now)?;
            let r = core.unshare(actor, r.id, &logins, now)?;
            Ok(Reply::Reservation(reservation_record(&r, &r.holder)))
        }
        Request::HandOver { which, to } => {
            let r = reserved(core, actor, &which, now)?;
            let r = core.hand_over(actor, r.id, &to, now)?;
            Ok(Reply::Reservation(reservation_record(&r, &r.holder)))
        }
        Request::TokenCreate { scope, expires } => {
            let (secret, rec) = core.token_create(actor, scope, expires, now)?;
            Ok(Reply::Token { id: rec.id, scope: rec.scope.to_string(), secret, expires: rec.expires })
        }
        Request::TokenList => {
            Ok(Reply::Tokens { tokens: core.token_list(actor)?.into_iter().map(TokenOut::from).collect() })
        }
        Request::TokenRevoke { id } => {
            core.token_revoke(actor, &id)?;
            Ok(Reply::Done { what: "token revoked".into() })
        }
        Request::Adopt { resource, login, purpose, until } => {
            let r = core.adopt(actor, &resource, &login, &purpose, until, now)?;
            Ok(Reply::Reservation(reservation_record(&r, &r.holder)))
        }
        Request::EditNote { resource, note } => {
            core.edit_note(actor, &resource, &note, now)?;
            Ok(Reply::Done { what: "note".into() })
        }
        Request::Busy { resources, labels } => {
            let mut ids = resources;
            if !labels.is_empty() {
                let f = ListFilter { labels, ..ListFilter::default() };
                ids.extend(
                    core.overview(now)?.iter().filter(|v| matches(v, actor, &f)).map(|v| v.resource.def.id.clone()),
                );
            }
            ids.sort();
            ids.dedup();
            if ids.is_empty() {
                return Err(crate::error::Refusal::invalid("resources", "none given and none matches").into());
            }
            let items = ids
                .iter()
                .map(|id| core.holders(id, now).map(|h| busy_item(id, &h)))
                .collect::<Result<Vec<_>, Error>>()?;
            let code = if items.iter().any(|i| i.held) { crate::host::EXIT_HELD } else { crate::host::EXIT_FREE };
            Ok(Reply::Busy(BusyRecord { code, resources: items }))
        }
        Request::Import { file, check } => Ok(Reply::Plan(core.import(actor, &file, check, now)?)),
        Request::ResourceCreate(def) => {
            let id = def.id.clone();
            core.create_resource(actor, def, now)?;
            Ok(Reply::Resource(record(core, actor, &id, now, Duration::ZERO)?))
        }
        Request::ResourceReplace(def) => {
            let id = def.id.clone();
            core.edit_resource(actor, def, now)?;
            Ok(Reply::Resource(record(core, actor, &id, now, Duration::ZERO)?))
        }
        Request::ResourcePatch { id, patch } => {
            let def = apply_patch(core.resource(&id)?.def, patch);
            core.edit_resource(actor, def, now)?;
            Ok(Reply::Resource(record(core, actor, &id, now, Duration::ZERO)?))
        }
        Request::ResourceRetire { id, retire } => {
            core.set_retired(actor, &id, retire, now)?;
            Ok(Reply::Resource(record(core, actor, &id, now, Duration::ZERO)?))
        }
        Request::Me => Ok(Reply::Me {
            login: actor.login.clone(),
            groups: actor.groups.clone(),
            admin: core.is_server_admin_actor(actor),
            released_by_admin: core.released_by_admin(&actor.login, now)?.iter().map(event_record).collect(),
        }),
        Request::Act { resource, capability, action, params } => {
            let acted = core.act(actor, &resource, &capability, &action, &params, now)?;
            let result = acted.result.map(ResultText);
            Ok(Reply::Action { resource, capability, action, result_kind: acted.kind, result })
        }
        Request::Retry { resource, capability } => {
            core.try_now(actor, &resource, &capability, now)?;
            Ok(Reply::Done { what: "to be tried at once".into() })
        }
        Request::Adapters => {
            let admin = core.is_server_admin_actor(actor);
            let adapters = core
                .adapters()
                .names()
                .into_iter()
                .filter_map(|name| {
                    Some(match core.adapters().known(&name)? {
                        Known::Ready(d) => {
                            AdapterOut { name, broken: None, log: None, describe: Some(d.describe.clone()) }
                        }
                        Known::Broken { why, stderr } => AdapterOut {
                            name,
                            broken: Some(why),
                            log: (admin && !stderr.is_empty()).then_some(stderr),
                            describe: None,
                        },
                    })
                })
                .collect();
            Ok(Reply::Adapters { adapters })
        }
    }
}

/// The reason of a release as the word the API uses.
#[must_use]
pub fn reason_word(r: ReleaseReason) -> String {
    word(&r)
}
