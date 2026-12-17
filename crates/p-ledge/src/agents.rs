//! Delegations: `pledge agents start`, `list`, `withdraw` (`SPEC.md`, section
//! 4; `doc/approval-formats.md`, section 3.1).
//!
//! `start` has the agent's key pair and certificate made by OpenSSH through
//! the one seam, [`issue`](crate::issue), composes the bundle with p-act, and
//! replies with its bytes. A delegation **exists** for pledge only from
//! `agents.delivered`: until then it is held on the connection that started
//! it, signs for no call, and has been written nowhere; a connection that ends
//! first leaves only a record entry. pledge keeps the certificate, the
//! ceilings, the services, the narrowings and the salt of their digest, which
//! the certificate carries, never the key.

use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::Timestamp;
use p_act::exchange::PledgeReason;
use p_act::limits::{DEFAULT_DELEGATION_SECONDS, MAX_DELEGATION_SECONDS};
use p_act::pact::Service;
use p_act::pact::bundle::{Bundle, Config as BundleConfig};
use p_act::rating::{Ceilings, Rating};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::text::is_showable;
use crate::config::{DEFAULT_DEADLINE_SECONDS, ServiceEntry, is_group_name, is_service_name};
use crate::control::Code;
use crate::delegations::{DelegatedService, Delegation, RatingWords, services_words};
use crate::dialog::{Description, Outcome, Wait};
use crate::holder::Protection;
use crate::issue::{Issuing, issue};
use crate::known_services::{NotOffered, Unplaced};
use crate::narrowing::{self, Asked, Narrowing, Unfit};
use crate::shared::{KeyInfo, Shared};

/// The shortest a delegation may last: a minute.
pub const MIN_VALID_SECONDS: u64 = 60;

/// The arguments of `agents.start`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartArgs {
    /// The delegation's groups.
    #[serde(default)]
    pub groups: Vec<String>,
    /// The automatic ceiling; harmless by default.
    pub automatic_ceiling: Option<RatingWords>,
    /// The ask ceiling; the worst by default.
    pub ask_ceiling: Option<RatingWords>,
    /// How long it lasts.
    pub valid_seconds: Option<u64>,
    /// A free label, for dialogs and the record.
    pub label: Option<String>,
    /// The services the bundle names: the person's own, from a file or options; never the broker's word. Empty with
    /// `entries`.
    #[serde(default)]
    pub services: Vec<ServiceEntry>,
    /// The services are the site's, from their verified entries: these (`<name>@<host>`), or with none named all that
    /// are good now.
    #[serde(default)]
    pub entries: Option<Vec<String>>,
    /// The TLS root for `https` services (PEM). With `entries` it is the broker's, and none is given.
    pub tls_root: Option<String>,
    /// The deadline the agent is told to give its calls.
    pub deadline_seconds: Option<u32>,
    /// What parameters are narrowed to; only for services from `entries`.
    #[serde(default)]
    pub narrow: Vec<Asked>,
}

/// How long `agents.start` waits for entries that are still being verified.
const ENTRIES_WAIT: Duration = Duration::from_secs(10);

/// The services of the bundle and its TLS root: the person's own as given, or the site's.
fn chosen(
    shared: &Shared,
    entries: Option<&[String]>,
    services: Vec<ServiceEntry>,
    tls_root: Option<String>,
) -> Result<(Vec<ServiceEntry>, Option<String>), Code> {
    let Some(named) = entries else { return Ok((services, tls_root)) };
    if !services.is_empty() || tls_root.is_some() {
        return Err(Code::BadArguments);
    }
    let until = Instant::now() + ENTRIES_WAIT;
    // Never the part of them that happens to be verified by now.
    if !shared.services.wait(shared.services.came(), &|| Instant::now() >= until) {
        eprintln!("pledge: the services' entries are still being verified: nothing issued; try again");
        return Err(Code::Unavailable);
    }
    let config = shared.approvals.config();
    let services = shared.services.offered(&config, named, shared.now()).map_err(|why| match why {
        NotOffered::None => Code::NoServices,
        NotOffered::NotKnown => Code::UnknownService,
        NotOffered::TooMany => Code::TooManyServices,
    })?;
    Ok((services, config.broker.as_ref().map(|broker| broker.tls_root.clone())))
}

