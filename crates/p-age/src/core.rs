//! The broker's state and rules, without any I/O: what is held, for whom, and
//! what follows from each event. Every method takes the time and returns the
//! messages to send ([`Effect`]); the connections (`net`) carry them out.
//!
//! The order of `SPEC.md` for a request from a service: 0 the deadline, 1 the
//! service's signature, 2 the delegation, 3 the person, then the limit. 0 to 2's
//! signatures are checked before the state is touched ([`vet`]), so that a
//! stranger's line costs no lock; the rest is here. Check 4 (R10) is made in its every-group half; the
//! binding half is stage 3.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use p_act::broker::{
    ClientRelease, DelegationMessage, EntryAnswer, NotKeptReason, NotReadyReason, NotRegisteredReason, Secret32,
    Signed, Standing, StandingContent, ToPledge,
};
use p_act::exchange::{
    Answer, Approved, BrokerReason, By, Cancel, ClearanceAnswer, ErrorCode, ErrorMessage, Message, Outcome,
    PledgeReason, Refused, Submit,
};
use p_act::limits::{CLOCK_TOLERANCE_SECONDS, MAX_DEADLINE_AHEAD_SECONDS, MAX_DELEGATION_SECONDS};
use p_act::sign::{Agent, Fingerprint, PublicKey, signature_person};
use p_act::{Clearance, Document, DocumentHash, ServiceEntry, Timestamp};

use crate::admin::AdminGroup;
use crate::certs::{self, BrokerCertificate, BrokerCertificateFailure, CertificateInput, Loaded};
use crate::crypto::Crypto;
use crate::log::{LogEntry, LogSink};
use crate::perm::{self, PermError};
use crate::register::{Actor, Mark, Registration};
use crate::register::{Register, Snapshot, Stopped};
use crate::services::{self, Listed, Services};
use crate::site::{DirectoryWatch, Mismatch, Site};
use crate::util::{shown, shown_error};

/// What the broker sends to a service on its connection.
#[derive(Debug, Clone)]
pub enum ServiceOut {
    Answer(Answer),
    Error(ErrorCode),
    /// Close after what was queued before.
    Close,
}

/// What the broker sends to a pledge on its connection.
#[derive(Debug, Clone)]
pub enum PledgeOut {
    Ready,
    /// The standing's bytes and the broker's signature over them.
    Notice {
        doc: Vec<u8>,
        sig: String,
    },
    /// A service's entry, carried as the service signed it.
    Entry(Arc<ServiceEntry>),
    /// The site CA's revocation list, as the broker's file has it and unjudged (`tls_crl`).
    TlsCrl(Arc<p_act::tls_crl::TlsCrl>),
    Submit(Box<Submit>),
    Cancel(DocumentHash),
    Registered(Fingerprint),
    NotRegistered(Fingerprint, NotRegisteredReason),
    /// The answer to a withdrawal: whether it is stored (`true`) or in force in memory only.
    Withdrawn(Fingerprint, bool),
    /// The broker is up and cannot vouch for anything: `certificate` (it has no valid one of its own) or `directory`
    /// (it has no usable directory data).
    NotReady(NotReadyReason),
    Error(ErrorCode),
    /// Close after what was queued before.
    Close,
}

impl PledgeOut {
    /// The message to write, or `None` for `Close`.
    #[must_use]
    pub fn to_message(&self) -> Option<ToPledge> {
        Some(match self {
            PledgeOut::Ready => ToPledge::Ready,
            PledgeOut::Notice { doc, sig } => ToPledge::Notice(Signed { doc: doc.clone(), sig: sig.clone() }),
            PledgeOut::Entry(entry) => ToPledge::carrying(entry),
            PledgeOut::TlsCrl(list) => ToPledge::TlsCrl { crl: list.to_pem() },
            PledgeOut::Submit(s) => ToPledge::Exchange(Box::new(Message::Submit((**s).clone()))),
            PledgeOut::Cancel(h) => ToPledge::Exchange(Box::new(Message::Cancel(Cancel { request: *h }))),
            PledgeOut::Registered(fp) => ToPledge::Registered(fp.clone()),
            PledgeOut::NotRegistered(fp, reason) => ToPledge::NotRegistered { delegation: fp.clone(), reason: *reason },
            PledgeOut::Withdrawn(fp, stored) => ToPledge::Withdrawn { delegation: fp.clone(), stored: *stored },
            PledgeOut::Error(code) => ToPledge::Exchange(Box::new(Message::Error(ErrorMessage { error: *code }))),
            PledgeOut::NotReady(reason) => ToPledge::NotReady { reason: *reason },
            PledgeOut::Close => return None,
        })
    }
}

/// Why the register on disk was not used.
#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error(transparent)]
    Perm(#[from] PermError),
    #[error("cannot read {path}: {source}")]
    Read { path: String, source: std::io::Error },
    #[error("{path} is not a register: {source}")]
    Parse { path: String, source: p_ermit::json::JsonError },
    #[error("{path} is a register that cannot be read whole: {member} has an entry that is not valid")]
    Invalid { path: String, member: &'static str },
    #[error("{path} is version {v} of the register, which this broker does not know")]
    Version { path: String, v: u32 },
    #[error(
        "there is no register at {path}: a deleted file and a damaged one are the same doubt (`page init` makes the first)"
    )]
    Missing { path: String },
    #[error("there is a register at {path} already; `page init` does not replace one")]
    Exists { path: String },
    #[error("{path} is not the broker's list of services: {}", shown(why))]
    Services { path: String, why: String },
}

/// Why the register could not be written: a code from a closed list (it goes into an administrator's answer) and
/// the operating system's text (it goes to standard error and nowhere else).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    /// `permission-denied`, `read-only`, `no-space` or `io`.
    pub code: &'static str,
    pub text: String,
}

impl StoreError {
    fn of(e: &std::io::Error) -> StoreError {
        // 30 is EROFS on Linux and macOS alike; `ErrorKind::ReadOnlyFilesystem` is not stable.
        let code = match e.kind() {
            _ if e.raw_os_error() == Some(30) => "read-only",
            std::io::ErrorKind::PermissionDenied => "permission-denied",
            std::io::ErrorKind::StorageFull => "no-space",
            _ => "io",
        };
        StoreError { code, text: e.to_string() }
    }
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// Whether a change to the register reached the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stored {
    Yes,
    /// In force in memory, but the write failed: why.
    No(StoreError),
}

/// The broker could not write its register; it goes on from memory and tries again.
#[derive(Debug, Clone)]
struct Degraded {
    why: StoreError,
    last_try: SystemTime,
}

/// A degraded broker tries the whole write again at least this often.
const RETRY_EVERY: Duration = Duration::from_secs(60);

/// A line on standard error when the broker's own certificate becomes good or bad.
fn report_broker_certificate(
    before: Option<&Result<BrokerCertificate, BrokerCertificateFailure>>,
    now: &Result<BrokerCertificate, BrokerCertificateFailure>,
) {
    match (before.map(Result::is_ok), now) {
        (None | Some(true), Err(why)) => {
            eprintln!("page: the broker's certificate is not valid ({why}): no clearances are issued");
        }
        (Some(false), Ok(_)) => eprintln!("page: the broker's certificate is valid again"),
        _ => {}
    }
}

/// A line on standard error for each certificate that was not carried, and for a directory that was refused.
fn report_certificates(loaded: &Loaded) {
    if let Some(why) = &loaded.directory_refused {
        eprintln!("page: the certificates directory is refused whole: {why}");
    }
    for n in &loaded.not_carried {
        eprintln!("page: certificate \"{}\" is not carried: {}", n.file, n.reason);
    }
}

/// What `page status` shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The closed code of why the register cannot be stored, if it cannot (the broker is degraded).
    pub degraded: Option<&'static str>,
    /// Pledges that are connected, requests held, delegations registered and how many of them are withdrawn.
    pub pledges: usize,
    pub held: usize,
    pub delegations: usize,
    pub withdrawn: usize,
    pub blocked_persons: Vec<String>,
    pub blocked_keys: Vec<String>,
    /// The list of services, by host and name.
    pub services: Vec<Listed>,
    /// The certificate input, if one is configured.
    pub certificates: Option<CertificateStatus>,
    /// The revocation list, if `tls_crl` is set: what is held (read, not verified).
    pub tls_crl: Option<TlsCrlStatus>,
    /// The broker's own certificate, which is always checked.
    pub broker_certificate: BrokerCertificateStatus,
    /// Why `ssh-keygen` cannot be used, if it cannot (`p_act`'s `Keygen::system`): the broker can then verify and sign
    /// nothing.
    pub keygen_unusable: Option<String>,
    /// The group whose members may use `admin.sock` besides root, if one is configured; otherwise root and the broker's
    /// own account are admitted.
    pub administrators: Option<AdminGroup>,
    /// The user id the broker runs as (what `page status` names when there is no group).
    pub broker_uid: u32,
    /// Where the directory part of the view came from and when (`directory.json`); decides nothing.
    pub directory: Option<crate::site::DirectoryInfo>,
    /// What the two files say that the other does not know (ignored or empty, never refused).
    pub directory_sets: crate::site::Mismatch,
    /// Why there is no `directory.json` in the view (missing or refused on its own), if that is so.
    pub directory_problem: Option<String>,
    /// How old the `directory.json` of the view is, if there is one.
    pub directory_age: Option<DirectoryAge>,
}

/// The age of the held `directory.json`, and the bound on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectoryAge {
    /// Now minus its `as_of`.
    pub seconds: u64,
    /// The setting `directory_max_age_seconds`; without it the file does not age.
    pub max_seconds: Option<u64>,
}

impl DirectoryAge {
    /// Past the setting: the broker has no usable directory data.
    #[must_use]
    pub fn stale(&self) -> bool {
        self.max_seconds.is_some_and(|max| self.seconds > max)
    }
}

/// What `page status` says of the broker's own certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerCertificateStatus {
    /// Where it is: `<broker_key>-cert.pub`, beside the key.
    pub path: String,
    /// Valid now: the broker issues clearances.
    pub valid: bool,
    /// Whole days until it ends, when it is valid.
    pub days_left: Option<i64>,
    /// `missing`, `not-yet-valid`, `expired` or `refused`, when it is not valid.
    pub failure: Option<&'static str>,
}

/// What `page status` says of the revocation list: the number and the `nextUpdate` of the list held, as read, not verified.
/// It is no condition and changes no exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsCrlStatus {
    /// `None`: nothing is held (the file is missing or is not a list).
    pub number: Option<u64>,
    /// `nextUpdate` as `2026-12-17T10:00:00Z`; `None` if nothing is held or the list says none.
    pub next_update: Option<String>,
}

/// What `page status` says of the certificates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateStatus {
    /// Carried and valid now.
    pub carried: usize,
    /// Read and not carried.
    pub not_carried: usize,
    /// The directory failed the rule and was refused whole.
    pub directory_refused: bool,
    /// `<person>:<purpose>` for each enabled person with keys who has no valid certificate for a purpose.
    pub uncovered: Vec<String>,
}

/// The broker's settings.
#[derive(Debug, Clone)]
pub struct Settings {
    /// How many requests of one agent may wait; further ones are refused (five by default).
    pub waiting_per_agent: usize,
    /// How old `directory.json` may be, from its `as_of`, in seconds. `None` (the default): it does not age.
    pub directory_max_age_seconds: Option<u64>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { waiting_per_agent: 5, directory_max_age_seconds: None }
    }
}

/// One connection, of either kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnId(pub u64);

/// A message to send to a connection.
#[derive(Debug, Clone)]
pub enum Effect {
    Service(ConnId, ServiceOut),
    Pledge(ConnId, PledgeOut),
}

