//! The state `pledge serve` shares between its connections: the keys it
//! knows by their public parts, the rules about programs, the record, the
//! dialogs. It belongs to the reader process; it holds no private key.

use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use p_act::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::host_key::fingerprint;
use crate::answers::Answers;
use crate::approvals::Approvals;
use crate::config::Config;
use crate::delegations::Delegations;
use crate::dialog::Dialogs;
use crate::error::{Error, Result};
use crate::holder::{Ask, Ending, Failure, HeldKey, KeyPurpose, KeyType, Protection};
use crate::holders::Holders;
use crate::known_services::{self, KnownServices};
use crate::mute::Muter;
use crate::own_keys::OwnKeys;
use crate::policy::{Policy, Purpose, Standing, login_use};
use crate::record::Record;

/// How long a dialog for a login waits (`SPEC.md`, section 5).
pub const LOGIN_DIALOG: Duration = Duration::from_secs(60);

/// What the reader knows about a key, from the description stored beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyMeta {
    /// `shared` or `bound`.
    pub purpose: String,
    /// For a bound key: the program it is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// For a bound key: the login it is for, `login <user>@<host>`.
    #[serde(default, rename = "use", skip_serializing_if = "Option::is_none")]
    pub use_: Option<String>,
    /// The comment `ssh-add -l` shows.
    #[serde(default)]
    pub comment: String,
    /// The key type, as [`KeyType::name`].
    #[serde(default)]
    pub key_type: String,
    /// When it was made.
    #[serde(default)]
    pub created: String,
}

impl KeyMeta {
    /// The description of a new key of one of the approval system's four purposes, or of a shared key.
    #[must_use]
    pub fn of_purpose(purpose: &str) -> Self {
        Self {
            purpose: purpose.into(),
            program: None,
            use_: None,
            comment: format!("pledge {purpose}"),
            key_type: String::new(),
            created: String::new(),
        }
    }

    /// The description of a new bound key: for the program `program`, to log in as `user` on the host whose host
    /// key has the fingerprint `host_key`.
    #[must_use]
    pub fn bound(program: &str, user: &str, host_key: &str) -> Self {
        Self {
            purpose: "bound".into(),
            program: Some(program.to_owned()),
            use_: Some(login_use(user, host_key)),
            comment: format!("pledge bound {user}@{host_key}"),
            key_type: String::new(),
            created: String::new(),
        }
    }
}

/// A key as the reader knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    /// The public key blob.
    pub blob: Vec<u8>,
    /// Its fingerprint, `SHA256:...`.
    pub fingerprint: String,
    /// Its description; `None` if the stored one cannot be read, in which
    /// case the key is offered to nobody.
    pub meta: Option<KeyMeta>,
    /// Whether the holder asks the person at its every signature.
    pub protection: Protection,
    /// The holder can no longer sign with it.
    pub ended: bool,
    /// pledge made it, and wrote that down when it did (`own_keys.rs`). A key that a holder merely lists is not
    /// pledge's: it is shown, never used and never named to a site.
    pub own: bool,
}

impl KeyInfo {
    /// Whether the key may be offered and used: pledge's own, and not ended.
    #[must_use]
    pub fn usable(&self) -> bool {
        self.own && !self.ended
    }

    /// The line `ssh-keygen` would print for the public key.
    #[must_use]
    pub fn public_line(&self) -> String {
        use base64::Engine as _;
        let mut reader = crate::agent::wire::Reader::new(&self.blob);
        let key_type = reader.utf8().unwrap_or("?");
        let comment = self.meta.as_ref().map_or("", |m| m.comment.as_str());
        format!("{key_type} {} {comment}", base64::engine::general_purpose::STANDARD.encode(&self.blob))
            .trim_end()
            .to_owned()
    }