/// The narrowings of the delegation, or why nothing is issued. A service named by URL has no signed names, so takes
/// none.
fn narrowings(
    shared: &Shared,
    asked: &[Asked],
    from_entries: bool,
    groups: &[String],
    services: &[DelegatedService],
) -> Result<Vec<Narrowing>, Code> {
    let config = shared.approvals.config();
    let marked = |s: &DelegatedService| {
        if !from_entries {
            return Err(Unplaced::NoEntry);
        }
        shared.services.narrowable(&config, &s.host, &s.name, shared.now())
    };
    let narrowings = narrowing::resolve(asked, services, &marked).map_err(|(index, why)| {
        let (code, why) = match why {
            Unfit::Service => (Code::NarrowingService, "names no service of the delegation".to_owned()),
            Unfit::NotOffered => (Code::NarrowingNotOffered, "is for a position no entry marks narrowable".to_owned()),
            Unfit::NotCome => {
                (Code::NarrowingNotOffered, "is for a service whose entry has not come since pledge started".to_owned())
            }
            Unfit::NotShowable => (Code::BadArguments, "has a value that cannot be shown as it is".to_owned()),
            Unfit::Pattern(why) => {
                (Code::BadPattern, format!("has a pattern the engine refuses: {}", crate::outside::bounded(&why, 200)))
            }
        };
        eprintln!("pledge: narrowing {} of {} of the agent {why}: nothing issued", index + 1, asked.len());
        code
    })?;
    // `agents.list` shows a delegation whole, in one line of the control socket.
    let shown = json!({"groups": groups, "services": services, "narrowings": narrowings});
    if !narrowings.is_empty() && serde_json::to_vec(&shown).map_or(usize::MAX, |b| b.len()) > PAGE_BYTES - LIST_REST {
        return Err(Code::NarrowingsTooLarge);
    }
    Ok(narrowings)
}