fn unix(t: SystemTime) -> i64 {
    t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn at(secs: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(u64::try_from(secs).unwrap_or(0))
}

/// The refusal a service is given for a broker that is not ready: `not-ready` for the certificate (and for both),
/// `directory-stale` for the directory.
fn reason_for_service(reason: NotReadyReason) -> BrokerReason {
    match reason {
        NotReadyReason::Directory => BrokerReason::DirectoryStale,
        NotReadyReason::Certificate | NotReadyReason::Unknown => BrokerReason::NotReady,
    }
}

pub(crate) fn stamp(t: SystemTime) -> Timestamp {
    // Clamped into the years `Timestamp` supports (0000 to 9999), so the conversion cannot fail.
    Timestamp::from_unix(unix(t).clamp(0, 253_402_300_799)).expect("clamped into the supported years")
}

// ---------------------------------------------------------------------------
// Vetting: checks 0 to 2, which need signatures
// ---------------------------------------------------------------------------

/// A `submit` that passed checks 0 to 2's signatures.
#[derive(Debug, Clone)]
pub struct Vetted {
    pub submit: Submit,
    pub agent: Agent,
}

/// A `submit` that did not pass, and why: what the answer and the log need, not the request.
#[derive(Debug, Clone)]
pub struct Refusal {
    pub hash: DocumentHash,
    pub host: String,
    pub service: String,
    pub reason: BrokerReason,
}

/// Checks 0, 1 and the signature of 2, in that order; the first failure is the answer.
pub fn vet(crypto: &dyn Crypto, site: &Site, submit: Submit, now: SystemTime) -> Result<Vetted, Refusal> {
    let refuse = |submit: Submit, reason| {
        let service = &submit.request().call().service();
        Err(Refusal { hash: submit.hash(), host: service.host.clone(), service: service.name.clone(), reason })
    };
    let request = submit.request();
    let call = request.call();
    // 0. A limit that bounds what the broker holds. The tolerance applies to the bound ahead only.
    let (deadline, now_s) = (call.deadline().unix(), unix(now));
    if now_s >= deadline || deadline > now_s + MAX_DEADLINE_AHEAD_SECONDS + CLOCK_TOLERANCE_SECONDS {
        return refuse(submit, BrokerReason::Deadline);
    }
    // 1. Signed by a service key that a host of the site certified; host and service are the call's.
    let Some(host_key) = site.host_key(&call.service().host) else { return refuse(submit, BrokerReason::BadRequest) };
    if crypto.verify_request(request, submit.request_sig(), host_key).is_err() {
        return refuse(submit, BrokerReason::BadRequest);
    }
    // 2. The call is signed under a certificate of a delegation key of the person it names.
    let Ok(person) = signature_person(request.call_sig()) else { return refuse(submit, BrokerReason::Delegation) };
    let Some(key) = site.person(&person).and_then(|p| p.delegation_key().cloned()) else {
        return refuse(submit, BrokerReason::Delegation);
    };
    match crypto.verify_call(call, request.call_sig(), &key) {
        Ok(agent) => Ok(Vetted { submit, agent }),
        Err(_) => refuse(submit, BrokerReason::Delegation),
    }
}

// ---------------------------------------------------------------------------
// The state
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct Held {
    submit: Submit,
    person: String,
    agent: Fingerprint,
    /// The groups the delegation names, from its certificate (check 4 is made again with them).
    groups: Vec<String>,
    host: String,
    service: String,
    deadline: SystemTime,
    seq: u64,
    /// The service connection that waits for the answer.
    conn: Option<ConnId>,
    /// The answer, held in memory until the service's `ack` or the deadline.
    answer: Option<Answer>,
    /// An approval whose clearance could not be signed yet; the sweep tries again.
    unsigned: Option<Unsigned>,
}

impl Held {
    /// Whether the pledge's answer is still to come (an approval waiting for its clearance has come).
    fn awaits_pledge(&self) -> bool {
        self.answer.is_none() && self.unsigned.is_none()
    }
}

/// An approval that came back, or was held, and whose clearance the broker failed to sign.
#[derive(Debug, Clone)]
struct Unsigned {
    approval: String,
    /// The first failed attempt.
    since: SystemTime,
    /// The log's result for the delivery: `approval-returned` the first time, none for a held answer given again.
    delivered_as: Option<&'static str>,
}

/// How long a failed clearance signature is tried again (on the sweep, every second) before the approval is lost.
const SIGN_RETRY_FOR: Duration = Duration::from_secs(10);

#[derive(Debug)]
struct Link {
    conn: ConnId,
    nonce: Secret32,
    /// The counter of the next standing on this connection.
    next_n: u64,
    /// Whether this pledge has been given a standing and is being served (`false`: it was told `not-ready`).
    vouched: bool,
}

/// What the broker knows and holds. Sync, with no I/O but the register's file and the log.
pub struct Core {
    site: Arc<Site>,
    settings: Settings,
    register: Register,
    state_path: Option<PathBuf>,
    held: HashMap<DocumentHash, Held>,
    links: HashMap<String, Link>,
    crypto: Arc<dyn Crypto>,
    log: Box<dyn LogSink>,
    seq: u64,
    degraded: Option<Degraded>,
    /// The entries of the services, and where they are kept.
    services: Services,
    services_path: Option<PathBuf>,
    /// The release of pledge the standing names, if the site has pinned one.
    client_release: Option<ClientRelease>,
    /// The certificates the broker carries to pledge, if that input is configured.
    certs: Option<CertState>,
    /// The site CA's revocation list the broker carries to pledge, if `tls_crl` is set.
    tls_crl: Option<crate::tls_crl::TlsCrlInput>,
    /// `directory.json`, looked at again while the broker runs (`None`: the view stays as it was made).
    directory: Option<DirectoryState>,
    /// The group whose members may use `admin.sock` besides root (`administrators_group`), if one is configured.
    administrators: Option<AdminGroup>,
    /// The broker's own certificate, checked at start and once a minute. There is no mode in which it is not.
    broker_cert: BrokerCertState,
}

/// What was found when the broker's own certificate was last checked.
struct BrokerCertState {
    site_ca: PublicKey,
    last_check: SystemTime,
    result: Result<BrokerCertificate, BrokerCertificateFailure>,
}

/// The certificate input and what was read from it.
struct CertState {
    input: CertificateInput,
    loaded: Loaded,
    last_check: SystemTime,
}

/// The watched `directory.json` and when it was last looked at.
struct DirectoryState {
    watch: DirectoryWatch,
    last_look: SystemTime,
}

/// What a broker needs to know to vouch for itself: the approvals CA's key, and the time it starts.
#[derive(Debug, Clone)]
pub struct Trust {
    pub site_ca: PublicKey,
    pub now: SystemTime,
}

/// The certificates are looked at again this often.
const CERTIFICATES_EVERY: Duration = Duration::from_secs(60);
/// `directory.json` is looked at again this often.
const DIRECTORY_EVERY: Duration = Duration::from_secs(60);

impl Core {
    pub fn new(
        site: Arc<Site>,
        settings: Settings,
        register: Register,
        state_path: Option<PathBuf>,
        crypto: Arc<dyn Crypto>,
        log: Box<dyn LogSink>,
        trust: Trust,
    ) -> Core {
        let trust_now = trust.now;
        let result = crypto.check_broker_certificate(&trust.site_ca, trust.now);
        report_broker_certificate(None, &result);
        let broker_cert = BrokerCertState { site_ca: trust.site_ca, last_check: trust.now, result };
        let mut core = Core {
            site,
            settings,
            register,
            state_path,
            held: HashMap::new(),
            links: HashMap::new(),
            crypto,
            log,
            seq: 0,
            degraded: None,
            services: Services::default(),
            services_path: None,
            client_release: None,
            certs: None,
            tls_crl: None,
            directory: None,
            administrators: None,
            broker_cert,
        };
        core.report_directory(trust_now);
        core
    }

    /// Why there is no `directory.json` if there is none (a line on standard error), and what the two input files say
    /// that the other does not know (a line in the audit log), for the view made at start. Nothing here refuses
    /// anything.
    fn report_directory(&mut self, now: SystemTime) {
        if let Some(problem) = self.site.directory_problem() {
            eprintln!("page: nobody is active: {problem}");
        }
        if !self.site.mismatch().is_empty() {
            self.log_sets(now);
        }
    }

    /// An entry about the broker's own view: no host, person or request.
    fn log_view(&mut self, now: SystemTime, result: String) {
        self.log.write(&LogEntry {
            at: stamp(now),
            host: "-".to_owned(),
            service: "-".to_owned(),
            person: None,
            request: None,
            delegation: None,
            entry: None,
            result,
        });
    }

    fn log_sets(&mut self, now: SystemTime) {
        let Mismatch { names_not_in_site, groups_not_in_site, groups_without_members } = self.site.mismatch();
        let result = format!(
            "directory-sets:names={},groups={},empty={}",
            names_not_in_site.len(),
            groups_not_in_site.len(),
            groups_without_members.len()
        );
        self.log_view(now, result);
    }

    /// Watch `directory.json` from `now` on: the sweep looks at it once a minute and takes a changed, valid one.
    #[must_use]
    pub fn with_directory_watch(mut self, watch: DirectoryWatch, now: SystemTime) -> Core {
        self.directory = Some(DirectoryState { watch, last_look: now });
        self
    }

    /// Look at `directory.json` if it is time to. A file that is not taken leaves the held view standing.
    fn reload_directory(&mut self, now: SystemTime) -> Vec<Effect> {
        let Some(state) = self.directory.as_mut() else { return Vec::new() };
        if now < state.last_look + DIRECTORY_EVERY {
            return Vec::new();
        }
        state.last_look = now;
        match state.watch.look(now) {
            None => Vec::new(),
            Some(Ok(view)) => self.take_view(view, now),
            Some(Err(why)) => {
                if self.site.directory().is_some() {
                    eprintln!("page: the changed directory.json is not taken, the one held stands: {why}");
                } else {
                    eprintln!("page: nobody is active: {why}");
                    Arc::make_mut(&mut self.site).set_directory_problem(why);
                }
                Vec::new()
            }
        }
    }

    /// A view made from a `directory.json` that arrived while the broker runs replaces the held one. Requests and
    /// held answers stay. A connected pledge whose person may no longer sign in is closed; one whose groups changed
    /// is sent a new standing. What follows from a change of readiness is [`Core::track_readiness`]'s.
    fn take_view(&mut self, view: Site, now: SystemTime) -> Vec<Effect> {
        let old = std::mem::replace(&mut self.site, Arc::new(view));
        if let Some(as_of) = self.site.directory().map(|d| d.as_of.clone()) {
            self.log_view(now, format!("directory-loaded:as_of={as_of}"));
        }
        if old.mismatch() != self.site.mismatch() {
            self.log_sets(now);
        }
        let inactive: Vec<String> = self.links.keys().filter(|p| self.inactive(p, now)).cloned().collect();
        let mut fx = Vec::new();
        for link in inactive.iter().filter_map(|p| self.links.remove(p)).collect::<Vec<_>>() {
            fx.extend(closed_for_signin(link.conn));
        }
        let groups = |site: &Site, p: &str| site.person(p).map(|p| p.groups.clone());
        let changed: Vec<String> = self
            .links
            .iter()
            .filter(|(p, l)| l.vouched && groups(&old, p) != groups(&self.site, p))
            .map(|(p, _)| p.clone())
            .collect();
        fx.extend(changed.iter().filter_map(|p| self.standing(p, now).ok()));
        fx
    }

    /// The age of the held `directory.json` at `now`, if there is one.
    fn directory_age(&self, now: SystemTime) -> Option<DirectoryAge> {
        let max_seconds = self.settings.directory_max_age_seconds;
        self.site.directory_age(now).map(|seconds| DirectoryAge { seconds, max_seconds })
    }

    /// Whether the broker has directory data it may decide from at `now`: a valid file, not past the setting. Judged
    /// at each use.
    fn directory_usable(&self, now: SystemTime) -> bool {
        self.directory_age(now).is_some_and(|age| !age.stale())
    }

    fn enabled(&self, person: &str) -> bool {
        self.site.person(person).is_some_and(|p| p.enabled)
    }

    /// R10, the every-group half: the person is in every group the delegation names, now. A delegation can only narrow
    /// what the person has; a group the site file does not name is a group nobody is in.
    fn entitled(&self, person: &str, groups: &[String]) -> bool {
        groups.iter().all(|g| self.site.in_group(person, g))
    }

    /// The directory data is usable and does not have this person as active: no sign-in. (Without usable data nobody
    /// is known to be active or not, and a pledge is let in without a standing.)
    fn inactive(&self, person: &str, now: SystemTime) -> bool {
        self.directory_usable(now) && !self.enabled(person)
    }

    /// Why the broker cannot vouch for anything at `now`, if it cannot: no valid certificate of its own, or no usable
    /// directory data. Both are the same state to a pledge (let in, no standing, only what restricts is served); **if both
    /// hold, `certificate`** (without its certificate the broker could not sign a standing anyway).
    fn not_ready(&self, now: SystemTime) -> Option<NotReadyReason> {
        if !self.may_sign(now) {
            Some(NotReadyReason::Certificate)
        } else if !self.directory_usable(now) {
            Some(NotReadyReason::Directory)
        } else {
            None
        }
    }

    /// Whether the broker may sign in its own name at `now`: its certificate is valid (or is not checked at all).
    fn may_sign(&self, now: SystemTime) -> bool {
        let secs = u64::try_from(unix(now)).unwrap_or(0);
        self.broker_cert.result.as_ref().is_ok_and(|c| c.valid_after <= secs && secs < c.valid_before)
    }

    fn recheck_broker_certificate(&mut self, now: SystemTime) {
        let state = &self.broker_cert;
        if now < state.last_check + CERTIFICATES_EVERY {
            return;
        }
        let result = self.crypto.check_broker_certificate(&state.site_ca, now);
        report_broker_certificate(Some(&state.result), &result);
        self.broker_cert.last_check = now;
        self.broker_cert.result = result;
    }

    /// The list of services as [`Services::read`] gave it, and where it is kept (`None`: nothing is written). What was
    /// dropped at the reading is logged, and the file is written again without it.
    #[must_use]
    pub fn with_services(
        mut self,
        (services, dropped): (Services, Vec<services::Refused>),
        path: Option<PathBuf>,
        now: SystemTime,
    ) -> Core {
        self.services = services;
        self.services_path = path;
        for d in &dropped {
            self.log_entry(now, &d.host, &d.name, d.hash, format!("entry-dropped:{}", d.code));
        }
        if !dropped.is_empty() {
            let _ = self.store_services();
        }
        self
    }

    /// The release of pledge the standing names.
    #[must_use]
    pub fn with_client_release(mut self, release: Option<ClientRelease>) -> Core {
        self.client_release = release;
        self
    }

    /// The group whose members may use `admin.sock` (resolved once, at start).
    #[must_use]
    pub fn with_administrators(mut self, group: Option<AdminGroup>) -> Core {
        self.administrators = group;
        self
    }

    /// Set the group in a running core.
    pub fn set_administrators(&mut self, group: Option<AdminGroup>) {
        self.administrators = group;
    }

    /// The group whose members may use `admin.sock`, if one is configured.
    #[must_use]
    pub fn administrators(&self) -> Option<&AdminGroup> {
        self.administrators.as_ref()
    }

    /// The certificates the broker carries to pledge come from a directory (a separate input), checked against the approvals
    /// CA's key; they are read now, and again by the sweep when the directory changed or one has ended or begun.
    #[must_use]
    pub fn with_certificates(mut self, input: CertificateInput, now: SystemTime) -> Core {
        let loaded = certs::load(&input, &self.site, &*self.crypto, now);
        report_certificates(&loaded);
        self.certs = Some(CertState { input, loaded, last_check: now });
        self
    }

    /// The site CA's revocation list comes from a file, read now and again by the sweep (at most once a minute) when the file
    /// is another one than was read: only its form is looked at, and a connected pledge is sent what is held when it changes.
    #[must_use]
    pub fn with_tls_crl(mut self, path: PathBuf, now: SystemTime) -> Core {
        self.tls_crl = Some(crate::tls_crl::TlsCrlInput::start(path, now));
        self
    }

    /// Read the list again if the file changed; the pledges that are vouched for are sent the new one.
    fn reload_tls_crl(&mut self, now: SystemTime) -> Vec<Effect> {
        let Some(input) = self.tls_crl.as_mut() else { return Vec::new() };
        if now < input.last_check + CERTIFICATES_EVERY || !input.reread_if_changed(now) {
            return Vec::new();
        }
        let Some(list) = input.held().cloned() else { return Vec::new() };
        self.links
            .values()
            .filter(|l| l.vouched)
            .map(|l| Effect::Pledge(l.conn, PledgeOut::TlsCrl(Arc::clone(&list))))
            .collect()
    }

    /// Read the certificates again if the directory changed or something ended or began; a connected pledge whose
    /// person's set changed is sent a new standing.
    fn reload_certificates(&mut self, now: SystemTime) -> Vec<Effect> {
        let Some(state) = &self.certs else { return Vec::new() };
        if now < state.last_check + CERTIFICATES_EVERY {
            return Vec::new();
        }
        let needed = certs::changed(&state.input, &state.loaded) || state.loaded.due(now);
        // What pledge was last told is what was valid at the previous look: a certificate that ended since is a change.
        let previous = state.last_check;
        if let Some(state) = self.certs.as_mut() {
            state.last_check = now;
        }
        if !needed {
            return Vec::new();
        }
        let Some(state) = &self.certs else { return Vec::new() };
        let fresh = certs::load(&state.input, &self.site, &*self.crypto, now);
        report_certificates(&fresh);
        let changed: Vec<String> = self
            .links
            .keys()
            .filter(|p| fresh.lines_for(p, now) != state.loaded.lines_for(p, previous))
            .cloned()
            .collect();
        if let Some(state) = self.certs.as_mut() {
            state.loaded = fresh;
        }
        changed.iter().filter_map(|p| self.standing(p, now).ok()).collect()
    }

    /// The register as kept on disk. A file that cannot be read whole (not JSON, a version this broker does not
    /// know, readable by others, in a directory open to others) is an error, and so is **no file**: a deleted
    /// file and a damaged one are the same doubt, and an empty register in their place would drop the blocks
    /// without a word. The first start is [`Core::init_state`].
    pub fn read_state(path: &std::path::Path) -> Result<Register, StateError> {
        Core::read_state_for(path, None)
    }

    /// As [`Core::read_state`]; with the administrators' group the directory may also be 0710 for that group.
    pub fn read_state_for(path: &std::path::Path, group: Option<u32>) -> Result<Register, StateError> {
        Core::read_state_in(path, group, true)
    }

    /// As [`Core::read_state_for`], but a missing state directory is not made: the register is missing then.
    pub fn look_at_state_for(path: &std::path::Path, group: Option<u32>) -> Result<Register, StateError> {
        Core::read_state_in(path, group, false)
    }

    fn read_state_in(path: &std::path::Path, group: Option<u32>, make_dir: bool) -> Result<Register, StateError> {
        let shown = path.display().to_string();
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            if make_dir {
                perm::ensure_dir(dir, group)?;
            } else if dir.exists() {
                perm::check_dir(dir, group)?;
            }
        }
        if !path.exists() {
            return Err(StateError::Missing { path: shown });
        }
        perm::check_private_file(path)?;
        let bytes = std::fs::read(path).map_err(|source| StateError::Read { path: shown.clone(), source })?;
        let snapshot: Snapshot =
            p_ermit::json::from_slice(&bytes).map_err(|source| StateError::Parse { path: shown.clone(), source })?;
        if snapshot.v != 1 {
            return Err(StateError::Version { path: shown, v: snapshot.v });
        }
        Register::restore(snapshot).map_err(|member| StateError::Invalid { path: shown, member })
    }

    /// The first start: make the empty register. Refused if there is one.
    pub fn init_state(path: &std::path::Path) -> Result<(), StateError> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            perm::ensure_private_dir(dir)?;
        }
        if path.exists() {
            return Err(StateError::Exists { path: path.display().to_string() });
        }
        let bytes = serde_json::to_vec(&Register::default().snapshot())
            .map_err(|e| StateError::Read { path: path.display().to_string(), source: std::io::Error::other(e) })?;
        perm::replace_private_file(path, &bytes)
            .map_err(|source| StateError::Read { path: path.display().to_string(), source })
    }

    /// Write the whole register. The first failure makes the broker degraded (and says so on standard error);
    /// a success while degraded ends that. Every attempt is the whole write.
    fn try_store(&mut self, now: SystemTime) -> Result<(), StoreError> {
        let Some(path) = &self.state_path else { return Ok(()) };
        let result = serde_json::to_vec(&self.register.snapshot())
            .map_err(std::io::Error::other)
            .and_then(|bytes| perm::replace_private_file(path, &bytes))
            .map_err(|e| StoreError::of(&e));
        match (&result, self.degraded.is_some()) {
            (Ok(()), true) => {
                eprintln!("page: the register is stored again; no longer degraded");
                self.degraded = None;
            }
            (Err(why), false) => {
                eprintln!(
                    "page: DEGRADED: the register cannot be stored in {}: {}; going on from memory",
                    path.display(),
                    why.text
                );
                self.degraded = Some(Degraded { why: why.clone(), last_try: now });
            }
            (Err(why), true) => self.degraded = Some(Degraded { why: why.clone(), last_try: now }),
            (Ok(()), false) => {}
        }
        result
    }

    /// A change that restricts is in force at once; this stores it, and says whether that worked.
    fn store_restriction(&mut self, now: SystemTime) -> Stored {
        match self.try_store(now) {
            Ok(()) => Stored::Yes,
            Err(why) => Stored::No(why),
        }
    }

    /// A change that permits happens only if the register can be written: it is applied, stored, and undone if
    /// the write fails. Nothing is permitted that would not survive a restart as recorded.
    fn permit(&mut self, now: SystemTime, change: impl FnOnce(&mut Register)) -> Result<(), StoreError> {
        let before = self.register.clone();
        change(&mut self.register);
        self.try_store(now).inspect_err(|_| self.register = before)
    }

    /// Why the register could not be stored, if it cannot: the broker is degraded.
    #[must_use]
    pub fn degraded(&self) -> Option<&str> {
        self.degraded.as_ref().map(|d| d.why.text.as_str())
    }

    /// The closed code of why the register cannot be stored, if it cannot.
    #[must_use]
    pub fn degraded_code(&self) -> Option<&'static str> {
        self.degraded.as_ref().map(|d| d.why.code)
    }

    fn log(&mut self, now: SystemTime, h: &HeldInfo, result: &str) {
        self.log.write(&LogEntry {
            at: stamp(now),
            host: h.host.clone(),
            service: h.service.clone(),
            person: h.person.clone(),
            request: Some(h.hash),
            delegation: None,
            entry: None,
            result: result.to_owned(),
        });
    }

    /// An entry about a delegation, for the administrator: what a pledge did that an honest one does not.
    fn log_delegation(&mut self, now: SystemTime, person: &str, delegation: &Fingerprint, result: &str) {
        self.log.write(&LogEntry {
            at: stamp(now),
            host: "-".to_owned(),
            service: "-".to_owned(),
            person: Some(person.to_owned()),
            request: None,
            delegation: Some(delegation.to_string()),
            entry: None,
            result: result.to_owned(),
        });
    }

    /// An entry about a service's entry: the host, the name, the hash and the code, nothing else of it.
    fn log_entry(&mut self, now: SystemTime, host: &str, name: &str, entry: DocumentHash, result: String) {
        self.log.write(&LogEntry {
            at: stamp(now),
            host: host.to_owned(),
            // A service's name has no bound of its own in the formats, and this one may be a stranger's.
            service: shown(name),
            person: None,
            request: None,
            delegation: None,
            entry: Some(entry),
            result,
        });
    }

    /// Requests that are held and not answered, of one agent.
    fn waiting_of(&self, agent: &Fingerprint) -> usize {
        self.held.values().filter(|h| h.answer.is_none() && &h.agent == agent).count()
    }

    // --- services ---------------------------------------------------------

    /// A request that is refused before it is held: the answer, and the end of the connection.
    pub fn refuse(&mut self, conn: ConnId, refusal: &Refusal, now: SystemTime) -> Vec<Effect> {
        let info =
            HeldInfo { host: refusal.host.clone(), service: refusal.service.clone(), person: None, hash: refusal.hash };
        self.log(now, &info, &format!("refused:{}", refusal.reason.wire()));
        refused_to_service(conn, refusal.hash, refusal.reason)
    }

    /// A message about a request the receiver does not hold (or does not hold for the sender) is ignored and
    /// logged: the hash and the time, nothing else.
    fn ignore(&mut self, now: SystemTime, person: Option<&str>, hash: DocumentHash, what: &str) -> Vec<Effect> {
        let info = HeldInfo { host: "-".to_owned(), service: "-".to_owned(), person: person.map(str::to_owned), hash };
        self.log(now, &info, &format!("ignored:{what}"));
        Vec::new()
    }

    /// A `submit` whose request did not parse: refused for the hash of its bytes, logged without names.
    pub fn refuse_unparsed(&mut self, conn: ConnId, hash: DocumentHash, now: SystemTime) -> Vec<Effect> {
        let info = HeldInfo { host: "-".to_owned(), service: "-".to_owned(), person: None, hash };
        self.log(now, &info, "refused:bad-request");
        refused_to_service(conn, hash, BrokerReason::BadRequest)
    }

    /// The bound on signature work was reached: the request was not looked at, so it is refused `busy`.
    pub fn refuse_busy(&mut self, conn: ConnId, hash: DocumentHash) -> Vec<Effect> {
        refused_to_service(conn, hash, BrokerReason::Busy)
    }

    /// Write the list of services, whole. A failure is a line on standard error.
    fn store_services(&self) -> std::io::Result<()> {
        let Some(path) = &self.services_path else { return Ok(()) };
        self.services.store(path).inspect_err(|e| {
            eprintln!("page: the list of services cannot be stored in {}: {e}", path.display());
        })
    }

    /// A service's entry that is not taken into the list: the answer, and one line in the log.
    pub fn refuse_entry(&mut self, refused: &services::Refused, now: SystemTime) -> EntryAnswer {
        let services::Refused { host, name, hash, code, reason } = refused;
        self.log_entry(now, host, name, *hash, format!("entry-refused:{code}"));
        EntryAnswer::NotKept { entry: *hash, reason: *reason }
    }

    /// A service's entry that passed [`services::vet`]: compared with the list, stored, and carried to every pledge that
    /// has its standing. What cannot be stored is not kept: what a pledge is told must survive a restart.
    pub fn keep_entry(&mut self, entry: ServiceEntry, now: SystemTime) -> (EntryAnswer, Vec<Effect>) {
        let before = self.services.clone();
        let entry = match self.services.put(entry, now) {
            Ok(entry) => entry,
            Err(refused) => return (self.refuse_entry(&refused, now), Vec::new()),
        };
        let (service, hash) = (&entry.service, entry.hash());
        if self.store_services().is_err() {
            self.services = before;
            self.log_entry(now, &service.host, &service.name, hash, "entry-refused:not-stored".to_owned());
            return (EntryAnswer::NotKept { entry: hash, reason: NotKeptReason::Unavailable }, Vec::new());
        }
        self.log_entry(now, &service.host, &service.name, hash, "entry-kept".to_owned());
        let carried = |l: &Link| Effect::Pledge(l.conn, PledgeOut::Entry(Arc::clone(&entry)));
        (EntryAnswer::Kept(hash), self.links.values().filter(|l| l.vouched).map(carried).collect())
    }

    /// Whether the person is blocked.
    #[must_use]
    pub fn is_blocked(&self, person: &str) -> bool {
        self.register.is_blocked(person)
    }

    /// A request that passed [`vet`]: checks 2 (registered), 3 and the limit, then held and put to the pledge.
    pub fn submit(&mut self, conn: ConnId, vetted: Vetted, now: SystemTime) -> Vec<Effect> {
        let Vetted { submit, agent } = vetted;
        let hash = submit.hash();
        // The same bytes again: attach, do not check or count again.
        if let Some(h) = self.held.get_mut(&hash) {
            let mut fx = Vec::new();
            if let Some(old) = h.conn.replace(conn)
                && old != conn
            {
                fx.push(Effect::Service(old, ServiceOut::Error(ErrorCode::Superseded)));
                fx.push(Effect::Service(old, ServiceOut::Close));
            }
            fx.extend(self.answer_again(hash, conn, now));
            return fx;
        }
        let call = submit.request().call();
        let (host, service) = (call.service().host.clone(), call.service().name.clone());
        let deny = |core: &mut Core, person: Option<String>, reason: BrokerReason| {
            let info = HeldInfo { host: host.clone(), service: service.clone(), person, hash };
            core.log(now, &info, &format!("refused:{}", reason.wire()));
            refused_to_service(conn, hash, reason)
        };
        // Check 0 again, at the moment of holding: the signature work of `vet` takes time (more on a loaded
        // machine), and a request whose deadline passed meanwhile is answered now, not held until a sweep.
        if now >= at(call.deadline().unix()) {
            return deny(self, Some(agent.person.clone()), BrokerReason::Deadline);
        }
        let fingerprint = agent.delegation.clone();
        let person = match self.register.person_for(fingerprint.as_str(), now) {
            Ok(person) if person == agent.person => person.to_owned(),
            Ok(_) | Err(Stopped::Unknown | Stopped::Ended | Stopped::Withdrawn) => {
                return deny(self, Some(agent.person.clone()), BrokerReason::Delegation);
            }
            Err(Stopped::PersonBlocked) => return deny(self, Some(agent.person.clone()), BrokerReason::Person),
        };
        // A blocked agent key, or the delegation key behind it, is a delegation that stops here (check 2).
        if self.register.is_key_blocked(fingerprint.as_str()) || self.delegation_key_blocked(&person) {
            return deny(self, Some(person), BrokerReason::Delegation);
        }
        // 2a. While the broker is not ready (no valid certificate of its own, or no usable directory data) the request
        // is refused with that state's code and **not held**: `not-ready` for the certificate, `directory-stale` for the
        // directory, and `not-ready` if both hold. (A request already held stays held to its deadline.)
        if let Some(reason) = self.not_ready(now) {
            return deny(self, Some(person), reason_for_service(reason));
        }
        if !self.enabled(&person) {
            return deny(self, Some(person), BrokerReason::Person);
        }
        if !self.entitled(&person, &agent.groups) {
            return deny(self, Some(person), BrokerReason::NotEntitled);
        }
        if self.waiting_of(&fingerprint) >= self.settings.waiting_per_agent {
            return deny(self, Some(person), BrokerReason::TooManyWaiting);
        }
        self.seq += 1;
        let deadline = at(call.deadline().unix());
        let mut fx = Vec::new();
        if let Some(link) = self.links.get(&person).filter(|l| l.vouched) {
            fx.push(Effect::Pledge(link.conn, PledgeOut::Submit(Box::new(submit.clone()))));
        }
        self.held.insert(
            hash,
            Held {
                submit,
                person,
                agent: fingerprint,
                groups: agent.groups.clone(),
                host,
                service,
                deadline,
                seq: self.seq,
                conn: Some(conn),
                answer: None,
                unsigned: None,
            },
        );
        fx
    }

    /// The service no longer wants an answer. Only the connection that holds the request may say so.
    pub fn cancel(&mut self, conn: ConnId, hash: DocumentHash, now: SystemTime) -> Vec<Effect> {
        let owned = self.held.get(&hash).is_some_and(|h| h.conn == Some(conn) && h.answer.is_none());
        if !owned {
            return self.ignore(now, None, hash, "cancel");
        }
        let Some(h) = self.held.remove(&hash) else { return Vec::new() };
        self.log(now, &HeldInfo::of(&h, hash), "cancelled");
        let mut fx = vec![Effect::Service(conn, ServiceOut::Close)];
        if let Some(link) = self.links.get(&h.person) {
            fx.push(Effect::Pledge(link.conn, PledgeOut::Cancel(hash)));
        }
        fx
    }

    /// The service has the answer: drop what was held.
    pub fn ack(&mut self, conn: ConnId, hash: DocumentHash, now: SystemTime) -> Vec<Effect> {
        match self.held.get(&hash) {
            Some(h) if h.conn == Some(conn) && h.answer.is_some() => {
                self.held.remove(&hash);
                vec![Effect::Service(conn, ServiceOut::Close)]
            }
            _ => self.ignore(now, None, hash, "ack"),
        }
    }

    /// A service connection ended. It does not cancel: the service may submit the same bytes again.
    pub fn service_gone(&mut self, conn: ConnId) {
        for h in self.held.values_mut().filter(|h| h.conn == Some(conn)) {
            h.conn = None;
        }
    }

    // --- pledges ----------------------------------------------------------

    fn standing(&mut self, person: &str, now: SystemTime) -> Result<Effect, ()> {
        if self.not_ready(now).is_some() {
            return Err(());
        }
        let Some(link) = self.links.get_mut(person) else { return Err(()) };
        let n = link.next_n;
        link.next_n += 1;
        let (conn, nonce) = (link.conn, link.nonce);
        let known = self.site.person(person);
        let content = StandingContent {
            to: person.to_owned(),
            nonce,
            n,
            at: stamp(now),
            blocked: self.register.is_blocked(person),
            blocked_keys: known
                .map(|p| p.key_fingerprints())
                .unwrap_or_default()
                .into_iter()
                .filter(|fp| self.register.is_key_blocked(fp.as_str()))
                .collect(),
            withdrawn: self.register.withdrawn_of(person, now).iter().filter_map(|fp| fp.parse().ok()).collect(),
            certificates: self.certs.as_ref().map(|s| s.loaded.lines_for(person, now)).unwrap_or_default(),
            groups: known.map(|p| p.groups.clone()).unwrap_or_default(),
            client_release: self.client_release.clone(),
        };
        // `compose` writes every member, the lists sorted and without duplicates, and checks the result.
        let standing = Standing::compose(&content)
            .map_err(|e| eprintln!("page: cannot write the standing: {}", shown_error(&e)))?;
        match self.crypto.sign_standing(&standing) {
            Ok(sig) => Ok(Effect::Pledge(conn, PledgeOut::Notice { doc: standing.as_bytes().to_vec(), sig })),
            Err(e) => {
                eprintln!("page: cannot sign the standing: {}", e.for_the_log());
                Err(())
            }
        }
    }

    /// A pledge signed in: it is told it is ready, then the standing, then every service's entry, then the revocation list if
    /// there is one, then every request that waited.
    pub fn pledge_signed_in(&mut self, person: &str, conn: ConnId, nonce: &Secret32, now: SystemTime) -> Vec<Effect> {
        // The view may have changed since the sign-in was checked.
        if self.inactive(person, now) {
            return closed_for_signin(conn);
        }
        let mut fx = Vec::new();
        let not_ready = self.not_ready(now);
        let vouch = not_ready.is_none();
        if let Some(old) = self.links.insert(person.to_owned(), Link { conn, nonce: *nonce, next_n: 0, vouched: vouch })
        {
            fx.push(Effect::Pledge(old.conn, PledgeOut::Error(ErrorCode::Superseded)));
            fx.push(Effect::Pledge(old.conn, PledgeOut::Close));
        }
        fx.push(Effect::Pledge(conn, PledgeOut::Ready));
        if vouch {
            fx.extend(self.greet(person, conn, now));
        } else {
            // Let in, without a standing: the broker cannot vouch for anything. Only what restricts is served; the
            // standing comes when the certificate is valid again, without a new sign-in.
            fx.extend(not_ready.map(|reason| Effect::Pledge(conn, PledgeOut::NotReady(reason))));
        }
        fx
    }

    /// What a pledge is sent once the broker can vouch: the standing, every service's entry, the revocation list, every
    /// request that waited.
    fn greet(&mut self, person: &str, conn: ConnId, now: SystemTime) -> Vec<Effect> {
        let mut fx = Vec::new();
        match self.standing(person, now) {
            Ok(notice) => fx.push(notice),
            Err(()) => {
                // The standing could not be made or signed after all: not ready, and the connection stays.
                if let Some(link) = self.links.get_mut(person) {
                    link.vouched = false;
                }
                fx.push(Effect::Pledge(conn, PledgeOut::NotReady(NotReadyReason::Certificate)));
                return fx;
            }
        }
        fx.extend(self.services.entries().map(|e| Effect::Pledge(conn, PledgeOut::Entry(Arc::clone(e)))));
        fx.extend(
            self.tls_crl
                .as_ref()
                .and_then(|i| i.held())
                .map(|list| Effect::Pledge(conn, PledgeOut::TlsCrl(Arc::clone(list)))),
        );
        let mut waiting: Vec<&Held> =
            self.held.values().filter(|h| h.person == person && h.awaits_pledge() && now < h.deadline).collect();
        waiting.sort_by_key(|h| h.seq);
        fx.extend(waiting.into_iter().map(|h| Effect::Pledge(conn, PledgeOut::Submit(Box::new(h.submit.clone())))));
        fx
    }

    /// When the broker's readiness changes, the pledges that are connected are told: `not-ready` once when it ends, and
    /// the standing (and what waited) when it is valid again.
    fn track_readiness(&mut self, now: SystemTime) -> Vec<Effect> {
        let not_ready = self.not_ready(now);
        let ready = not_ready.is_none();
        let mut fx = Vec::new();
        let persons: Vec<(String, ConnId, bool)> =
            self.links.iter().map(|(p, l)| (p.clone(), l.conn, l.vouched)).collect();
        for (person, conn, vouched) in persons {
            if ready && !vouched {
                if let Some(link) = self.links.get_mut(&person) {
                    link.vouched = true;
                }
                fx.extend(self.greet(&person, conn, now));
            } else if !ready && vouched {
                if let Some(link) = self.links.get_mut(&person) {
                    link.vouched = false;
                }
                fx.extend(not_ready.map(|reason| Effect::Pledge(conn, PledgeOut::NotReady(reason))));
            }
        }
        fx
    }

    /// A pledge connection ended. Its requests stay waiting.
    pub fn pledge_gone(&mut self, person: &str, conn: ConnId) {
        if self.links.get(person).is_some_and(|l| l.conn == conn) {
            self.links.remove(person);
        }
    }

    /// The outcome of a request is final: held in memory for the service, and logged.
    fn finish(&mut self, hash: DocumentHash, outcome: Outcome, result: &str, now: SystemTime) -> Vec<Effect> {
        self.settle(hash, outcome, Some(result), now)
    }

    /// As [`Core::finish`], logged only if `result` is given.
    fn settle(&mut self, hash: DocumentHash, outcome: Outcome, result: Option<&str>, now: SystemTime) -> Vec<Effect> {
        let Some(h) = self.held.get_mut(&hash) else { return Vec::new() };
        let answer = Answer { request: hash, outcome };
        h.answer = Some(answer.clone());
        h.unsigned = None;
        let conn = h.conn;
        let info = HeldInfo::of(h, hash);
        if let Some(result) = result {
            self.log(now, &info, result);
        }
        conn.map(|c| Effect::Service(c, ServiceOut::Answer(answer))).into_iter().collect()
    }

    /// The answer to a request that is held with its answer, given again on a resubmission. A refusal, a decline and the
    /// like are given as they are. A held **`approved`** is not: the approval is the pledge's and stays the same bytes,
    /// but the clearance is the broker's and is **made anew**, with `at` = now, after the checks for the request are
    /// run again at this moment (a clearance is accepted for 60 s, and the connection that died was noticed only after
    /// 90 s of silence, so the old one could be too old on delivery). If a check no longer passes the answer is
    /// `refused` with that reason, held in place of the approval, and the log has `approval-lost:<code>`. No age test on
    /// the old clearance: one rule. A clearance that cannot be signed follows [`Core::sign_and_deliver`]. The caller has
    /// made `conn` the connection that holds the request.
    fn answer_again(&mut self, hash: DocumentHash, conn: ConnId, now: SystemTime) -> Vec<Effect> {
        let Some(answer) = self.held.get(&hash).and_then(|h| h.answer.clone()) else { return Vec::new() };
        let Outcome::Approved(approved) = &answer.outcome else {
            return vec![Effect::Service(conn, ServiceOut::Answer(answer))];
        };
        self.clear_held(hash, approved.approval(), None, now)
    }

    /// The checks for a held approval run again, then its clearance signed and delivered.
    fn clear_held(
        &mut self,
        hash: DocumentHash,
        approval: &str,
        delivered_as: Option<&'static str>,
        now: SystemTime,
    ) -> Vec<Effect> {
        match self.recheck(&hash, approval, now) {
            Ok(()) => self.sign_and_deliver(hash, approval, delivered_as, now),
            Err(reason) => self.finish(
                hash,
                Outcome::Refused(Refused::Broker(reason)),
                &format!("approval-lost:{}", reason.wire()),
                now,
            ),
        }
    }

    /// The clearance for an approval, signed and delivered with it. If the signature fails the approval stays held and
    /// nothing is said to the service; the sweep tries again (each failure is a line on standard error) until
    /// [`SIGN_RETRY_FOR`] after the first failure. Then the answer is `refused` `not-ready`, held like any other, the
    /// approval is dropped, and the log has `approval-lost:sign`.
    fn sign_and_deliver(
        &mut self,
        hash: DocumentHash,
        approval: &str,
        delivered_as: Option<&'static str>,
        now: SystemTime,
    ) -> Vec<Effect> {
        if let Ok(outcome) = self.clearance_for(hash, approval, now) {
            return self.settle(hash, outcome, delivered_as, now);
        }
        let Some(h) = self.held.get_mut(&hash) else { return Vec::new() };
        let since = h.unsigned.as_ref().map_or(now, |u| u.since);
        if now < since + SIGN_RETRY_FOR {
            h.answer = None;
            h.unsigned = Some(Unsigned { approval: approval.to_owned(), since, delivered_as });
            return Vec::new();
        }
        eprintln!(
            "page: an approval by {} was lost: no clearance could be signed for {} s",
            h.person,
            SIGN_RETRY_FOR.as_secs()
        );
        self.finish(hash, Outcome::Refused(Refused::Broker(BrokerReason::NotReady)), "approval-lost:sign", now)
    }

    /// The checks for a held request, again, at `now`: in the order of the first time. The approval's key is not
    /// blocked; the delegation is registered, not ended or withdrawn, its person is not blocked, neither it nor the
    /// delegation key behind it is a blocked key; the broker is ready; the person is enabled and in every group the
    /// delegation names.
    fn recheck(&self, hash: &DocumentHash, approval: &str, now: SystemTime) -> Result<(), BrokerReason> {
        let h = self.held.get(hash).ok_or(BrokerReason::Delegation)?;
        if p_act::sign::signature_fingerprint(approval).is_ok_and(|fp| self.register.is_key_blocked(fp.as_str())) {
            return Err(BrokerReason::Person);
        }
        match self.register.person_for(h.agent.as_str(), now) {
            Ok(person) if person == h.person => {}
            Ok(_) | Err(Stopped::Unknown | Stopped::Ended | Stopped::Withdrawn) => {
                return Err(BrokerReason::Delegation);
            }
            Err(Stopped::PersonBlocked) => return Err(BrokerReason::Person),
        }
        if self.register.is_key_blocked(h.agent.as_str()) || self.delegation_key_blocked(&h.person) {
            return Err(BrokerReason::Delegation);
        }
        if let Some(reason) = self.not_ready(now) {
            return Err(reason_for_service(reason));
        }
        if !self.enabled(&h.person) {
            return Err(BrokerReason::Person);
        }
        if !self.entitled(&h.person, &h.groups) {
            return Err(BrokerReason::NotEntitled);
        }
        Ok(())
    }

    /// An answer from the pledge of `person`. What it names must be a request the broker put to that person
    /// and still holds; anything else is ignored. The approval is not checked here: it is the service's.
    pub fn pledge_answer(&mut self, person: &str, answer: Answer, now: SystemTime) -> Vec<Effect> {
        let hash = answer.request;
        let held = self.held.get(&hash).is_some_and(|h| h.person == person && h.awaits_pledge());
        if !held {
            return self.ignore(now, Some(person), hash, "answer");
        }
        let deadline = self.held.get(&hash).map_or(now, |h| h.deadline);
        match answer.outcome {
            Outcome::Approved(approved) => {
                // An approval by a blocked key is given no clearance. The key is read from the certificate inside
                // the signature, as the person is: a claim, which only ever makes the broker refuse more.
                let by_blocked = p_act::sign::signature_fingerprint(approved.approval())
                    .is_ok_and(|fp| self.register.is_key_blocked(fp.as_str()));
                if by_blocked {
                    return self.finish(
                        hash,
                        Outcome::Refused(Refused::Broker(BrokerReason::Person)),
                        "refused:person",
                        now,
                    );
                }
                if now >= deadline {
                    // An approval that comes late is worthless.
                    return self.finish(hash, Outcome::Expired(By::Broker), "expired", now);
                }
                // The checks of the first time, again, as for a held answer given again: the view may have changed since
                // the request was put to the person (the delegation's end, the broker's state, the person's standing).
                if let Err(reason) = self.recheck(&hash, approved.approval(), now) {
                    let result = match reason {
                        BrokerReason::Person => "refused:person".to_owned(),
                        other => format!("approval-lost:{}", other.wire()),
                    };
                    return self.finish(hash, Outcome::Refused(Refused::Broker(reason)), &result, now);
                }
                self.sign_and_deliver(hash, approved.approval(), Some("approval-returned"), now)
            }
            Outcome::Declined => self.finish(hash, Outcome::Declined, "declined", now),
            Outcome::Refused(refused) => {
                // Built from what was parsed, never passed on: only pledge's own reasons count as pledge's.
                let reason = match refused {
                    Refused::Pledge(r) => r,
                    Refused::Broker(_) | Refused::Unknown => PledgeReason::Unknown,
                };
                self.finish(hash, Outcome::Refused(Refused::Pledge(reason)), &format!("refused:{}", reason.wire()), now)
            }
            Outcome::Expired(_) => self.finish(hash, Outcome::Expired(By::Pledge), "expired", now),
            Outcome::Unknown => self.ignore(now, Some(person), hash, "answer"),
        }
    }

    fn clearance_for(&self, hash: DocumentHash, approval: &str, now: SystemTime) -> Result<Outcome, ()> {
        if !self.may_sign(now) {
            eprintln!("page: no clearance: the broker has no valid certificate");
            return Err(());
        }
        let clearance =
            Clearance::compose(hash, p_act::clearance::approval_hash(approval), stamp(now)).map_err(drop)?;
        let sig = self
            .crypto
            .sign_clearance(&clearance)
            .map_err(|e| eprintln!("page: cannot sign a clearance: {}", e.for_the_log()))?;
        let with = ClearanceAnswer::new(clearance, &sig).map_err(drop)?;
        let approved = Approved::new(approval, Some(with)).map_err(drop)?;
        Ok(Outcome::Approved(approved))
    }

    fn delegation_key_blocked(&self, person: &str) -> bool {
        self.site
            .person(person)
            .and_then(|p| p.delegation_key())
            .is_some_and(|k| self.register.is_key_blocked(k.fingerprint().as_str()))
    }

    /// Whether this person is known: in the site file, or by a registered delegation.
    #[must_use]
    pub fn knows_person(&self, person: &str) -> bool {
        self.site.person(person).is_some() || self.register.knows_person(person)
    }

    /// Whether this key is one an administrator can name: one of a person's keys in the site file, or the key of a
    /// registered delegation.
    #[must_use]
    pub fn knows_key(&self, fingerprint: &str) -> bool {
        self.site.owner_of_key(fingerprint).is_some() || self.register.knows_delegation(fingerprint)
    }

    /// Whether the key is blocked.
    #[must_use]
    pub fn key_is_blocked(&self, fingerprint: &str) -> bool {
        self.register.is_key_blocked(fingerprint)
    }

    /// Whether this delegation is registered.
    #[must_use]
    pub fn knows_delegation(&self, fingerprint: &str) -> bool {
        self.register.knows_delegation(fingerprint)
    }

    /// Why a pledge whose signature verified may not sign in as this person at `now`, if it may not: `signin` for a
    /// person who is not active, `blocked`.
    #[must_use]
    pub fn signin_refusal(&self, person: &str, now: SystemTime) -> Option<ErrorCode> {
        if self.inactive(person, now) {
            Some(ErrorCode::Signin)
        } else {
            self.signin_blocked(person).then_some(ErrorCode::Blocked)
        }
    }

    /// Whether the person or the connection key is blocked.
    #[must_use]
    pub fn signin_blocked(&self, person: &str) -> bool {
        self.register.is_blocked(person)
            || self
                .site
                .person(person)
                .and_then(|p| p.connection_key())
                .is_some_and(|k| self.register.is_key_blocked(k.fingerprint().as_str()))
    }

    /// A delegation pledge registers. Authenticated by the sign-in alone; the certificate is what authorises it.
    pub fn register_delegation(
        &mut self,
        person: &str,
        conn: ConnId,
        message: &DelegationMessage,
        now: SystemTime,
    ) -> Vec<Effect> {
        let reply = |out| vec![Effect::Pledge(conn, out)];
        // The certificate was read under formats section 3.1 when the message was parsed; one that breaks them
        // never gets here (it has no fingerprint to answer under: `error malformed-line`).
        let (agent, cert) = (&message.agent, message.certificate.as_str());
        let fp = agent.delegation.clone();
        let no = |why| reply(PledgeOut::NotRegistered(fp.clone(), why));
        // Registering permits: nothing that permits is served while the broker is not ready, for either reason. (p-act's
        // `NotRegisteredReason` has no `directory-stale`: `unavailable` is what is said.)
        // The second: a message that was on its way when a new view closed the connection.
        if self.not_ready(now).is_some() || !self.enabled(person) {
            return no(NotRegisteredReason::Unavailable);
        }
        if agent.person != person {
            return no(NotRegisteredReason::NotYours);
        }
        if self.register.is_blocked(person)
            || self.register.is_key_blocked(fp.as_str())
            || self.delegation_key_blocked(person)
        {
            return no(NotRegisteredReason::Blocked);
        }
        let (from, until) = (
            i64::try_from(agent.valid_after).unwrap_or(i64::MAX),
            i64::try_from(agent.valid_before).unwrap_or(i64::MAX),
        );
        if until.saturating_sub(from) > MAX_DELEGATION_SECONDS {
            return no(NotRegisteredReason::TooLong);
        }
        if unix(now) < from || unix(now) >= until {
            return no(NotRegisteredReason::BadCertificate);
        }
        let Some(key) = self.site.person(person).and_then(|p| p.delegation_key().cloned()) else {
            return no(NotRegisteredReason::NotYours);
        };
        if self.crypto.check_agent_certificate(cert, &key).is_err() {
            return no(NotRegisteredReason::BadCertificate);
        }
        // A certificate that is known changes nothing, so nothing needs writing.
        if self.register.person_of(fp.as_str()).is_none() {
            // What the register keeps beside the fingerprint is read back under the same rule, so it is made fit to be:
            // the label is free text of the certificate, shown escaped and bounded.
            let details = Registration {
                groups: agent.groups.iter().filter(|g| crate::register::valid_account(g)).cloned().collect(),
                label: shown(&agent.key_id),
                registered: Some(now),
            };
            let change = |r: &mut Register| r.register(fp.as_str(), person, at(until), details);
            if self.permit(now, change).is_err() {
                // Registering permits: refused while the register cannot be written. `unavailable` says nothing
                // about why, and the connection stays open.
                return no(NotRegisteredReason::Unavailable);
            }
        }
        reply(PledgeOut::Registered(fp))
    }

    /// The person withdraws one of their own delegations. Requests waiting under it are refused. The answer says
    /// whether the withdrawal is stored; a repeated one changes nothing and is answered with the current truth
    /// (the write is tried again). A delegation the broker does not know has nothing to stop: answered `stored`.
    /// Another person's is answered **exactly alike**, so that the answer cannot tell the two apart, and nothing
    /// changes (no write is attempted); it is logged for the administrator, since an honest pledge never sends one.
    pub fn withdraw(&mut self, person: &str, conn: ConnId, delegation: &Fingerprint, now: SystemTime) -> Vec<Effect> {
        let answer = |stored| Effect::Pledge(conn, PledgeOut::Withdrawn(delegation.clone(), stored));
        match self.register.person_of(delegation.as_str()) {
            None => return vec![answer(true)],
            Some(owner) if owner != person => {
                self.log_delegation(now, person, delegation, "foreign-withdrawal");
                return vec![answer(true)];
            }
            Some(_) => {}
        }
        self.register.withdraw(delegation.as_str(), Mark::new(now, Actor::Pledge { person: person.to_owned() }));
        // In force whether or not it is stored.
        let stored = self.store_restriction(now) == Stored::Yes;
        let hashes: Vec<_> =
            self.held.iter().filter(|(_, h)| h.answer.is_none() && &h.agent == delegation).map(|(k, _)| *k).collect();
        let mut fx = self.refuse_held(hashes, BrokerReason::Delegation, now);
        fx.push(answer(stored));
        fx
    }

    fn refuse_held(&mut self, hashes: Vec<DocumentHash>, reason: BrokerReason, now: SystemTime) -> Vec<Effect> {
        let mut fx = Vec::new();
        for hash in hashes {
            if let Some(link) = self.held.get(&hash).and_then(|h| self.links.get(&h.person)) {
                fx.push(Effect::Pledge(link.conn, PledgeOut::Cancel(hash)));
            }
            fx.extend(self.finish(
                hash,
                Outcome::Refused(Refused::Broker(reason)),
                &format!("refused:{}", reason.wire()),
                now,
            ));
        }
        fx
    }

    /// An administrator blocks a person: what waits for them is refused, and a connected pledge is told.
    pub fn block_person(&mut self, person: &str, by: Actor, now: SystemTime) -> (Vec<Effect>, Stored) {
        self.register.block(person, Mark::new(now, by));
        let stored = self.store_restriction(now);
        let hashes: Vec<_> =
            self.held.iter().filter(|(_, h)| h.answer.is_none() && h.person == person).map(|(k, _)| *k).collect();
        let mut fx = self.refuse_held(hashes, BrokerReason::Person, now);
        fx.extend(self.standing(person, now));
        (fx, stored)
    }

    /// The account's name for an administrator's uid, found after the verb was answered: added to the marks that have
    /// none, and stored. A name that cannot be stored now is stored with the next write; nothing is decided by it.
    pub fn name_administrator(&mut self, uid: u32, name: &str, now: SystemTime) {
        if self.register.name_administrator(uid, name) {
            let _ = self.try_store(now);
        }
    }

    /// An administrator lifts a block; a connected pledge is told.
    /// Lifting permits: refused (with why) while the register cannot be written.
    pub fn unblock_person(&mut self, person: &str, now: SystemTime) -> Result<Vec<Effect>, StoreError> {
        self.permit(now, |r| r.unblock(person))?;
        Ok(self.standing(person, now).into_iter().collect())
    }

    /// An administrator blocks one key. In force at once, stored if it can be. What follows depends on the key:
    /// its person's connected pledge is told in a new standing, or closed if the key is the one it signed in with;
    /// the requests that wait under an agent key, or under any delegation of the person whose delegation key it is,
    /// are refused.
    pub fn block_key(&mut self, fingerprint: &str, by: Actor, now: SystemTime) -> (Vec<Effect>, Stored) {
        self.register.block_key(fingerprint, Mark::new(now, by));
        let stored = self.store_restriction(now);
        let mut fx = Vec::new();
        let owner = self.site.owner_of_key(fingerprint).map(str::to_owned);
        let hashes: Vec<_> = self
            .held
            .iter()
            .filter(|(_, h)| {
                h.answer.is_none()
                    && (h.agent.as_str() == fingerprint
                        || owner.as_deref().is_some_and(|o| o == h.person && self.delegation_key_blocked(o)))
            })
            .map(|(k, _)| *k)
            .collect();
        fx.extend(self.refuse_held(hashes, BrokerReason::Delegation, now));
        if let Some(owner) = owner {
            let signed_in_with = self
                .site
                .person(&owner)
                .and_then(|p| p.connection_key())
                .is_some_and(|k| k.fingerprint().as_str() == fingerprint);
            if signed_in_with {
                // "No request is passed to a pledge that signed in with it": the connection ends; what waits, waits.
                if let Some(link) = self.links.remove(&owner) {
                    fx.push(Effect::Pledge(link.conn, PledgeOut::Error(ErrorCode::Blocked)));
                    fx.push(Effect::Pledge(link.conn, PledgeOut::Close));
                }
            } else {
                fx.extend(self.standing(&owner, now));
            }
        }
        (fx, stored)
    }

    /// An administrator lifts a key's block: permitting, so refused while the register cannot be written.
    pub fn unblock_key(&mut self, fingerprint: &str, now: SystemTime) -> Result<Vec<Effect>, StoreError> {
        self.permit(now, |r| r.unblock_key(fingerprint))?;
        let owner = self.site.owner_of_key(fingerprint).map(str::to_owned);
        Ok(owner.and_then(|o| self.standing(&o, now).ok()).into_iter().collect())
    }

    /// An administrator withdraws a delegation: as the person's own withdrawal, and a connected pledge is told in a
    /// new standing, since `withdrawn` there changed.
    pub fn admin_withdraw(&mut self, delegation: &Fingerprint, by: Actor, now: SystemTime) -> (Vec<Effect>, Stored) {
        let Some(person) = self.register.person_of(delegation.as_str()).map(str::to_owned) else {
            return (Vec::new(), Stored::Yes);
        };
        self.register.withdraw(delegation.as_str(), Mark::new(now, by));
        let stored = self.store_restriction(now);
        let hashes: Vec<_> =
            self.held.iter().filter(|(_, h)| h.answer.is_none() && &h.agent == delegation).map(|(k, _)| *k).collect();
        let mut fx = self.refuse_held(hashes, BrokerReason::Delegation, now);
        fx.extend(self.standing(&person, now));
        (fx, stored)
    }

    /// What the register and the queue hold, and whether the broker is degraded.
    #[must_use]
    pub fn status(&self, now: SystemTime) -> Status {
        let (delegations, withdrawn) = self.register.counts();
        Status {
            degraded: self.degraded.as_ref().map(|d| d.why.code),
            pledges: self.links.len(),
            held: self.held.len(),
            delegations,
            withdrawn,
            blocked_persons: self.register.blocked_persons(),
            blocked_keys: self.register.blocked_keys(),
            services: self.services.listed(),
            keygen_unusable: self.crypto.keygen_usable().err(),
            administrators: self.administrators.clone(),
            broker_uid: p_ermit::peer::own_uid(),
            directory: self.site.directory().cloned(),
            directory_sets: self.site.mismatch().clone(),
            directory_problem: self.site.directory_problem().map(str::to_owned),
            directory_age: self.directory_age(now),
            broker_certificate: {
                let secs = u64::try_from(unix(now)).unwrap_or(0);
                let path = self.crypto.broker_certificate_file().display().to_string();
                match &self.broker_cert.result {
                    Ok(c) if c.valid_after <= secs && secs < c.valid_before => BrokerCertificateStatus {
                        path,
                        valid: true,
                        days_left: Some(i64::try_from((c.valid_before - secs) / 86_400).unwrap_or(i64::MAX)),
                        failure: None,
                    },
                    // valid when last checked, ended since
                    Ok(_) => BrokerCertificateStatus { path, valid: false, days_left: None, failure: Some("expired") },
                    Err(f) => BrokerCertificateStatus { path, valid: false, days_left: None, failure: Some(f.code()) },
                }
            },
            certificates: self.certs.as_ref().map(|s| CertificateStatus {
                carried: s.loaded.carried_count(now),
                not_carried: s.loaded.not_carried.len(),
                directory_refused: s.loaded.directory_refused.is_some(),
                uncovered: s.loaded.uncovered(&self.site, now),
            }),
            tls_crl: self.tls_crl.as_ref().map(|i| TlsCrlStatus {
                number: i.held().map(|l| l.number()),
                next_update: i.held().and_then(|l| l.next_update()).map(|t| t.to_string()),
            }),
        }
    }

    /// At the deadline the broker forgets the request: an unanswered one is answered `expired`, and an answer
    /// still held for an `ack` is dropped. A clearance that could not be signed is tried again.
    pub fn sweep(&mut self, now: SystemTime) -> Vec<Effect> {
        let due: Vec<_> = self.held.iter().filter(|(_, h)| now >= h.deadline).map(|(k, _)| *k).collect();
        let mut fx = Vec::new();
        for hash in due {
            if self.held.get(&hash).is_some_and(|h| h.answer.is_none()) {
                fx.extend(self.finish(hash, Outcome::Expired(By::Broker), "expired", now));
            }
            if let Some(h) = self.held.remove(&hash) {
                fx.extend(h.conn.map(|c| Effect::Service(c, ServiceOut::Close)));
            }
        }
        self.recheck_broker_certificate(now);
        fx.extend(self.reload_directory(now));
        fx.extend(self.track_readiness(now));
        let unsigned: Vec<_> = self.held.iter().filter_map(|(k, h)| Some((*k, h.unsigned.clone()?))).collect();
        for (hash, u) in unsigned {
            fx.extend(self.clear_held(hash, &u.approval, u.delivered_as, now));
        }
        fx.extend(self.reload_certificates(now));
        fx.extend(self.reload_tls_crl(now));
        // Forgetting a registration restricts: in force in memory, stored if it can be.
        if self.register.forget_ended(now) > 0 {
            let _ = self.store_restriction(now);
        } else if self.degraded.as_ref().is_some_and(|d| now >= d.last_try + RETRY_EVERY) {
            // Degraded: at least once a minute the whole write is tried again.
            let _ = self.try_store(now);
        }
        fx
    }

    /// How many requests are held (for tests and the status).
    #[must_use]
    pub fn held_count(&self) -> usize {
        self.held.len()
    }
}