    fn purpose(&self) -> Option<Purpose> {
        let meta = self.meta.as_ref()?;
        match (meta.purpose.as_str(), &meta.program, &meta.use_) {
            ("shared", _, _) => Some(Purpose::Shared),
            ("bound", Some(program), Some(use_)) => {
                Some(Purpose::Bound { program: program.clone(), use_: use_.clone() })
            }
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct ProgramsFile {
    programs: std::collections::BTreeMap<String, String>,
}

/// Everything the connections share.
pub struct Shared {
    /// The key holders.
    pub holders: Holders,
    /// The keys, as last listed by the holders.
    pub keys: RwLock<Vec<KeyInfo>>,
    /// The keys pledge made.
    own: Mutex<OwnKeys>,
    /// `files` or `holder`: where the keys are, as `config.json` chose at the start.
    pub form: &'static str,
    /// The rules about programs.
    pub policy: Mutex<Policy>,
    /// The record.
    pub record: Mutex<Record>,
    /// The dialogs.
    pub dialogs: Arc<dyn Dialogs>,
    /// Who is muted.
    pub muter: Mutex<Muter>,
    /// Where decisions about programs are kept.
    pub programs_file: PathBuf,
    /// The `known_hosts` files that name verified hosts.
    pub known_hosts: Vec<PathBuf>,
    /// How long a login's dialog waits.
    pub dialog_timeout: Duration,
    /// The clock.
    pub clock: Box<dyn Fn() -> Timestamp + Send + Sync>,
    /// The monotonic clock limits are measured by.
    pub ticks: crate::ticks::Ticks,
    /// The machine, as far as a VPN profile needs it: whether profiles are written, `security` and `open`.
    pub host: Box<dyn crate::vpn_profile::Host>,
    /// Requests, delegations, answers.
    pub approvals: Approvals,
    /// Where private temporary directories are made (for issuing): a directory only the person can enter.
    pub work_dir: PathBuf,
    /// The SSH agent socket, as an absolute path.
    pub agent_socket: PathBuf,
    state_dir: PathBuf,
    /// What pledge keeps of the broker: restrictions, certificates, its own withdrawals.
    pub broker_state: crate::broker_state::BrokerState,
    /// The services it knows from the site: their verified entries.
    pub services: KnownServices,
    /// The connection to the broker, if one is configured and started.
    pub link: std::sync::OnceLock<Arc<crate::broker_link::BrokerLink>>,
    /// The team of a release's pledge, set once before anything is served: `agent.sock` offers no bound key of a
    /// program signed by it (`agent_conn.rs`). Never set by any other pledge.
    pub release_team: std::sync::OnceLock<String>,
    /// Held from the check which keys the purposes have to what follows from it: a key made, retired or named.
    pub making: Mutex<()>,
    /// How often [`lock_making`](Shared::lock_making) found the lock held, and went to wait for it.
    #[cfg(test)]
    pub(crate) making_waited: std::sync::atomic::AtomicUsize,
    /// How the renewal of the VPN certificate stands.
    pub renewal: crate::vpn_renew::Renewal,
    /// Who is subscribed to events on `control.sock`.
    pub bus: crate::events::Bus,
    /// `status.vpn` as it was when the event `vpn` was last due ([`vpn_changed`](Shared::vpn_changed)).
    vpn_seen: Mutex<Option<Value>>,
    /// The long work `control.sock` was asked for.
    pub jobs: crate::jobs::Jobs,
}

/// What a caller gives [`Shared::new`].
pub struct Parts {
    /// The key holders.
    pub holders: Holders,
    /// The open record.
    pub record: Record,
    /// The dialogs.
    pub dialogs: Arc<dyn Dialogs>,
    /// Where decisions about programs are kept.
    pub programs_file: PathBuf,
    /// The `known_hosts` files.
    pub known_hosts: Vec<PathBuf>,
    /// The state directory: `config.json`, `delegations.json`, `answers.jsonl`.
    pub state_dir: PathBuf,
    /// Where private temporary directories are made.
    pub work_dir: PathBuf,
    /// The SSH agent socket, as an absolute path.
    pub agent_socket: PathBuf,
    /// `files` or `holder`.
    pub form: &'static str,
}

/// The entry of the event `name`.
pub(crate) fn event_entry(name: &str, members: Value) -> Value {
    let mut entry = json!({"type": "event", "event": name});
    if let (Value::Object(entry), Value::Object(members)) = (&mut entry, members) {
        entry.extend(members);
    }
    entry
}

/// The current time from the system clock.
///
/// # Panics
///
/// If the clock is outside years 0 to 9999.
#[must_use]
pub fn system_clock() -> Timestamp {
    Timestamp::now().expect("the clock is within years 0 to 9999")
}

impl Shared {
    /// Builds the state: lists the keys, loads the remembered decisions.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if the holder cannot list its keys, [`Error::Corrupt`]
    /// if the remembered decisions cannot be read.
    pub fn new(parts: Parts) -> Result<Self> {
        let config = Config::load(&parts.state_dir.join("config.json"))?;
        let now = system_clock().unix();
        let approvals = Approvals::new(
            config,
            Delegations::open(parts.state_dir.join("delegations.json"))?,
            Answers::open(&parts.state_dir.join("answers.jsonl"), now)?,
        );
        let broker_state =
            crate::broker_state::BrokerState::open_unverified(parts.state_dir.join("broker-state.json"))?;
        let services = KnownServices::open(parts.state_dir.join(known_services::FILE_NAME))?;
        let own_file = parts.state_dir.join(crate::own_keys::FILE_NAME);
        let own = match OwnKeys::open(&own_file)? {
            Some(own) => own,
            None => OwnKeys::without_file(&own_file, &parts.holders.list()?, &*parts.dialogs),
        };
        let shared = Self {
            holders: parts.holders,
            keys: RwLock::new(Vec::new()),
            own: Mutex::new(own),
            form: parts.form,
            policy: Mutex::new(Policy::default()),
            record: Mutex::new(parts.record),
            dialogs: parts.dialogs,
            muter: Mutex::new(Muter::default()),
            programs_file: parts.programs_file,
            known_hosts: parts.known_hosts,
            dialog_timeout: LOGIN_DIALOG,
            clock: Box::new(system_clock),
            ticks: crate::ticks::Ticks::default(),
            host: Box::new(crate::vpn_profile::System),
            approvals,
            work_dir: parts.work_dir,
            agent_socket: parts.agent_socket,
            state_dir: parts.state_dir.clone(),
            broker_state,
            services,
            link: std::sync::OnceLock::new(),
            release_team: std::sync::OnceLock::new(),
            making: Mutex::new(()),
            #[cfg(test)]
            making_waited: std::sync::atomic::AtomicUsize::new(0),
            renewal: crate::vpn_renew::Renewal::default(),
            bus: crate::events::Bus::default(),
            vpn_seen: Mutex::new(None),
            jobs: crate::jobs::Jobs::default(),
        };
        shared.load_programs()?;
        shared.reload_keys()?;
        shared.reverify_certificates()?;
        Ok(shared)
    }

    /// Judges again the certificates kept from before: with a broker configured, each must still verify
    /// against the approvals CA for its own key; without one, none is kept.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the file cannot be rewritten.
    pub fn reverify_certificates(&self) -> Result<()> {
        let config = self.approvals.config();
        let person = config.person.clone();
        let ca = config.broker.as_ref().and_then(|b| p_act::sign::PublicKey::parse(&b.site_ca).ok());
        let now = self.now().unix();
        self.broker_state.reverify(&|line| {
            let (person, ca) = (person.as_deref()?, ca.as_ref()?);
            crate::certs::check(self, line, person, ca, now).ok().map(|good| good.role.to_owned())
        })
    }

    /// The state directory.
    pub(crate) fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Where `config.json` is.
    pub(crate) fn config_file(&self) -> PathBuf {
        self.state_dir.join("config.json")
    }

    /// The connection to the broker, if there is one.
    #[must_use]
    pub fn link(&self) -> Option<Arc<crate::broker_link::BrokerLink>> {
        self.link.get().cloned()
    }

    /// The key pledge made for `purpose` (`confirmed`, `automatic`, `delegation`, `connection`), if there is one.
    /// It may have ended.
    #[must_use]
    pub fn key_with_purpose(&self, purpose: &str) -> Option<KeyInfo> {
        let keys = self.keys.read().ok()?;
        keys.iter().find(|key| key.own && key.meta.as_ref().is_some_and(|m| m.purpose == purpose)).cloned()
    }

    /// The key pledge made that has this fingerprint.
    #[must_use]
    pub fn key_by_fingerprint(&self, fingerprint: &str) -> Option<KeyInfo> {
        self.keys.read().ok()?.iter().find(|key| key.own && key.fingerprint == fingerprint).cloned()
    }

    /// The signature blob over `data` by the key `blob`, from the holder of the key's protection. Only a key
    /// pledge made, as the holder lists it now, signs: any other is refused here, before a holder hears of it.
    pub fn sign(&self, blob: &[u8], data: &[u8], ask: &Ask<'_>) -> Ending<Vec<u8>> {
        let key = self.keys.read().ok().and_then(|keys| keys.iter().find(|key| key.blob == blob).cloned());
        let Some(key) = key.filter(|key| key.own) else {
            return Ending::Failed(Failure::holder("no key pledge made has this public half"));
        };
        if key.ended {
            return Ending::KeyEnded;
        }
        let ending = match self.holders.of(key.protection).lock() {
            Ok(mut holder) => holder.sign(blob, data, ask),
            Err(_) => return Ending::Failed(Failure::holder("the key holder is not there")),
        };
        if ending == Ending::KeyEnded {
            // Listed as ended from now on, and not asked for again.
            if let Err(e) = self.reload_keys() {
                eprintln!("pledge: the keys could not be listed again: {e}");
            }
        }
        ending
    }

    /// A presence check that ends in no signature, by the holder that asks.
    pub fn check(&self, ask: &Ask<'_>) -> Ending<()> {
        match self.holders.of(Protection::Presence).lock() {
            Ok(mut holder) => holder.check(ask),
            Err(_) => Ending::Failed(Failure::holder("the key holder is not there")),
        }
    }

    /// At start: every `received` entry without an answer is a request pledge was
    /// holding when it went down. Each gets an entry, result `lost`, with when it
    /// was received and the time of the last entry before this start (the latest
    /// pledge is known to have been up). Call before the `started` event.
    pub fn settle_lost(&self) {
        let Ok(report) = crate::record::read_and_verify(&self.state_dir.join("record.jsonl")) else { return };
        let answered: std::collections::HashSet<&str> = report
            .entries
            .iter()
            .filter(|e| e["type"] == "request")
            .filter_map(|e| e["request_hash"].as_str())
            .collect();
        // Opening the record writes `repaired` and `trimmed`, this start's and those of starts that came no further: they
        // do not say that pledge was up.
        let last = report.entries.iter().rfind(|e| !matches!(e["event"].as_str(), Some("repaired" | "trimmed")));
        let last_seen = last.and_then(|e| e["time"].as_str()).map(str::to_owned);
        for received in report.entries.iter().filter(|e| e["type"] == "received") {
            let Some(hash) = received["request_hash"].as_str().filter(|h| !answered.contains(h)) else { continue };
            let entry = json!({
                "type": "request", "result": "lost", "request_hash": hash,
                "received": received["time"], "last_entry_before_start": last_seen,
                "call": received["call"], "person": received["person"], "delegation": received["delegation"], "service": received["service"],
            });
            if let Err(e) = self.append(entry) {
                eprintln!("pledge: could not record a lost request: {e}");
            }
        }
    }

    /// The lock keys are made and retired under.
    pub(crate) fn lock_making(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, ()>> {
        #[cfg(test)]
        if matches!(self.making.try_lock(), Err(std::sync::TryLockError::WouldBlock)) {
            self.making_waited.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        self.making.lock()
    }

    /// The time now.
    #[must_use]
    pub fn now(&self) -> Timestamp {
        (self.clock)()
    }

    /// Lists the keys again and declares their purposes to the policy.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if the holder cannot list.
    pub fn reload_keys(&self) -> Result<()> {
        self.take_listed(self.holders.list()?)
    }

    /// [`reload_keys`](Self::reload_keys) where no holder is in a call now; else the keys stay as last listed.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if a holder cannot list.
    pub fn refresh_keys(&self) -> Result<()> {
        self.holders.list_if_free().map_or(Ok(()), |held| self.take_listed(held?))
    }

    /// Takes what the holders list as the keys there are, each marked as pledge's own or not, and declares to the
    /// policy the purposes of those that may be offered.
    fn take_listed(&self, held: Vec<HeldKey>) -> Result<()> {
        let poisoned = || Error::Holder("poisoned".into());
        let keys: Vec<KeyInfo> = {
            let made = self.own.lock().map_err(|_| poisoned())?;
            held.into_iter()
                .map(|key| {
                    let meta: Option<KeyMeta> = p_ermit::json::from_slice(&key.meta).ok();
                    // Its own with the purpose and the protection it was made with, and no other.
                    let own = meta.as_ref().is_some_and(|meta| made.has(&key.blob, &meta.purpose, key.protection));
                    KeyInfo {
                        fingerprint: fingerprint(&key.blob),
                        meta,
                        blob: key.blob,
                        protection: key.protection,
                        ended: key.ended,
                        own,
                    }
                })
                .collect()
        };
        let mut policy = self.policy.lock().map_err(|_| poisoned())?;
        let previous: Vec<String> =
            self.keys.read().map(|k| k.iter().map(|k| k.fingerprint.clone()).collect()).unwrap_or_default();
        for old in previous {
            policy.remove_purpose(&old);
        }
        // A key that ended, or that pledge did not make, is offered to nobody.
        for key in keys.iter().filter(|key| key.usable()) {
            if let Some(purpose) = key.purpose() {
                policy.set_purpose(key.fingerprint.clone(), purpose);
            }
        }
        drop(policy);
        *self.keys.write().map_err(|_| poisoned())? = keys;
        Ok(())
    }

    /// The type of a key made where none is named: P-256 from a holder that asks (a holder in hardware makes
    /// nothing else), Ed25519 in files.
    #[must_use]
    pub fn default_key_type(&self) -> KeyType {
        if self.holders.asks() { KeyType::EcdsaP256 } else { KeyType::Ed25519 }
    }

    /// Makes a key with `meta`, in the holder of its protection, and writes down that pledge made it: the key is
    /// the one whose public half the holder's `create` returned, and no other.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if it cannot be made, [`Error::Io`] if it cannot be written down: it is then listed and
    /// not pledge's.
    pub fn create_key(&self, key_type: KeyType, mut meta: KeyMeta) -> Result<KeyInfo> {
        let poisoned = || Error::Holder("poisoned".into());
        meta.key_type = key_type.name().to_owned();
        meta.created = self.now().to_string();
        let bytes = serde_json::to_vec(&meta).map_err(|e| Error::Holder(e.to_string()))?;
        let purpose = KeyPurpose::from_name(&meta.purpose).ok_or_else(|| Error::Holder("no such purpose".into()))?;
        // A holder that asks nothing makes every key without presence; the reader then asks on its terminal.
        let protection = if self.holders.asks() { purpose.fitting() } else { Protection::None };
        let blob = self
            .holders
            .of(protection)
            .lock()
            .map_err(|_| poisoned())?
            .create(key_type, &bytes, protection, purpose)?;
        self.own.lock().map_err(|_| poisoned())?.add(&blob, &meta.purpose, protection, &meta.created)?;
        self.reload_keys()?;
        let keys = self.keys.read().map_err(|_| poisoned())?;
        keys.iter()
            .find(|key| key.blob == blob && key.own)
            .cloned()
            .ok_or_else(|| Error::Holder("the new key is not listed as it was made".into()))
    }

    /// Deletes the key with this fingerprint, pledge's own or not; for a key that asks, the holder asks first
    /// with `ask`.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] if there is none or the person did not say yes, [`Error::Holder`] if the holder fails.
    pub fn retire_key(&self, fingerprint: &str, ask: &Ask<'_>) -> Result<KeyInfo> {
        let poisoned = || Error::Holder("poisoned".into());
        let key = self
            .keys
            .read()
            .map_err(|_| poisoned())?
            .iter()
            .find(|key| key.fingerprint == fingerprint)
            .cloned()
            .ok_or_else(|| Error::Refused("no such key".into()))?;
        let ending = self.holders.of(key.protection).lock().map_err(|_| poisoned())?.retire(&key.blob, ask);
        match ending {
            Ending::Done(()) => {}
            Ending::Failed(failure) => return Err(Error::Holder(failure.text)),
            _ => return Err(Error::Refused("the key was not retired: the person did not say yes".into())),
        }
        if let Err(e) = self.own.lock().map_err(|_| poisoned())?.remove(&key.blob) {
            eprintln!("pledge: the retired key could not be struck from the keys pledge made: {e}");
        }
        self.reload_keys()?;
        Ok(key)
    }

    /// Says to every subscriber, as the event `vpn`, what `status.vpn` is now, where it is not what it was when this
    /// last looked. Called where the VPN's state can have changed: a setup, the commands `vpn.*`, a renewal's look.
    /// Without a subscriber it still remembers, so that a subscriber that read `status` first misses no change.
    pub(crate) fn vpn_changed(&self) {
        let now = crate::status::vpn(self);
        let Ok(mut seen) = self.vpn_seen.lock() else { return };
        if seen.as_ref() == Some(&now) {
            return;
        }
        *seen = Some(now.clone());
        self.bus.publish(&crate::events::of_state("vpn", now));
    }

    /// Records an event. A failure is reported on standard error: events
    /// describe what already happened; they do not release anything.
    pub fn event(&self, name: &str, members: Value) {
        if let Err(e) = self.append(event_entry(name, members)) {
            eprintln!("pledge: could not record the event {name}: {e}");
        }
    }

    /// Removes entries older than a year from the start of the record, which then says so. `pledge serve` calls it
    /// once a day; at start [`Record::open`] trims.
    pub fn trim_record(&self) {
        let done = self
            .record
            .lock()
            .map_err(|_| Error::Refused("the record's lock is poisoned".into()))
            .and_then(|mut record| record.trim(self.now()));
        if let Err(e) = done {
            eprintln!("pledge: could not trim the record: {e}");
        }
    }

    /// Appends an entry to the record, flushed.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if it cannot be written; then nothing may be signed.
    pub fn append(&self, entry: Value) -> Result<()> {
        let mut record = self.record.lock().map_err(|_| Error::Refused("the record's lock is poisoned".into()))?;
        // The time is read with the lock held, so that an entry cannot be stamped before another writer's and written
        // after it (the record's check would call that a break).
        let line = record.append_line(self.now(), entry)?;
        // Under the record's lock, so that the events come in the order of `seq`. Parsing is for those who listen.
        if self.bus.active()
            && let Ok(written) = serde_json::from_slice::<Value>(&line)
        {
            self.bus.publish(&crate::events::of_entry(written));
        }
        Ok(())
    }

    pub(crate) fn load_programs(&self) -> Result<()> {
        let bytes = match fs::read(&self.programs_file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(Error::io(format!("reading {}", self.programs_file.display()))(e)),
        };
        let file: ProgramsFile = p_ermit::json::from_slice(&bytes)
            .map_err(|e| Error::Corrupt { path: self.programs_file.clone(), problem: e.to_string() })?;
        let mut policy = self.policy.lock().map_err(|_| Error::Refused("poisoned".into()))?;
        // Everything read back is checked before any of it counts: a file with a name that breaks the rule, or a
        // standing that is not one of the two, is refused whole, like a damaged one. Nothing of it is repeated.
        let corrupt = |problem: &str| Error::Corrupt { path: self.programs_file.clone(), problem: problem.to_owned() };
        for (program, standing) in &file.programs {
            if program.is_empty() || !crate::agent::text::is_showable(program) {
                return Err(corrupt("a program name in `programs` is empty, too long or holds a control character"));
            }
            if !matches!(standing.as_str(), "admitted" | "blocked") {
                return Err(corrupt("a standing in `programs` is neither admitted nor blocked"));
            }
        }
        for (program, standing) in file.programs {
            policy.set_standing(program, if standing == "admitted" { Standing::Admitted } else { Standing::Blocked });
        }
        Ok(())
    }

    /// Writes the decisions about programs (to a temporary file, then renamed).
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if they cannot be written.
    pub fn save_programs(&self) -> Result<()> {
        let programs = self
            .policy
            .lock()
            .map_err(|_| Error::Refused("poisoned".into()))?
            .programs()
            .map(|(program, standing)| {
                (program.to_owned(), if standing == Standing::Admitted { "admitted" } else { "blocked" }.to_owned())
            })
            .collect();
        let bytes = serde_json::to_vec_pretty(&ProgramsFile { programs }).map_err(|e| Error::Refused(e.to_string()))?;
        let temp = self.programs_file.with_extension("json.new");
        let context = format!("writing {}", self.programs_file.display());
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)
            .map_err(Error::io(context.clone()))?;
        file.write_all(&bytes).and_then(|()| file.sync_all()).map_err(Error::io(context.clone()))?;
        fs::rename(&temp, &self.programs_file).map_err(Error::io(context))
    }
}