/// The host of a service's URL, with its port, as the question shows it.
fn url_host(url: &str) -> &str {
    url.split_once("://").map_or("", |(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
}

/// A person the broker blocks, and a delegation key it blocks, issue nothing: said to the person, in the record.
fn not_blocked(shared: &Shared, issuer: Option<&KeyInfo>) -> Result<(), Code> {
    let why = if shared.broker_state.is_blocked() {
        "the person is blocked by the broker"
    } else if issuer.is_some_and(|key| shared.broker_state.is_key_blocked(&key.fingerprint)) {
        "the delegation key is blocked by the broker"
    } else {
        return Ok(());
    };
    eprintln!("pledge: {why}: nothing issued");
    shared.event("issuing-refused", json!({"why": why}));
    Err(Code::Refused)
}

/// Starts a delegation. Returns the reply's data and the delegation, which the
/// caller holds until it is delivered.
///
/// # Errors
///
/// A [`Code`] for what is wrong: no person configured, no delegation key,
/// arguments outside what a person may set, the presence check, issuing.
pub fn start(shared: &Shared, args: StartArgs) -> Result<(Value, Delegation), Code> {
    let person = shared.approvals.config().person.clone().ok_or(Code::Refused)?;
    // With a broker configured, issuing needs the connection and a standing verified on it: nothing is
    // issued otherwise, and never a local-only delegation.
    let link = shared.link();
    if shared.approvals.config().broker.is_some() && !link.as_ref().is_some_and(|l| l.can_issue()) {
        eprintln!("pledge: the broker cannot be reached (or has not sent its standing yet): nothing issued");
        return Err(Code::BrokerUnavailable);
    }
    not_blocked(shared, shared.key_with_purpose("delegation").as_ref())?;
    let mut groups = args.groups;
    if !groups.iter().all(|g| is_group_name(g)) {
        return Err(Code::BadArguments);
    }
    groups.sort();
    groups.dedup();
    let rating = |words: Option<RatingWords>, default: Rating| {
        words.map_or(Some(default), |w| w.rating()).ok_or(Code::BadArguments)
    };
    let automatic = rating(args.automatic_ceiling, Rating::HARMLESS)?;
    let ask = rating(args.ask_ceiling, Rating::WORST)?;
    // A person cannot set an automatic ceiling above `HIGHEST_AUTOMATIC`, or above the ask ceiling.
    Ceilings::new(automatic, ask).ok_or(Code::Refused)?;
    let valid = args.valid_seconds.unwrap_or(u64::try_from(DEFAULT_DELEGATION_SECONDS).unwrap_or(0));
    if valid < MIN_VALID_SECONDS {
        return Err(Code::BadArguments);
    }
    if valid > u64::try_from(MAX_DELEGATION_SECONDS).unwrap_or(0) {
        return Err(Code::Refused);
    }
    let label = args.label.unwrap_or_else(|| "pledge agent".to_owned());
    if label.is_empty() || !is_showable(&label) {
        return Err(Code::BadArguments);
    }
    let (chosen_services, tls_root) = chosen(shared, args.entries.as_deref(), args.services, args.tls_root)?;
    // The URL rules of the hand-over, before anything is issued or asked: `pact` would refuse the bundle otherwise, and
    // a certificate would have been made for nothing. Said on the log with the entry and the rule, never the URL.
    for (index, service) in chosen_services.iter().enumerate() {
        if let Err(rule) = p_act::pact::bundle::check_url(&service.url) {
            eprintln!("pledge: services[{index}] of the agent: the url {rule}: nothing issued");
            return Err(Code::BadArguments);
        }
    }
    // The services it is for, shown in the question: at least one, each named as a call names it, none twice.
    let mut services: Vec<DelegatedService> =
        chosen_services.iter().map(|s| DelegatedService { host: s.host.clone(), name: s.name.clone() }).collect();
    services.sort();
    let named = services.len();
    services.dedup();
    if services.is_empty()
        || services.len() != named
        || !services.iter().all(|s| p_act::is_host_name(&s.host) && is_service_name(&s.name))
    {
        return Err(Code::BadArguments);
    }
    // Judged before anything is asked or issued.
    let narrowings = narrowings(shared, &args.narrow, args.entries.is_some(), &groups, &services)?;
    let bundle_config = BundleConfig {
        services: chosen_services
            .iter()
            .map(|s| Service { host: s.host.clone(), name: s.name.clone(), url: s.url.clone() })
            .collect(),
        deadline_seconds: args.deadline_seconds.unwrap_or(DEFAULT_DEADLINE_SECONDS),
        // The revocation list the broker sent, as held (it verified under this root when it was taken, and does again now): in
        // every bundle, also one made while the broker cannot be reached. Past its time it is still carried.
        tls_crl: tls_root.as_deref().and_then(|root| shared.broker_state.tls_crl(root)),
        tls_root,
    };
    // Where a service of the site is reached is the service's word, not the person's: shown.
    let reached: Vec<String> = match &args.entries {
        Some(_) => chosen_services.iter().map(|s| format!("{}@{} at {}", s.name, s.host, url_host(&s.url))).collect(),
        None => Vec::new(),
    };
    let reached = if reached.is_empty() { String::new() } else { format!("; reached: {}", reached.join(", ")) };
    // One line each, the value at its end: no value can pass for another part of the question.
    let narrowed: String = narrowings.iter().map(|n| format!("\n  narrowed: {}", n.words())).collect();
    let (automatic_words, ask_words) = (RatingWords::of(automatic), RatingWords::of(ask));
    let groups_words = if groups.is_empty() { "(none)".to_owned() } else { groups.join(",") };
    let ceilings = |words: &RatingWords| format!("{}/{}/{}", words.exposure, words.damage, words.disruption);
    let question = format!(
        "start an agent for {person}: groups {groups_words}; automatic up to {}, ask up to {}; valid {valid} seconds; for {}{reached}{narrowed}",
        ceilings(&automatic_words),
        ceilings(&ask_words),
        services_words(&services),
    );
    // The same, as the window shows it: one line each.
    let mut fields = vec![
        ("groups", groups_words),
        ("automatic up to", ceilings(&automatic_words)),
        ("ask up to", ceilings(&ask_words)),
        ("valid", format!("{valid} seconds")),
        ("for", services_words(&services)),
    ];
    if !reached.is_empty() {
        fields.push(("reached", reached.trim_start_matches("; reached: ").to_owned()));
    }
    fields.extend(narrowings.iter().map(|n| ("narrowed", n.words())));
    let what = Description { title: format!("start an agent for {person}"), fields };
    let wait = Wait::up_to(crate::control::PRESENCE_TIMEOUT);
    let issuer = shared.key_with_purpose("delegation").ok_or(Code::Unavailable)?;
    // Two steps (`adr/a-plan-keeps-two-steps-as-a-delegation-does.md`): the question, then the delegation key's
    // presence check. Where that key asks, the question is the step before its touch; where it does not, the
    // question is the check.
    let asked = if issuer.protection == Protection::Presence {
        shared.dialogs.go_on(&question, &what, &wait)
    } else {
        shared.dialogs.confirm(&question, &wait)
    };
    match asked {
        Outcome::Answer(true) => {}
        Outcome::Answer(false) | Outcome::Timeout => return Err(Code::PresenceDenied),
        Outcome::Unavailable | Outcome::Cancelled => return Err(Code::Unavailable),
    }
    // A block that arrived while the question was up.
    not_blocked(shared, Some(&issuer))?;
    let now = shared.now();
    // The grant just confirmed, fixed in the certificate the delegation key signs.
    let (automatic, ask) = (RatingWords::of(automatic), RatingWords::of(ask));
    let salt = crate::grant::new_salt().ok_or(Code::Unavailable)?;
    let grant = crate::grant::digest(&salt, &automatic, &ask, &services, &narrowings).ok_or(Code::Unavailable)?;
    let issued = issue(
        shared,
        &shared.work_dir,
        &Issuing {
            person: &person,
            groups: &groups,
            grant: &grant,
            label: &label,
            valid_seconds: valid,
            now: now.unix(),
        },
    )
    .map_err(|e| {
        eprintln!("pledge: issuing a certificate failed: {e}");
        Code::Unavailable
    })?;
    // Registered with the broker before the bundle is handed over.
    if let Some(link) = &link {
        link.register(&issued.certificate, issued.agent.delegation.as_str()).map_err(|e| match e {
            crate::broker_link::RegisterError::Unavailable => Code::BrokerUnavailable,
            crate::broker_link::RegisterError::Refused(reason) => {
                eprintln!("pledge: the broker did not register the delegation: {reason}");
                Code::BrokerRefused
            }
        })?;
    }
    // Written once, and read back with `pact`'s own parser before it is handed out.
    let bundle = Bundle::write(&bundle_config, &issued.key, &issued.certificate, now).map_err(|e| {
        eprintln!("pledge: the bundle is refused: {e}");
        if link.is_some() {
            withdraw_at_broker(shared, issued.agent.delegation.as_str());
        }
        Code::BadArguments
    })?;
    let id = issued.agent.delegation.as_str().to_owned();
    let valid_until = i64::try_from(issued.agent.valid_before).map_err(|_| Code::Unavailable)?;
    let delegation = Delegation {
        id: id.clone(),
        agent_public: issued.agent_public.clone(),
        certificate: issued.certificate.clone(),
        person,
        groups,
        automatic,
        ask,
        services,
        other_service_refused: None,
        salt: Some(salt),
        changed_refused: None,
        narrowings,
        narrowing_refused: None,
        issuer: issuer.fingerprint,
        issued: now.unix(),
        valid_until,
        withdrawn: None,
        last_asked: None,
    };
    let data = json!({
        "delegation": id,
        "bundle": STANDARD.encode(bundle.as_bytes()),
        "valid_until": Timestamp::from_unix(valid_until).map(|t| t.to_string()),
    });
    Ok((data, delegation))
}

/// `agents.delivered`: the bundle is written; the delegation exists from now on.
///
/// # Errors
///
/// [`Code::Unavailable`] if it cannot be stored.
pub fn delivered(shared: &Shared, delegation: Delegation) -> Result<Value, Code> {
    let (id, person, groups) = (delegation.id.clone(), delegation.person.clone(), delegation.groups.clone());
    let (automatic, ask, until) = (delegation.automatic.clone(), delegation.ask.clone(), delegation.valid_until);
    let (services, narrowings) = (delegation.services.clone(), delegation.narrowings.clone());
    shared.approvals.delegations.add(delegation).map_err(|_| Code::Unavailable)?;
    shared.event(
        "delegation-issued",
        json!({
            "delegation": id, "person": person, "groups": groups, "automatic": automatic, "ask": ask,
            "services": services, "narrowings": narrowings,
            "valid_until": Timestamp::from_unix(until).map(|t| t.to_string()),
        }),
    );
    Ok(json!({}))
}

/// A delegation whose bundle was not delivered: it never existed for pledge, so it is not
/// "withdrawn" (which in the record always means something that could sign was stopped);
/// the record has an event of its own.
pub fn abandoned(shared: &Shared, id: &str) {
    shared.event("delegation-not-delivered", json!({"delegation": id}));
    // A registration that succeeded for a bundle that was never delivered is withdrawn at the broker,
    // through the same path as any withdrawal (re-sent until stored).
    if shared.approvals.config().broker.is_some() {
        withdraw_at_broker(shared, id);
    }
}

/// Tells the broker about a withdrawal and follows it: noted at once, sent if connected, re-sent at every
/// sign-in and at most once a minute until the broker says it stored it. Returns where it stands.
pub fn withdraw_at_broker(shared: &Shared, id: &str) -> crate::broker_state::Withdrawal {
    use crate::broker_state::Withdrawal;
    let _ = shared.broker_state.note_withdrawal(id);
    if shared.link().is_some_and(|link| link.send_withdraw(id))
        && shared.broker_state.withdrawal(id) == Some(Withdrawal::NotTold)
    {
        let _ = shared.broker_state.set_withdrawal(id, Withdrawal::InForce);
    }
    shared.broker_state.withdrawal(id).unwrap_or(Withdrawal::NotTold)
}

/// Withdraws a delegation and records it.
///
/// # Errors
///
/// [`Code::NotFound`] if there is none, or it was withdrawn already.
pub fn withdraw(shared: &Shared, id: &str) -> Result<Value, Code> {
    let approvals = &shared.approvals;
    let withdrawn = approvals.restrict(|| approvals.delegations.withdraw(id, shared.now().unix()));
    // In force from here, also where it could not be stored: what waits under it is refused, its dialog closed.
    if !matches!(withdrawn, Ok(false)) {
        approvals.refuse_waiting(|agent| agent == id, PledgeReason::DelegationWithdrawn);
    }
    match withdrawn {
        Ok(true) => {
            let broker = shared.approvals.config().broker.is_some().then(|| withdraw_at_broker(shared, id).words());
            shared.event("delegation-withdrawn", json!({"delegation": id, "by": "person", "broker": broker}));
            Ok(json!({}))
        }
        Ok(false) => Err(Code::NotFound),
        Err(_) => Err(Code::Unavailable),
    }
}

/// The most a page of `agents.list` holds, so that the reply stays below [`crate::control::MAX_LINE`] with its envelope.
const PAGE_BYTES: usize = crate::control::MAX_LINE - 8 * 1024;
/// What an entry of `agents.list` holds beside its groups, services and narrowings, generously.
const LIST_REST: usize = 4 * 1024;

/// A page of `agents.list`: the delegations after the one named `after`, as many as fit [`PAGE_BYTES`] (at least
/// one), and whether there are more.
#[must_use]
pub fn page(shared: &Shared, after: Option<&str>) -> Value {
    let now = shared.now().unix();
    let all = shared.approvals.delegations.all();
    let start = match after {
        None => 0,
        Some(id) => all.iter().position(|d| d.id == id).map_or(all.len(), |at| at + 1),
    };
    let mut delegations: Vec<Value> = Vec::new();
    let mut bytes = 0;
    let mut more = false;
    for d in &all[start..] {
        let state = if d.withdrawn.is_some() {
            "withdrawn"
        } else if now >= d.valid_until {
            "ended"
        } else {
            "active"
        };
        let time = |t: i64| Timestamp::from_unix(t).map(|t| t.to_string());
        // An entry an earlier pledge issued must be issued again; one found changed outside pledge is marked.
        let shown = json!({
            "delegation": d.id, "person": d.person, "groups": d.groups, "automatic": d.automatic, "ask": d.ask,
            "services": d.services, "narrowings": d.narrowings,
            "issue_again": d.issue_again(), "changed_outside": d.changed_refused.is_some(),
            "valid_until": time(d.valid_until), "state": state,
            "withdrawn": d.withdrawn.and_then(time), "last_asked": d.last_asked.and_then(time),
            "broker": shared.broker_state.withdrawal(&d.id).map(|w| w.words()),
        });
        let size = serde_json::to_vec(&shown).map_or(usize::MAX, |b| b.len() + 1);
        if !delegations.is_empty() && bytes + size > PAGE_BYTES {
            more = true;
            break;
        }
        bytes += size;
        delegations.push(shown);
    }
    json!({"delegations": delegations, "more": more, "broker_as_of": shared.broker_state.as_of()})
}