struct HeldInfo {
    host: String,
    service: String,
    person: Option<String>,
    hash: DocumentHash,
}

impl HeldInfo {
    fn of(h: &Held, hash: DocumentHash) -> HeldInfo {
        HeldInfo { host: h.host.clone(), service: h.service.clone(), person: Some(h.person.clone()), hash }
    }
}

/// The end of a pledge's connection whose person may not sign in.
fn closed_for_signin(conn: ConnId) -> Vec<Effect> {
    vec![Effect::Pledge(conn, PledgeOut::Error(ErrorCode::Signin)), Effect::Pledge(conn, PledgeOut::Close)]
}

fn refused_to_service(conn: ConnId, hash: DocumentHash, reason: BrokerReason) -> Vec<Effect> {
    vec![
        Effect::Service(
            conn,
            ServiceOut::Answer(Answer { request: hash, outcome: Outcome::Refused(Refused::Broker(reason)) }),
        ),
        Effect::Service(conn, ServiceOut::Close),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::CryptoError;
    use crate::log::MemoryLog;
    use p_act::broker::ConnectionDocument;
    use p_act::rating::{Damage, Disruption, Exposure, Rating};
    use p_act::sign::{PublicKey, SignError};
    use p_act::{Call, CallContent, CallId, Request, ServiceId};

    const SIG: &str = "-----BEGIN SSH SIGNATURE-----\nU1NIU0lH\n-----END SSH SIGNATURE-----\n";
    const AGENT_A: &str = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    const AGENT_B: &str = "SHA256:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
    const NOW: i64 = 1_800_000_000;
    const NONCE1: [u8; 32] = [1; 32];
    const NONCE2: [u8; 32] = [2; 32];

    fn now(plus: i64) -> SystemTime {
        at(NOW + plus)
    }

    /// Signatures that always succeed: the rules of `core` are tested here, the signatures in `tests/`.
    fn admin() -> Actor {
        Actor::Administrator { uid: 0, account: None }
    }

    #[derive(Default)]
    struct Fake {
        keygen: Option<String>,
    }

    impl Crypto for Fake {
        fn verify_request(&self, _: &Request, _: &str, _: &PublicKey) -> Result<(), CryptoError> {
            Ok(())
        }
        fn verify_call(&self, _: &Call, _: &str, _: &PublicKey) -> Result<Agent, CryptoError> {
            Err(CryptoError::Sign(SignError::MalformedSignature))
        }
        fn verify_service_entry(
            &self,
            _: &ServiceEntry,
            _: p_act::HostTrust<'_>,
            _: Timestamp,
        ) -> Result<(), p_act::EntryFault> {
            Err(p_act::EntryFault::Signature(SignError::MalformedSignature))
        }
        fn verify_connection(&self, _: &ConnectionDocument, _: &str, _: &PublicKey) -> Result<(), CryptoError> {
            Ok(())
        }
        fn check_agent_certificate(&self, _: &str, _: &PublicKey) -> Result<Agent, CryptoError> {
            Err(CryptoError::Sign(SignError::MalformedSignature))
        }
        fn check_approval_certificate(
            &self,
            _: &str,
            _: &PublicKey,
        ) -> Result<p_act::sign::ApprovalCertificate, CryptoError> {
            Err(CryptoError::Sign(SignError::MalformedSignature))
        }
        fn check_broker_certificate(
            &self,
            _: &PublicKey,
            _: SystemTime,
        ) -> Result<BrokerCertificate, BrokerCertificateFailure> {
            Ok(BrokerCertificate { valid_after: 0, valid_before: u64::MAX })
        }
        fn keygen_usable(&self) -> Result<(), String> {
            self.keygen.clone().map_or(Ok(()), Err)
        }
        fn broker_certificate_file(&self) -> std::path::PathBuf {
            std::path::PathBuf::from("/fake/broker-cert.pub")
        }
        fn sign_clearance(&self, _: &Clearance) -> Result<String, CryptoError> {
            Ok(SIG.to_owned())
        }
        fn sign_standing(&self, _: &Standing) -> Result<String, CryptoError> {
            Ok(SIG.to_owned())
        }
    }

    /// A public key line for an Ed25519 key of 32 bytes all `n`: valid in shape, and different for each `n`.
    fn key_line(n: u8) -> String {
        let mut blob = Vec::new();
        blob.extend(11u32.to_be_bytes());
        blob.extend(b"ssh-ed25519");
        blob.extend(32u32.to_be_bytes());
        blob.extend([n; 32]);
        format!("ssh-ed25519 {}", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, blob))
    }

    fn site() -> Arc<Site> {
        let json = site_json();
        let directory = r#"{"v":1,"source":"model","as_of":"2026-11-19T10:00:00Z","active":["jan","eva"],"members":{"ops":["eva","jan"]}}"#;
        Arc::new(Site::from_texts(&json, directory, std::time::SystemTime::now()).unwrap())
    }

    fn site_json() -> String {
        // `off` is in the site file and not active, so it is not enabled; `jan` has keys 1 to 4, `eva` 9 to 12 and
        // `off` 17 to 20.
        let person = |name: &str, first: u8| {
            let row = |n: u8| format!(r#"{{"key":"{}"}}"#, key_line(first + n));
            format!(
                r#"{{"name":"{name}","keys":{{"confirmed":{},"automatic":{},"delegation":{},"connection":{}}}}}"#,
                row(0),
                row(1),
                row(2),
                row(3)
            )
        };
        format!(
            r#"{{"v":1,"persons":[{},{},{}],"hosts":[{{"name":"a.example","key":"{}"}}],"groups":["ops"]}}"#,
            person("jan", 1),
            person("off", 17),
            person("eva", 9),
            key_line(30)
        )
    }

    struct Fixture {
        core: Core,
        log: MemoryLog,
    }

    fn fixture(max_waiting: usize) -> Fixture {
        let log = MemoryLog::default();
        let mut register = Register::default();
        let until = now(8 * 3600);
        for (fp, person) in [(AGENT_A, "jan"), (AGENT_B, "jan")] {
            register.register(fp, person, until, Registration::default());
        }
        register.register("SHA256:CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC", "off", until, Registration::default());
        register.register("SHA256:DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD", "eva", until, Registration::default());
        let core = Core::new(
            site(),
            Settings { waiting_per_agent: max_waiting, ..Settings::default() },
            register,
            None,
            Arc::new(Fake::default()),
            Box::new(log.clone()),
            Trust { site_ca: PublicKey::parse(&key_line(40)).unwrap(), now: now(0) },
        );
        Fixture { core, log }
    }

    fn agent(person: &str, fp: &str) -> Agent {
        Agent {
            person: person.to_owned(),
            groups: vec!["ops".to_owned()],
            key_id: "agent".to_owned(),
            delegation: fp.parse().unwrap(),
            valid_after: 0,
            valid_before: u64::MAX / 2,
        }
    }

    /// A vetted request under `fp`, for the person the agent names, with call id number `n`, due `due` seconds from NOW.
    fn vetted(person: &str, fp: &str, n: u32, due: i64) -> Vetted {
        let content = CallContent {
            id: CallId::parse(&format!("3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f{n:04x}")).unwrap(),
            deadline: Timestamp::from_unix(NOW + due).unwrap(),
            service: ServiceId { host: "a.example".into(), name: "probe".into() },
            action: "rt procs".into(),
            params: vec![format!("pid={n}")],
            claim: Some("a claim".into()),
        };
        let call = Call::compose(&content).unwrap();
        let rating = Rating::new(Exposure::Internal, Damage::None, Disruption::None);
        let request = Request::compose(&call, SIG, rating, false).unwrap();
        Vetted { submit: Submit::new(request, SIG).unwrap(), agent: agent(person, fp) }
    }

    const SVC: ConnId = ConnId(1);
    const PLEDGE: ConnId = ConnId(2);

    fn to_service(fx: &[Effect], conn: ConnId) -> Vec<ServiceOut> {
        fx.iter()
            .filter_map(|e| if let Effect::Service(c, o) = e { (*c == conn).then(|| o.clone()) } else { None })
            .collect()
    }

    fn to_pledge(fx: &[Effect], conn: ConnId) -> Vec<PledgeOut> {
        fx.iter()
            .filter_map(|e| if let Effect::Pledge(c, o) = e { (*c == conn).then(|| o.clone()) } else { None })
            .collect()
    }

    fn refusal_of(fx: &[Effect]) -> Option<BrokerReason> {
        to_service(fx, SVC).into_iter().find_map(|o| match o {
            ServiceOut::Answer(Answer { outcome: Outcome::Refused(Refused::Broker(r)), .. }) => Some(r),
            _ => None,
        })
    }

    fn submits(fx: &[Effect], conn: ConnId) -> Vec<DocumentHash> {
        to_pledge(fx, conn)
            .into_iter()
            .filter_map(|o| if let PledgeOut::Submit(s) = o { Some(s.hash()) } else { None })
            .collect()
    }

    fn sign_in(core: &mut Core, person: &str, conn: ConnId) -> Vec<Effect> {
        core.pledge_signed_in(person, conn, &NONCE1, now(0))
    }

    fn answer(hash: DocumentHash, outcome: Outcome) -> Answer {
        Answer { request: hash, outcome }
    }

    fn approved() -> Outcome {
        Outcome::Approved(Approved::new(SIG, None).unwrap())
    }

    #[test]
    fn a_delegation_may_name_only_groups_the_person_is_in() {
        let mut f = fixture(5);
        // jan is in `ops` and in no other group; `ghost` is no group of the site file
        for (n, groups, entitled) in
            [(1, vec!["ops"], true), (2, vec!["ops", "ghost"], false), (3, vec!["ghost"], false)]
        {
            let mut v = vetted("jan", AGENT_A, n, 120);
            v.agent.groups = groups.into_iter().map(str::to_owned).collect();
            let fx = f.core.submit(SVC, v, now(0));
            let expected = (!entitled).then_some(BrokerReason::NotEntitled);
            assert_eq!(refusal_of(&fx), expected, "request {n}");
        }
    }

    #[test]
    fn a_request_for_a_pledge_that_is_not_connected_waits_and_is_delivered_at_sign_in() {
        let mut f = fixture(5);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        assert!(f.core.submit(SVC, v, now(0)).is_empty());
        let fx = sign_in(&mut f.core, "jan", PLEDGE);
        let kinds: Vec<&str> = to_pledge(&fx, PLEDGE)
            .iter()
            .map(|o| match o {
                PledgeOut::Ready => "ready",
                PledgeOut::Notice { .. } => "notice",
                PledgeOut::Submit(_) => "submit",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["ready", "notice", "submit"], "ready, then the standing, then what waited");
        assert_eq!(submits(&fx, PLEDGE), [hash]);
    }

    #[test]
    fn requests_that_waited_come_in_the_order_they_arrived_and_not_past_their_deadline() {
        let mut f = fixture(5);
        let (a, b, c) = (vetted("jan", AGENT_A, 1, 120), vetted("jan", AGENT_B, 2, 10), vetted("jan", AGENT_A, 3, 120));
        let (ha, hc) = (a.submit.hash(), c.submit.hash());
        for v in [a, b, c] {
            f.core.submit(SVC, v, now(0));
        }
        let fx = f.core.pledge_signed_in("jan", PLEDGE, &NONCE1, now(30));
        assert_eq!(submits(&fx, PLEDGE), [ha, hc]);
    }

    #[test]
    fn a_connected_pledge_is_sent_the_request_at_once() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        assert_eq!(submits(&f.core.submit(SVC, v, now(0)), PLEDGE), [hash]);
    }

    #[test]
    fn the_first_failing_check_is_the_answer_and_names_its_reason() {
        let mut f = fixture(5);
        let cases = [
            (vetted("jan", "SHA256:ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ", 1, 120), BrokerReason::Delegation),
            (vetted("eva", AGENT_A, 2, 120), BrokerReason::Delegation), // the delegation is jan's, the certificate says eva
            (vetted("off", "SHA256:CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC", 3, 120), BrokerReason::Person),
        ];
        for (v, reason) in cases {
            assert_eq!(refusal_of(&f.core.submit(SVC, v, now(0))), Some(reason));
        }
        f.core.block_person("eva", admin(), now(0));
        let v = vetted("eva", "SHA256:DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD", 4, 120);
        assert_eq!(refusal_of(&f.core.submit(SVC, v, now(0))), Some(BrokerReason::Person));
        assert_eq!(f.core.held_count(), 0);
    }

    #[test]
    fn no_clearance_is_given_for_a_person_not_active_at_the_moment_of_the_approval() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        f.core.submit(SVC, v, now(0));
        // a view without jan arrives while the approval is on its way
        let directory = r#"{"v":1,"source":"model","as_of":"2026-11-19T10:00:00Z","active":["eva"],"members":{}}"#;
        f.core.site = Arc::new(Site::from_texts(&site_json(), directory, std::time::SystemTime::now()).unwrap());
        let fx = f.core.pledge_answer("jan", answer(hash, approved()), now(1));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::Person));
        assert_eq!(f.log.entries().last().map(|e| e.result.clone()).as_deref(), Some("refused:person"));
    }

    #[test]
    fn without_a_valid_directory_a_request_is_refused_directory_stale_and_blocks_still_work() {
        let mut f = fixture(5);
        // the view of a broker that started without a valid directory.json: nobody is active
        f.core.site = Arc::new(Site::combine(&crate::site::SiteBase::from_text(&site_json()).unwrap(), None));
        assert_eq!(BrokerReason::DirectoryStale.wire(), "directory-stale");
        let fx = f.core.submit(SVC, vetted("jan", AGENT_A, 1, 120), now(0));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::DirectoryStale));
        assert_eq!(f.core.held_count(), 0);
        assert_eq!(f.log.entries().last().map(|e| e.result.clone()).as_deref(), Some("refused:directory-stale"));
        // a delegation that is not valid is still told why it is not (the stronger refusals come first)
        let fx =
            f.core.submit(SVC, vetted("jan", "SHA256:ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ", 2, 120), now(0));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::Delegation));
        // blocks and withdrawals work
        let (_, stored) = f.core.block_person("jan", admin(), now(1));
        assert_eq!(stored, Stored::Yes);
        assert!(f.core.is_blocked("jan"));
    }

    #[test]
    fn with_no_directory_a_pledge_is_let_in_without_a_standing_and_a_withdrawal_is_stored() {
        let mut f = fixture(5);
        f.core.site = Arc::new(Site::combine(&crate::site::SiteBase::from_text(&site_json()).unwrap(), None));
        let nonce: Secret32 = [7; 32];
        let fx = f.core.pledge_signed_in("jan", PLEDGE, &nonce, now(0));
        assert!(matches!(fx[0], Effect::Pledge(_, PledgeOut::Ready)));
        assert!(
            matches!(fx[1], Effect::Pledge(_, PledgeOut::NotReady(NotReadyReason::Directory))),
            "no standing, and the reason"
        );
        assert_eq!(fx.len(), 2);
        // only what restricts is served: a withdrawal is taken and in force
        let fx = f.core.withdraw("jan", PLEDGE, &AGENT_A.parse().unwrap(), now(1));
        assert!(fx.iter().any(|e| matches!(e, Effect::Pledge(_, PledgeOut::Withdrawn(_, true)))));
        assert_eq!(f.core.register.person_for(AGENT_A, now(2)), Err(Stopped::Withdrawn));
    }

    #[test]
    fn while_not_ready_a_new_request_is_refused_with_the_states_code_and_not_held_and_a_held_one_stays() {
        let mut f = fixture(5);
        f.core.submit(SVC, vetted("jan", AGENT_A, 1, 120), now(0));
        assert_eq!(f.core.held_count(), 1);
        // the directory goes: a new request is `directory-stale`, not held; the held one stays held to its deadline
        f.core.site = Arc::new(Site::combine(&crate::site::SiteBase::from_text(&site_json()).unwrap(), None));
        let fx = f.core.submit(SVC, vetted("jan", AGENT_B, 2, 120), now(1));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::DirectoryStale));
        assert_eq!(f.core.held_count(), 1);
        // an approval that comes back for the held one is refused with the same code, and logged `approval-lost:<code>`
        let hash = *f.core.held.keys().next().unwrap();
        let approved =
            Approved::new("-----BEGIN SSH SIGNATURE-----\nU1NIU0lH\n-----END SSH SIGNATURE-----\n", None).unwrap();
        let fx = f.core.pledge_answer("jan", Answer { request: hash, outcome: Outcome::Approved(approved) }, now(2));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::DirectoryStale));
        assert_eq!(f.log.entries().last().map(|e| e.result.clone()).as_deref(), Some("approval-lost:directory-stale"));
    }

    #[test]
    fn the_code_toward_a_service_is_not_ready_for_the_certificate_and_for_both() {
        assert_eq!(reason_for_service(NotReadyReason::Certificate), BrokerReason::NotReady);
        assert_eq!(reason_for_service(NotReadyReason::Directory), BrokerReason::DirectoryStale);
    }

    #[test]
    fn an_ended_or_withdrawn_delegation_is_refused_as_a_delegation() {
        let mut f = fixture(5);
        // nine hours on, the request is still within its own deadline: it is the delegation that has ended
        let v = vetted("jan", AGENT_A, 1, 9 * 3600 + 120);
        assert_eq!(refusal_of(&f.core.submit(SVC, v, now(9 * 3600))), Some(BrokerReason::Delegation));
        let fp: Fingerprint = AGENT_B.parse().unwrap();
        f.core.withdraw("jan", PLEDGE, &fp, now(0));
        let v = vetted("jan", AGENT_B, 2, 120);
        assert_eq!(refusal_of(&f.core.submit(SVC, v, now(0))), Some(BrokerReason::Delegation));
    }

    #[test]
    fn an_approval_that_comes_back_after_the_delegations_end_is_refused_as_a_delegation() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        // held a minute before the delegation's end, with a deadline well after it
        let v = vetted("jan", AGENT_A, 1, 8 * 3600 + 300);
        let hash = v.submit.hash();
        assert_eq!(refusal_of(&f.core.submit(SVC, v, now(8 * 3600 - 60))), None);
        let fx = f.core.pledge_answer("jan", answer(hash, approved()), now(8 * 3600 + 10));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::Delegation));
    }

    #[test]
    fn per_agent_the_limit_is_the_setting_and_a_resubmission_does_not_count_twice() {
        let mut f = fixture(2);
        let (a, b, c) =
            (vetted("jan", AGENT_A, 1, 120), vetted("jan", AGENT_A, 2, 120), vetted("jan", AGENT_A, 3, 120));
        assert!(f.core.submit(SVC, a.clone(), now(0)).is_empty());
        assert!(f.core.submit(SVC, b, now(0)).is_empty());
        assert_eq!(refusal_of(&f.core.submit(SVC, c, now(0))), Some(BrokerReason::TooManyWaiting));
        // the same bytes again: attached, not refused
        assert_eq!(refusal_of(&f.core.submit(ConnId(9), a, now(1))), None);
        // another agent of the same person has its own count
        assert!(f.core.submit(SVC, vetted("jan", AGENT_B, 4, 120), now(0)).is_empty());
    }

    #[test]
    fn a_request_whose_deadline_passed_while_it_was_being_checked_is_answered_at_once_and_not_held() {
        let mut f = fixture(5);
        let v = vetted("jan", AGENT_A, 1, 60);
        // `vet` ran at NOW and took a while: the core sees the request when its deadline has come
        let fx = f.core.submit(SVC, v, now(60));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::Deadline));
        assert_eq!(f.core.held_count(), 0);
        assert_eq!(f.log.entries()[0].result, "refused:deadline");
        // a second before it, the request is held
        assert!(f.core.submit(SVC, vetted("jan", AGENT_A, 2, 60), now(59)).is_empty());
        assert_eq!(f.core.held_count(), 1);
    }

    #[test]
    fn status_says_when_ssh_keygen_cannot_be_used_and_it_is_one_more_line_of_condition_7() {
        let log = MemoryLog::default();
        let core = Core::new(
            site(),
            Settings::default(),
            Register::default(),
            None,
            Arc::new(Fake { keygen: Some("/usr/bin/ssh-keygen does not exist".to_owned()) }),
            Box::new(log),
            Trust { site_ca: PublicKey::parse(&key_line(40)).unwrap(), now: now(0) },
        );
        let status = core.status(now(0));
        assert_eq!(status.keygen_unusable.as_deref(), Some("/usr/bin/ssh-keygen does not exist"));
        let conditions = crate::admin::conditions(&status);
        assert_eq!(conditions.len(), 1, "the certificate is fine by this double: {conditions:?}");
        assert_eq!((conditions[0].code, conditions[0].name), (7, "ssh-keygen-unusable"));
        // with a usable one there is none
        assert_eq!(fixture(5).core.status(now(0)).keygen_unusable, None);
    }

    #[test]
    fn the_audit_log_gets_one_line_when_the_two_files_disagree_and_none_when_they_agree() {
        let make = |directory: &str| {
            let log = MemoryLog::default();
            let site = {
                let row = |n: u8| format!(r#"{{"key":"{}"}}"#, key_line(n));
                let json = format!(
                    r#"{{"v":1,"persons":[{{"name":"jan","keys":{{"confirmed":{},"automatic":{},"delegation":{},"connection":{}}}}}],"hosts":[],"groups":["ops","new"]}}"#,
                    row(1),
                    row(2),
                    row(3),
                    row(4)
                );
                Arc::new(Site::from_texts(&json, directory, std::time::SystemTime::now()).unwrap())
            };
            let core = Core::new(
                site,
                Settings::default(),
                Register::default(),
                None,
                Arc::new(Fake::default()),
                Box::new(log.clone()),
                Trust { site_ca: PublicKey::parse(&key_line(40)).unwrap(), now: now(0) },
            );
            (core, log)
        };
        let (core, log) = make(
            r#"{"v":1,"source":"model","as_of":"2026-11-19T10:00:00Z","active":["jan","x"],"members":{"ops":["jan"],"old":[]}}"#,
        );
        let entries = log.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].result, "directory-sets:names=1,groups=1,empty=1");
        assert_eq!(core.status(now(0)).directory_sets.groups_without_members, ["new"]);
        let (_, quiet) = make(
            r#"{"v":1,"source":"model","as_of":"2026-11-19T10:00:00Z","active":["jan"],"members":{"ops":["jan"],"new":[]}}"#,
        );
        assert!(quiet.entries().is_empty());
    }

    #[test]
    fn the_default_limit_is_five() {
        assert_eq!(Settings::default().waiting_per_agent, 5);
    }

    #[test]
    fn an_approval_comes_back_with_the_clearance_and_is_held_until_the_ack() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        f.core.submit(SVC, v, now(0));
        let fx = f.core.pledge_answer("jan", answer(hash, approved()), now(5));
        let outs = to_service(&fx, SVC);
        let [ServiceOut::Answer(a)] = outs.as_slice() else { panic!("one answer") };
        let Outcome::Approved(ap) = &a.outcome else { panic!("approved") };
        let c = ap.clearance.as_ref().expect("the broker adds the clearance");
        assert_eq!(c.clearance.request(), hash);
        assert_eq!(c.clearance.at().unix(), NOW + 5, "at is when the approval came back");
        assert_eq!(f.core.held_count(), 1, "held in memory until the ack");
        // the connection is lost and the same bytes come again: the answer is there
        f.core.service_gone(SVC);
        let again = vetted("jan", AGENT_A, 1, 120);
        let fx = f.core.submit(ConnId(7), again, now(6));
        assert!(matches!(to_service(&fx, ConnId(7)).as_slice(), [ServiceOut::Answer(_)]));
        f.core.ack(ConnId(7), hash, now(7));
        assert_eq!(f.core.held_count(), 0);
    }

    /// A request held with an approval that came back while no service connection held it; the connection is gone.
    fn held_with_approval() -> (Fixture, DocumentHash) {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let v = vetted("jan", AGENT_A, 1, 400);
        let hash = v.submit.hash();
        f.core.submit(SVC, v, now(0));
        f.core.service_gone(SVC);
        let fx = f.core.pledge_answer("jan", answer(hash, approved()), now(5));
        assert!(to_service(&fx, SVC).is_empty(), "nobody holds the request: the answer is held");
        (f, hash)
    }

    fn redelivered(f: &mut Fixture, conn: u64, at: i64) -> Option<Answer> {
        let fx = f.core.submit(ConnId(conn), vetted("jan", AGENT_A, 1, 400), now(at));
        match to_service(&fx, ConnId(conn)).as_slice() {
            [ServiceOut::Answer(a)] => Some(a.clone()),
            _ => None,
        }
    }

    #[test]
    fn a_held_approval_is_given_a_new_clearance_with_at_now_on_every_resubmission() {
        let (mut f, hash) = held_with_approval();
        // 90 s later (the silence a dead connection is noticed after): the approval is the same bytes, the clearance is new
        let a = redelivered(&mut f, 7, 90).expect("an answer");
        let Outcome::Approved(ap) = &a.outcome else { panic!("approved: {a:?}") };
        let c = ap.clearance.as_ref().expect("a clearance");
        assert_eq!((c.clearance.request(), c.clearance.at().unix()), (hash, NOW + 90), "at is the delivery's");
        assert_eq!(ap.approval(), SIG);
        // a resubmission within the 60 s of that one gets a new clearance as well: one rule, no age test on the old one
        let b = redelivered(&mut f, 8, 95).expect("an answer");
        let Outcome::Approved(ap) = &b.outcome else { panic!("approved") };
        assert_eq!(ap.clearance.as_ref().unwrap().clearance.at().unix(), NOW + 95);
        assert!(f.log.entries().iter().all(|e| !e.result.starts_with("approval-lost")), "nothing was lost");
    }

    #[test]
    fn a_person_blocked_in_between_is_refused_person_on_the_resubmission_and_it_is_logged() {
        let (mut f, _) = held_with_approval();
        f.core.block_person("jan", admin(), now(10));
        let a = redelivered(&mut f, 7, 90).expect("an answer");
        assert_eq!(a.outcome, Outcome::Refused(Refused::Broker(BrokerReason::Person)));
        assert_eq!(f.log.entries().last().map(|e| e.result.clone()).as_deref(), Some("approval-lost:person"));
        // held in place of the approval: the next resubmission is told the same
        let again = redelivered(&mut f, 8, 91).expect("an answer");
        assert_eq!(again.outcome, Outcome::Refused(Refused::Broker(BrokerReason::Person)));
    }

    #[test]
    fn a_broker_that_is_not_ready_in_between_follows_the_not_ready_rule_on_the_resubmission() {
        let (mut f, _) = held_with_approval();
        f.core.site = Arc::new(Site::combine(&crate::site::SiteBase::from_text(&site_json()).unwrap(), None));
        let a = redelivered(&mut f, 7, 90).expect("an answer");
        assert_eq!(a.outcome, Outcome::Refused(Refused::Broker(BrokerReason::DirectoryStale)));
        assert_eq!(f.log.entries().last().map(|e| e.result.clone()).as_deref(), Some("approval-lost:directory-stale"));
    }

    #[test]
    fn a_delegation_withdrawn_in_between_is_refused_delegation_on_the_resubmission() {
        let (mut f, _) = held_with_approval();
        f.core.withdraw("jan", PLEDGE, &AGENT_A.parse().unwrap(), now(10));
        let a = redelivered(&mut f, 7, 90).expect("an answer");
        assert_eq!(a.outcome, Outcome::Refused(Refused::Broker(BrokerReason::Delegation)));
    }

    #[test]
    fn the_log_says_approval_returned_never_approved_and_has_no_parameters() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        f.core.submit(SVC, v, now(0));
        f.core.pledge_answer("jan", answer(hash, approved()), now(5));
        let entries = f.log.entries();
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(
            (e.result.as_str(), e.person.as_deref(), e.host.as_str(), e.service.as_str()),
            ("approval-returned", Some("jan"), "a.example", "probe")
        );
        let shown = format!("{e:?}");
        assert!(!shown.contains("approved") && !shown.contains("pid=") && !shown.contains("a claim"), "{shown}");
    }

    #[test]
    fn an_approval_after_the_deadline_is_dropped_and_the_answer_is_expired() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        f.core.submit(SVC, v, now(0));
        let fx = f.core.pledge_answer("jan", answer(hash, approved()), now(120));
        assert!(matches!(
            to_service(&fx, SVC).as_slice(),
            [ServiceOut::Answer(Answer { outcome: Outcome::Expired(By::Broker), .. })]
        ));
    }

    #[test]
    fn a_decline_and_a_refusal_go_back_as_they_are_and_an_unknown_reason_stays_unknown() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let mut outcomes = Vec::new();
        for (n, outcome) in [
            (1, Outcome::Declined),
            (2, Outcome::Refused(Refused::Pledge(PledgeReason::Ceiling))),
            (3, Outcome::Refused(Refused::Pledge(PledgeReason::Unknown))),
            // a broker's reason in pledge's mouth is no reason of pledge's
            (4, Outcome::Refused(Refused::Broker(BrokerReason::NotEntitled))),
        ] {
            let v = vetted("jan", AGENT_A, n, 120);
            let hash = v.submit.hash();
            f.core.submit(SVC, v, now(0));
            let fx = f.core.pledge_answer("jan", answer(hash, outcome), now(1));
            let outs = to_service(&fx, SVC);
            let [ServiceOut::Answer(a)] = outs.as_slice() else { panic!("one answer") };
            outcomes.push(a.outcome.clone());
            f.core.ack(SVC, hash, now(2));
        }
        assert_eq!(
            outcomes,
            [
                Outcome::Declined,
                Outcome::Refused(Refused::Pledge(PledgeReason::Ceiling)),
                Outcome::Refused(Refused::Pledge(PledgeReason::Unknown)),
                Outcome::Refused(Refused::Pledge(PledgeReason::Unknown)),
            ]
        );
    }

    #[test]
    fn an_answer_for_a_request_the_broker_does_not_hold_for_that_person_is_ignored() {
        let mut f = fixture(5);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        f.core.submit(SVC, v, now(0));
        assert!(f.core.pledge_answer("eva", answer(hash, approved()), now(1)).is_empty(), "another person's pledge");
        let unknown = vetted("jan", AGENT_A, 2, 120).submit.hash();
        assert!(f.core.pledge_answer("jan", answer(unknown, approved()), now(1)).is_empty(), "not held");
        assert!(f.core.pledge_answer("jan", answer(hash, Outcome::Unknown), now(1)).is_empty(), "no result known");
        let log: Vec<_> = f.log.entries().into_iter().map(|e| (e.result, e.host, e.person)).collect();
        assert_eq!(
            log,
            [
                ("ignored:answer".to_owned(), "-".to_owned(), Some("eva".to_owned())),
                ("ignored:answer".to_owned(), "-".to_owned(), Some("jan".to_owned())),
                ("ignored:answer".to_owned(), "-".to_owned(), Some("jan".to_owned())),
            ],
            "the hash and the time, no names of host or service"
        );
    }

    #[test]
    fn an_answer_is_given_once() {
        let mut f = fixture(5);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        f.core.submit(SVC, v, now(0));
        assert_eq!(to_service(&f.core.pledge_answer("jan", answer(hash, Outcome::Declined), now(1)), SVC).len(), 1);
        assert!(f.core.pledge_answer("jan", answer(hash, approved()), now(2)).is_empty());
    }

    #[test]
    fn a_cancel_removes_the_request_and_is_passed_on_to_the_pledge() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        f.core.submit(SVC, v, now(0));
        assert!(f.core.cancel(ConnId(9), hash, now(1)).is_empty(), "only the connection that holds it");
        let fx = f.core.cancel(SVC, hash, now(1));
        assert!(matches!(to_pledge(&fx, PLEDGE).as_slice(), [PledgeOut::Cancel(h)] if *h == hash));
        assert_eq!(f.core.held_count(), 0);
        let log: Vec<_> = f.log.entries().into_iter().map(|e| e.result).collect();
        assert_eq!(log, ["ignored:cancel", "cancelled"]);
        // the same bytes again are a new request
        let fx = f.core.submit(SVC, vetted("jan", AGENT_A, 1, 120), now(2));
        assert_eq!(submits(&fx, PLEDGE), [hash]);
    }

    #[test]
    fn a_service_connection_that_ends_does_not_cancel() {
        let mut f = fixture(5);
        let v = vetted("jan", AGENT_A, 1, 120);
        f.core.submit(SVC, v, now(0));
        f.core.service_gone(SVC);
        assert_eq!(f.core.held_count(), 1);
        // resubmitting takes the old connection's place and does not reach the pledge twice
        sign_in(&mut f.core, "jan", PLEDGE);
        let fx = f.core.submit(ConnId(5), vetted("jan", AGENT_A, 1, 120), now(1));
        assert!(submits(&fx, PLEDGE).is_empty());
    }

    #[test]
    fn a_resubmission_on_a_new_connection_supersedes_the_old_one() {
        let mut f = fixture(5);
        f.core.submit(SVC, vetted("jan", AGENT_A, 1, 120), now(0));
        let fx = f.core.submit(ConnId(5), vetted("jan", AGENT_A, 1, 120), now(1));
        assert!(matches!(
            to_service(&fx, SVC).as_slice(),
            [ServiceOut::Error(ErrorCode::Superseded), ServiceOut::Close]
        ));
    }

    #[test]
    fn at_the_deadline_an_unanswered_request_is_expired_and_forgotten_and_an_answer_is_dropped() {
        let mut f = fixture(5);
        f.core.submit(SVC, vetted("jan", AGENT_A, 1, 60), now(0));
        f.core.submit(ConnId(3), vetted("jan", AGENT_B, 2, 60), now(0));
        let h2 = vetted("jan", AGENT_B, 2, 60).submit.hash();
        f.core.pledge_answer("jan", answer(h2, Outcome::Declined), now(1));
        assert!(f.core.sweep(now(59)).is_empty());
        let fx = f.core.sweep(now(60));
        assert!(matches!(
            to_service(&fx, SVC).as_slice(),
            [ServiceOut::Answer(Answer { outcome: Outcome::Expired(By::Broker), .. }), ServiceOut::Close]
        ));
        assert!(matches!(to_service(&fx, ConnId(3)).as_slice(), [ServiceOut::Close]));
        assert_eq!(f.core.held_count(), 0);
        let results: Vec<_> = f.log.entries().into_iter().map(|e| e.result).collect();
        assert_eq!(results, ["declined", "expired"]);
    }

    #[test]
    fn a_second_sign_in_of_a_person_supersedes_the_first_and_the_counter_starts_again() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let fx = f.core.pledge_signed_in("jan", ConnId(8), &NONCE2, now(1));
        assert!(matches!(
            to_pledge(&fx, PLEDGE).as_slice(),
            [PledgeOut::Error(ErrorCode::Superseded), PledgeOut::Close]
        ));
        let standing = notice_json(&to_pledge(&fx, ConnId(8)));
        let expected = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, NONCE2);
        assert_eq!((standing["nonce"].as_str(), standing["n"].as_u64()), (Some(expected.as_str()), Some(0)));
    }

    fn notice_json(outs: &[PledgeOut]) -> serde_json::Value {
        let doc = outs
            .iter()
            .find_map(|o| if let PledgeOut::Notice { doc, .. } = o { Some(doc.clone()) } else { None })
            .unwrap();
        serde_json::from_slice(&doc).unwrap()
    }

    #[test]
    fn blocking_a_person_refuses_what_waits_and_sends_a_new_standing_with_a_higher_counter() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        let v = vetted("jan", AGENT_A, 1, 120);
        let hash = v.submit.hash();
        f.core.submit(SVC, v, now(0));
        let (fx, stored) = f.core.block_person("jan", admin(), now(1));
        assert_eq!(stored, Stored::Yes);
        assert_eq!(refusal_of(&fx), Some(BrokerReason::Person));
        let pledge = to_pledge(&fx, PLEDGE);
        assert!(matches!(pledge[0], PledgeOut::Cancel(h) if h == hash));
        let standing = notice_json(&pledge);
        assert_eq!(
            (standing["blocked"].as_bool(), standing["n"].as_u64(), standing["to"].as_str()),
            (Some(true), Some(1), Some("jan"))
        );
        let fx = f.core.unblock_person("jan", now(2)).unwrap();
        let standing = notice_json(&to_pledge(&fx, PLEDGE));
        assert_eq!((standing["blocked"].as_bool(), standing["n"].as_u64()), (Some(false), Some(2)));
        assert_eq!(f.core.held_count(), 1, "the refused request is held as an answer until its ack");
    }

    #[test]
    fn the_standing_names_withdrawn_delegations_and_carries_groups_but_no_keys_of_others() {
        let mut f = fixture(5);
        let fp: Fingerprint = AGENT_B.parse().unwrap();
        f.core.withdraw("jan", PLEDGE, &fp, now(0));
        f.core.withdraw("eva", PLEDGE, &AGENT_A.parse().unwrap(), now(0)); // not eva's: nothing happens
        let fx = sign_in(&mut f.core, "jan", PLEDGE);
        let standing = notice_json(&to_pledge(&fx, PLEDGE));
        assert_eq!(standing["withdrawn"], serde_json::json!([AGENT_B]));
        assert_eq!(standing["groups"], serde_json::json!(["ops"]));
        assert_eq!(standing["blocked"], serde_json::json!(false));
    }

    #[test]
    fn withdrawing_refuses_the_requests_waiting_under_the_delegation() {
        let mut f = fixture(5);
        f.core.submit(SVC, vetted("jan", AGENT_A, 1, 120), now(0));
        f.core.submit(ConnId(3), vetted("jan", AGENT_B, 2, 120), now(0));
        let fx = f.core.withdraw("jan", PLEDGE, &AGENT_A.parse().unwrap(), now(1));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::Delegation));
        assert!(to_service(&fx, ConnId(3)).is_empty());
    }

    #[test]
    fn an_unparsed_submit_is_refused_for_the_hash_of_its_bytes_and_logged_without_names() {
        let mut f = fixture(5);
        let hash = DocumentHash::of(b"garbage");
        let fx = f.core.refuse_unparsed(SVC, hash, now(0));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::BadRequest));
        let e = &f.log.entries()[0];
        assert_eq!((e.host.as_str(), e.service.as_str(), e.result.as_str()), ("-", "-", "refused:bad-request"));
    }

    #[test]
    fn a_failed_write_has_a_code_from_a_closed_list_and_the_text_stays_with_the_broker() {
        let code = |e: std::io::Error| StoreError::of(&e).code;
        assert_eq!(code(std::io::Error::from_raw_os_error(30)), "read-only");
        assert_eq!(code(std::io::Error::from(std::io::ErrorKind::PermissionDenied)), "permission-denied");
        assert_eq!(code(std::io::Error::from(std::io::ErrorKind::StorageFull)), "no-space");
        assert_eq!(code(std::io::Error::other("anything else")), "io");
    }

    #[test]
    fn blocking_keys_tells_the_owners_pledge_and_the_status_counts_what_is_held() {
        let mut f = fixture(5);
        sign_in(&mut f.core, "jan", PLEDGE);
        f.core.submit(SVC, vetted("jan", AGENT_A, 1, 120), now(0));
        assert!(f.core.knows_key(AGENT_A) && f.core.knows_delegation(AGENT_A) && f.core.knows_person("jan"));
        assert!(!f.core.knows_key("SHA256:ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ"));
        let (fx, stored) = f.core.block_key(AGENT_A, admin(), now(1));
        assert_eq!(stored, Stored::Yes);
        assert_eq!(refusal_of(&fx), Some(BrokerReason::Delegation), "what waits under an agent key is refused");
        let status = f.core.status(now(0));
        assert_eq!(
            (status.pledges, status.held, status.delegations, status.degraded, status.blocked_keys),
            (1, 1, 4, None, vec![AGENT_A.to_owned()])
        );
        assert!(f.core.unblock_key(AGENT_A, now(2)).is_ok());
        assert!(f.core.status(now(0)).blocked_keys.is_empty());
    }

    // --- a register that cannot be written ------------------------------------------------

    /// A state directory that is made unwritable on request. `None` when the user running the tests can write
    /// into it anyway (root), where these tests prove nothing.
    struct Disk {
        dir: tempfile::TempDir,
    }

    impl Disk {
        fn new() -> Disk {
            let dir = tempfile::tempdir().unwrap();
            std::fs::set_permissions(dir.path(), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
            Disk { dir }
        }

        fn path(&self) -> std::path::PathBuf {
            self.dir.path().join("register.json")
        }

        fn lock(&self) -> bool {
            std::fs::set_permissions(self.dir.path(), std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
            std::fs::File::create(self.dir.path().join("probe")).is_err()
        }

        fn unlock(&self) {
            std::fs::set_permissions(self.dir.path(), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        }
    }

    fn fixture_on(disk: &Disk) -> Fixture {
        let mut f = fixture(5);
        f.core.state_path = Some(disk.path());
        f
    }

    #[test]
    fn a_block_that_cannot_be_stored_is_in_force_and_says_so_and_the_broker_is_degraded() {
        let disk = Disk::new();
        let mut f = fixture_on(&disk);
        f.core.submit(SVC, vetted("jan", AGENT_A, 1, 120), now(0));
        if !disk.lock() {
            return;
        }
        let (fx, stored) = f.core.block_person("jan", admin(), now(1));
        assert!(matches!(stored, Stored::No(_)), "{stored:?}");
        assert_eq!(refusal_of(&fx), Some(BrokerReason::Person), "in force at once");
        assert!(f.core.is_blocked("jan"));
        assert!(f.core.degraded().is_some());
        // and the broker goes on serving from memory: a request of another person is still held
        f.core.submit(ConnId(4), vetted("eva", "SHA256:DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD", 2, 120), now(2));
        assert_eq!(f.core.held_count(), 2);
    }

    #[test]
    fn a_withdrawal_that_cannot_be_stored_is_in_force_too() {
        let disk = Disk::new();
        let mut f = fixture_on(&disk);
        f.core.submit(SVC, vetted("jan", AGENT_A, 1, 120), now(0));
        if !disk.lock() {
            return;
        }
        let fx = f.core.withdraw("jan", PLEDGE, &AGENT_A.parse().unwrap(), now(1));
        assert_eq!(refusal_of(&fx), Some(BrokerReason::Delegation));
        assert_eq!(
            refusal_of(&f.core.submit(SVC, vetted("jan", AGENT_A, 2, 120), now(2))),
            Some(BrokerReason::Delegation)
        );
        assert!(f.core.degraded().is_some());
    }

    #[test]
    fn a_registration_that_ends_is_forgotten_in_memory_even_if_that_cannot_be_stored() {
        let disk = Disk::new();
        let mut f = fixture_on(&disk);
        if !disk.lock() {
            return;
        }
        f.core.sweep(now(9 * 3600));
        assert!(f.core.degraded().is_some());
        assert_eq!(
            refusal_of(&f.core.submit(SVC, vetted("jan", AGENT_A, 1, 9 * 3600 + 120), now(9 * 3600))),
            Some(BrokerReason::Delegation)
        );
    }

    #[test]
    fn lifting_a_block_is_refused_while_the_register_cannot_be_written_and_the_block_stays() {
        let disk = Disk::new();
        let mut f = fixture_on(&disk);
        let (_, stored) = f.core.block_person("jan", admin(), now(0));
        assert_eq!(stored, Stored::Yes);
        if !disk.lock() {
            return;
        }
        assert!(f.core.unblock_person("jan", now(1)).is_err());
        assert!(f.core.is_blocked("jan"), "undone: nothing is permitted that would not survive a restart");
        disk.unlock();
        assert!(f.core.unblock_person("jan", now(2)).is_ok());
        assert!(!f.core.is_blocked("jan"));
        assert_eq!(f.core.degraded(), None, "a write that succeeds ends the degraded state");
        assert!(!Core::read_state(&disk.path()).unwrap().is_blocked("jan"));
    }

    #[test]
    fn a_degraded_broker_tries_the_whole_write_again_at_least_once_a_minute_and_recovers() {
        let disk = Disk::new();
        let mut f = fixture_on(&disk);
        if !disk.lock() {
            return;
        }
        f.core.block_person("jan", admin(), now(0));
        assert!(f.core.degraded().is_some());
        disk.unlock();
        f.core.sweep(now(30));
        assert!(f.core.degraded().is_some(), "not yet a minute since the last try");
        f.core.sweep(now(61));
        assert_eq!(f.core.degraded(), None);
        let on_disk = Core::read_state(&disk.path()).unwrap();
        assert!(on_disk.is_blocked("jan"), "the whole register, with what was in force in memory, is written");
    }

    #[test]
    fn every_later_change_tries_the_write_again() {
        let disk = Disk::new();
        let mut f = fixture_on(&disk);
        if !disk.lock() {
            return;
        }
        f.core.block_person("jan", admin(), now(0));
        assert!(f.core.degraded().is_some());
        disk.unlock();
        let (_, stored) = f.core.block_person("eva", admin(), now(1));
        assert_eq!(stored, Stored::Yes);
        assert_eq!(f.core.degraded(), None);
        let on_disk = Core::read_state(&disk.path()).unwrap();
        assert!(on_disk.is_blocked("jan") && on_disk.is_blocked("eva"));
    }

    #[test]
    fn the_register_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let path = dir.path().join("register.json");
        let mut f = fixture(5);
        f.core.state_path = Some(path.clone());
        f.core.block_person("eva", admin(), now(0));
        f.core.withdraw("jan", PLEDGE, &AGENT_A.parse().unwrap(), now(0));
        let register = Core::read_state(&path).unwrap();
        assert!(register.is_blocked("eva"));
        assert_eq!(register.person_for(AGENT_A, now(1)), Err(Stopped::Withdrawn));
        assert_eq!(register.person_for(AGENT_B, now(1)), Ok("jan"));
        // no file is no register: the start is refused, and `init` makes the first
        let none = dir.path().join("none");
        assert!(matches!(Core::read_state(&none), Err(StateError::Missing { .. })));
        Core::init_state(&none).unwrap();
        assert!(!Core::read_state(&none).unwrap().is_blocked("eva"));
        assert!(matches!(Core::init_state(&none), Err(StateError::Exists { .. })), "init does not replace one");
    }
}
