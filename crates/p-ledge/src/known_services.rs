//! The services pledge knows from the site: entries a service signed (`doc/approval-formats.md`, section 13), the
//! broker carried, and pledge verified against the site's SSH CA. An entry is used only once it verified and is in
//! `services.json`; of what the broker says nothing else names a host's key or a service's URL.
//!
//! The link thread only reads an entry and queues it. One thread verifies what is queued, in the order it came, and
//! ends when nothing is left. A request waits for the entries that came before it on its connection
//! ([`KnownServices::wait`]).
//!
//! An entry is never taken out, also when it lapsed: its `at` is what keeps an older one out.
//!
//! No signature covers the file, so it places no narrowed name: only an entry verified since start does
//! ([`KnownServices::narrowable`]).

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs;
use std::io::Write as _;
use std::ops::Bound::{Excluded, Unbounded};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use p_act::sign::{Fingerprint, PublicKey};
use p_act::{DocumentHash, EntryFault, HostTrust, Narrowable, ServiceEntry, ServiceId, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::{Config, ServiceEntry as Service, is_service_name};
use crate::error::{Error, Result};
use crate::outside;
use crate::shared::Shared;

/// The file's name in the state directory.
pub const FILE_NAME: &str = "services.json";
/// Services of one host that are kept.
pub const MAX_PER_HOST: usize = 8;
/// Services that are kept in all.
pub const MAX_SERVICES: usize = 512;
/// A service's name in an entry is at most this many characters; the formats give it no bound of its own.
pub const MAX_NAME_CHARS: usize = p_act::limits::MAX_NAME_CHARS;
/// Services a bundle takes (`p_act::pact::bundle`).
pub const MAX_OFFERED: usize = 256;

/// Entries that may wait to be verified; a further one is dropped, and comes again with the next sign-in.
const MAX_PENDING: usize = 2 * MAX_SERVICES;
/// Entries verified between two writes of the file.
const BATCH: usize = 32;
/// Refusals that are recorded until pledge exits.
const MAX_REFUSALS: usize = 128;
/// [`MAX_SERVICES`] rows of the largest size are below this.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Services in one reply of `services.list`, which has to stay below `control::MAX_LINE` whatever the URLs.
const PAGE: usize = 16;
/// What a bundle holds beside its services and its TLS root: the key, the certificate, the rest of the line.
const BUNDLE_REST: usize = 8 * 1024;

/// What a service's verified entry said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// Where an agent reaches it.
    pub url: String,
    /// When the service made the entry.
    pub at: Timestamp,
    /// The host's key: what certifies the service's keys.
    pub host_key: PublicKey,
    /// The service's key, by its fingerprint.
    pub service_key: Fingerprint,
    /// The hash of the entry's document.
    pub hash: DocumentHash,
    /// The positions a delegation may narrow, by name.
    pub narrowable: Narrowable,
    /// Its signature was verified since pledge started; `false` for what is only read from the file.
    verified: bool,
    valid_after: u64,
    valid_before: u64,
}

impl Known {
    fn of(entry: &ServiceEntry) -> Self {
        Self {
            url: entry.url.clone(),
            at: entry.at,
            host_key: entry.host_key.clone(),
            service_key: entry.service_cert.fingerprint.clone(),
            hash: entry.hash(),
            narrowable: entry.narrowable.clone(),
            verified: true,
            valid_after: entry.host_cert.valid_after,
            valid_before: entry.host_cert.valid_before,
        }
    }

    /// Whether it may be used at `now`: the host's certificate is valid, and `at` is not ahead of the clock.
    fn is_good(&self, now: Timestamp) -> bool {
        let seconds = u64::try_from(now.unix()).unwrap_or(0);
        self.valid_after <= seconds
            && !self.lapsed(now)
            && self.at.unix() <= now.unix().saturating_add(p_act::limits::CLOCK_TOLERANCE_SECONDS)
    }

    fn lapsed(&self, now: Timestamp) -> bool {
        u64::try_from(now.unix()).unwrap_or(0) >= self.valid_before
    }

    /// What an entry of `at` has to be later than: the `at` of the one held. One only read from the file does not
    /// stand against its own `at`, so that the same entry, carried again, is verified.
    fn bar(held: Option<&Self>, at: Timestamp) -> Option<Timestamp> {
        held.filter(|held| held.verified || held.at != at).map(|held| held.at)
    }

    /// When the host's certificate ends; `None` if it does not.
    fn until(&self) -> Option<Timestamp> {
        i64::try_from(self.valid_before).ok().and_then(Timestamp::from_unix)
    }
}

/// Host and name.
type Key = (String, String);
type Entries = BTreeMap<Key, Known>;

/// What the entries were verified for. Under any other they are not there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MadeFor {
    ssh_ca: String,
    person: String,
    site: Option<String>,
}

impl MadeFor {
    /// With the CA's key, if `config` has all that is needed.
    fn of(config: &Config) -> Option<(Self, PublicKey)> {
        let broker = config.broker.as_ref()?;
        let ca = PublicKey::parse(broker.ssh_ca.as_deref()?).ok()?;
        Some((Self { ssh_ca: ca.to_string(), person: config.person.clone()?, site: broker.site.clone() }, ca))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    v: u32,
    #[serde(rename = "for")]
    made_for: MadeFor,
    services: Vec<Row>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    host: String,
    name: String,
    url: String,
    at: String,
    host_key: String,
    service_key: String,
    valid_after: u64,
    valid_before: u64,
    hash: String,
    #[serde(default, skip_serializing_if = "Narrowable::is_empty")]
    narrowable: Narrowable,
}

impl Row {
    fn of(((host, name), known): (&Key, &Known)) -> Self {
        Self {
            host: host.clone(),
            name: name.clone(),
            url: known.url.clone(),
            at: known.at.to_string(),
            host_key: known.host_key.to_string(),
            service_key: known.service_key.to_string(),
            valid_after: known.valid_after,
            valid_before: known.valid_before,
            hash: known.hash.to_string(),
            narrowable: known.narrowable.clone(),
        }
    }

    fn read(self) -> Option<(Key, Known)> {
        let known = Known {
            at: self.at.parse().ok()?,
            host_key: PublicKey::parse(&self.host_key).ok()?,
            service_key: self.service_key.parse().ok()?,
            hash: self.hash.parse().ok()?,
            narrowable: self.narrowable,
            verified: false,
            valid_after: self.valid_after,
            valid_before: self.valid_before,
            url: self.url,
        };
        let well_formed = p_act::is_host_name(&self.host)
            && is_service_name(&self.name)
            && self.name.len() <= MAX_NAME_CHARS
            && p_act::is_service_url(&known.url);
        well_formed.then_some(((self.host, self.name), known))
    }
}

/// Why `entries` cannot take a new service of `host`.
fn full(entries: &Entries, host: &str) -> Option<&'static str> {
    let of_host = entries.keys().filter(|(of, _)| of == host).count();
    if of_host >= MAX_PER_HOST {
        Some("list-full-host")
    } else {
        (entries.len() >= MAX_SERVICES).then_some("list-full")
    }
}

#[derive(Default)]
struct Held {
    made_for: Option<MadeFor>,
    entries: Entries,
}

impl Held {
    fn read(bytes: &[u8]) -> std::result::Result<Self, String> {
        let file: File = p_ermit::json::from_slice(bytes).map_err(|e| e.to_string())?;
        if file.v != 1 {
            return Err("the file's version is not 1".into());
        }
        let mut entries = Entries::new();
        for row in file.services {
            let (key, known) = row.read().ok_or("a service is not valid")?;
            if full(&entries, &key.0).is_some() {
                return Err("it has more services than pledge keeps".into());
            }
            if entries.insert(key, known).is_some() {
                return Err("a service is in it twice".into());
            }
        }
        Ok(Self { made_for: Some(file.made_for), entries })
    }
}

/// An entry that waits to be verified. Nothing in it is.
struct Pending {
    entry: ServiceEntry,
    id: DocumentHash,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Pending>,
    /// How many were queued, and how many of them are through.
    queued: u64,
    done: u64,
    /// A thread verifies them.
    running: bool,
}

/// Which key a request of a service is verified with.
#[derive(Debug, PartialEq, Eq)]
pub enum HostKey {
    /// This one.
    Is(PublicKey),
    /// No key of this host is known for this service.
    Unknown,
    /// The person's own `hosts` and the site's entries have different keys for the host.
    Differs {
        /// The key in `config.json`.
        own: PublicKey,
        /// The key in the site's entry.
        site: PublicKey,
    },
}

/// Why no narrowed name of a service can be placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unplaced {
    /// No entry of it is good now.
    NoEntry,
    /// The good entry held is only read from the file: it has not come since pledge started.
    NotCome,
}

/// Why no services could be taken from the entries.
#[derive(Debug, PartialEq, Eq)]
pub enum NotOffered {
    /// No entry is good now.
    None,
    /// What was named is no entry that is good now.
    NotKnown,
    /// More than a bundle takes.
    TooMany,
}

/// The services pledge knows, in memory and in `services.json`.
pub struct KnownServices {
    path: PathBuf,
    held: Mutex<Held>,
    queue: Mutex<Queue>,
    moved: Condvar,
    refused: Mutex<HashSet<(DocumentHash, &'static str)>>,
    /// The hosts whose two keys the person was told about.
    told: Mutex<HashSet<String>>,
    /// Passed by the thread that verifies, before each entry.
    #[cfg(test)]
    pub(crate) gate: Mutex<crate::testing::Gate>,
    /// How often a caller of [`wait`](Self::wait) has found its entries not through and gone to sleep.
    #[cfg(test)]
    pub(crate) waits: std::sync::atomic::AtomicUsize,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl KnownServices {
    /// Reads the file; a missing one is empty.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] if it cannot be read whole: what it holds keeps older entries out.
    pub fn open(path: PathBuf) -> Result<Self> {
        use p_act::settings::{SettingsError, read_checked};
        let corrupt = |problem: &str| Error::Corrupt { path: path.clone(), problem: outside::bounded(problem, 200) };
        let held = match read_checked(&path, MAX_FILE_BYTES) {
            Ok(bytes) => Held::read(&bytes).map_err(|problem| corrupt(&problem))?,
            Err(SettingsError::NotFound(_)) => Held::default(),
            Err(e) => return Err(corrupt(&e.to_string())),
        };
        Ok(Self {
            path,
            held: Mutex::new(held),
            queue: Mutex::default(),
            moved: Condvar::new(),
            refused: Mutex::default(),
            told: Mutex::default(),
            #[cfg(test)]
            gate: Mutex::default(),
            #[cfg(test)]
            waits: std::sync::atomic::AtomicUsize::default(),
        })
    }

    /// The entries verified for `made_for`, through `look`.
    fn under<T>(&self, made_for: &MadeFor, look: impl FnOnce(&Entries) -> T) -> T {
        let held = locked(&self.held);
        if held.made_for.as_ref() == Some(made_for) { look(&held.entries) } else { look(&Entries::new()) }
    }

    /// The entries `config` may use, good or not, through `look`.
    fn usable<T>(&self, config: &Config, look: impl FnOnce(&Entries) -> T) -> T {
        match MadeFor::of(config) {
            Some((made_for, _)) => self.under(&made_for, look),
            None => look(&Entries::new()),
        }
    }

    /// Writes `entries` and then, only then, uses them.
    fn replace(&self, made_for: MadeFor, entries: Entries) -> std::io::Result<()> {
        let services = entries.iter().map(Row::of).collect();
        let file = File { v: 1, made_for, services };
        write(&self.path, &serde_json::to_vec(&file).map_err(std::io::Error::other)?)?;
        *locked(&self.held) = Held { made_for: Some(file.made_for), entries };
        Ok(())
    }

    /// The key a request of `service` is verified with: of the entry of exactly this host and service, if it is good
    /// now, else the person's own for the host. Where the two sources differ, neither.
    #[must_use]
    pub fn host_key(&self, config: &Config, service: &ServiceId, now: Timestamp) -> HostKey {
        let own = config.host_key(&service.host);
        let (its, others) = self.usable(config, |entries| {
            let of_host = entries.iter().filter(|((host, _), known)| *host == service.host && known.is_good(now));
            let its = entries.get(&(service.host.clone(), service.name.clone())).filter(|known| known.is_good(now));
            (its.map(|known| known.host_key.clone()), of_host.map(|(_, k)| k.host_key.clone()).collect::<Vec<_>>())
        });
        match (own, its) {
            (None, None) => HostKey::Unknown,
            (None, Some(site)) => HostKey::Is(site),
            (Some(own), Some(site)) if own != site => HostKey::Differs { own, site },
            (Some(own), Some(_)) => HostKey::Is(own),
            // The site says nothing of this service. What it says of the host's other services must not differ.
            (Some(own), None) => match others.into_iter().find(|site| *site != own) {
                Some(site) => HostKey::Differs { own, site },
                None => HostKey::Is(own),
            },
        }
    }

    /// What a delegation may narrow of this service, by the entry held for exactly this host and name.
    ///
    /// # Errors
    ///
    /// [`Unplaced`]: none is held that is good now, or it was not verified since pledge started.
    pub fn narrowable(
        &self,
        config: &Config,
        host: &str,
        name: &str,
        now: Timestamp,
    ) -> std::result::Result<Narrowable, Unplaced> {
        self.usable(config, |entries| {
            let held = entries.get(&(host.to_owned(), name.to_owned())).filter(|known| known.is_good(now));
            match held {
                Some(known) if known.verified => Ok(known.narrowable.clone()),
                Some(_) => Err(Unplaced::NotCome),
                None => Err(Unplaced::NoEntry),
            }
        })
    }

    /// Whether the person is to be told that the two keys of `host` differ: once, until pledge exits.
    pub fn tell_differs(&self, host: &str) -> bool {
        locked(&self.told).insert(host.to_owned())
    }

    /// The services for an agent: the entries named (`<name>@<host>`), or all that are good now if none is named.
    ///
    /// # Errors
    ///
    /// [`NotOffered`]. Never a part of what was asked for.
    pub fn offered(
        &self,
        config: &Config,
        named: &[String],
        now: Timestamp,
    ) -> std::result::Result<Vec<Service>, NotOffered> {
        let offer = |((host, name), known): (&Key, &Known)| Service {
            host: host.clone(),
            name: name.clone(),
            url: known.url.clone(),
        };
        let services: Vec<Service> = self.usable(config, |entries| {
            let good = entries.iter().filter(|(_, known)| known.is_good(now));
            if named.is_empty() {
                return Ok(good.map(offer).collect());
            }
            let named = named.iter().map(|text| {
                let (name, host) = text.split_once('@').ok_or(NotOffered::NotKnown)?;
                let found = good.clone().find(|((of_host, of_name), _)| of_host == host && of_name == name);
                found.map(offer).ok_or(NotOffered::NotKnown)
            });
            named.collect()
        })?;
        let root = config.broker.as_ref().map_or("", |broker| &broker.tls_root);
        let bytes = serde_json::to_vec(&(&services, root)).map_or(usize::MAX, |bytes| bytes.len());
        match services.len() {
            0 => Err(NotOffered::None),
            n if n > MAX_OFFERED || bytes + BUNDLE_REST > p_act::limits::MAX_BUNDLE_BYTES => Err(NotOffered::TooMany),
            _ => Ok(services),
        }
    }

    /// A page of `services.list`: the services after `after`, and whether there are more.
    #[must_use]
    pub fn page(&self, config: &Config, after: Option<Key>, now: Timestamp) -> Value {
        self.usable(config, |entries| {
            let mut rest = entries.range((after.map_or(Unbounded, Excluded), Unbounded));
            let page: Vec<Value> =
                rest.by_ref().take(PAGE).map(|(key, known)| shown(config, key, known, now)).collect();
            json!({"services": page, "more": rest.next().is_some()})
        })
    }

    /// How many entries came so far: what a request that comes now waits for.
    #[must_use]
    pub fn came(&self) -> u64 {
        locked(&self.queue).queued
    }

    /// Waits until the first `came` entries are through, or `closed` says so. Whether they are.
    pub fn wait(&self, came: u64, closed: &dyn Fn() -> bool) -> bool {
        let mut queue = locked(&self.queue);
        while queue.done < came {
            if closed() {
                return false;
            }
            #[cfg(test)]
            self.waits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let waited = self.moved.wait_timeout(queue, Duration::from_millis(50));
            queue = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }

    /// Takes the next entries out of the queue. With none left the thread that asks is done.
    fn next(&self) -> Option<Vec<Pending>> {
        let mut queue = locked(&self.queue);
        let n = queue.waiting.len().min(BATCH);
        queue.running = n > 0;
        (n > 0).then(|| queue.waiting.drain(..n).collect())
    }

    fn through(&self, n: usize) {
        locked(&self.queue).done += u64::try_from(n).unwrap_or(0);
        self.moved.notify_all();
    }
}

fn shown(config: &Config, (host, name): &Key, known: &Known, now: Timestamp) -> Value {
    json!({
        "host": host, "name": name, "url": known.url, "at": known.at.to_string(),
        "host_key": known.host_key.fingerprint().as_str(),
        "until": known.until().map(|t| t.to_string()),
        "lapsed": known.lapsed(now),
        "usable": known.is_good(now),
        "own_key_differs": known.is_good(now)
            && config.host_key(host).is_some_and(|own| own != known.host_key),
    })
}

/// Atomic, durable and 0600 whatever the umask.
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temp = path.with_extension("json.new");
    match fs::remove_file(&temp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temp)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temp, path)?;
    path.parent().map_or(Ok(()), |dir| fs::File::open(dir)?.sync_all())
}

/// What the record says of a refused entry. Host and name are the entry's claim: nothing of it verified.
fn refuse(shared: &Shared, id: DocumentHash, hash: DocumentHash, claim: Option<&ServiceId>, code: &'static str) {
    let mut told = locked(&shared.services.refused);
    if told.len() > MAX_REFUSALS || told.contains(&(id, code)) {
        return;
    }
    told.insert((id, code));
    let last = told.len() > MAX_REFUSALS;
    drop(told);
    let mut members = json!({"code": if last { "more" } else { code }});
    if !last {
        members["hash"] = hash.to_string().into();
        if let Some(service) = claim {
            members["host"] = outside::bounded(&service.host, MAX_NAME_CHARS).into();
            members["name"] = outside::bounded(&service.name, MAX_NAME_CHARS).into();
        }
    }
    shared.event("service-entry-refused", members);
}

/// Takes an entry the broker carried: reads it and queues it to be verified. Never waits for that.
pub fn receive(shared: &Arc<Shared>, doc: Vec<u8>, sig: String, host_cert: String) {
    let services = &shared.services;
    let hash = DocumentHash::of(&doc);
    let id = DocumentHash::of(&[&doc[..], sig.as_bytes(), host_cert.as_bytes()].join(&0));
    let Ok(entry) = ServiceEntry::from_parts(doc, sig, host_cert) else {
        return refuse(shared, id, hash, None, "malformed");
    };
    if entry.service.name.len() > MAX_NAME_CHARS {
        return refuse(shared, id, hash, Some(&entry.service), "name-too-long");
    }
    let key = (entry.service.host.clone(), entry.service.name.clone());
    let bar = services.usable(&shared.approvals.config(), |entries| Known::bar(entries.get(&key), entry.at));
    // Every sign-in brings the whole list again.
    if !entry.is_later_than(bar) {
        return;
    }
    let mut queue = locked(&services.queue);
    if queue.waiting.iter().any(|pending| pending.id == id) {
        return;
    }
    if queue.waiting.len() >= MAX_PENDING {
        drop(queue);
        return refuse(shared, id, hash, Some(&entry.service), "queue-full");
    }
    queue.waiting.push_back(Pending { entry, id });
    queue.queued += 1;
    if !std::mem::replace(&mut queue.running, true) {
        let shared = Arc::clone(shared);
        thread::spawn(move || {
            while let Some(batch) = shared.services.next() {
                verify(&shared, &batch);
                shared.services.through(batch.len());
            }
        });
    }
}

/// `Ok(None)`: not later than the one held, which is no refusal.
fn judge(
    entry: &ServiceEntry,
    ca: &PublicKey,
    held: &Entries,
    now: Timestamp,
) -> std::result::Result<Option<Known>, &'static str> {
    let same = held.get(&(entry.service.host.clone(), entry.service.name.clone()));
    let before = Known::bar(same, entry.at);
    if !entry.is_later_than(before) {
        return Ok(None);
    }
    if let (None, Some(code)) = (same, full(held, &entry.service.host)) {
        return Err(code);
    }
    match entry.verify(HostTrust::SshCa(ca), before, now) {
        Ok(()) => Ok(Some(Known::of(entry))),
        Err(EntryFault::NotLater) => Ok(None),
        Err(fault) => Err(fault.code()),
    }
}

/// Verifies `batch` and keeps what is good. Nothing of it is used before all of it is on disk.
fn verify(shared: &Shared, batch: &[Pending]) {
    let services = &shared.services;
    let Some((made_for, ca)) = MadeFor::of(&shared.approvals.config()) else { return };
    let mut entries = services.under(&made_for, Entries::clone);
    let mut taken = Vec::new();
    // Entries that said what the file did: verified now, and nothing new to record.
    let mut confirmed = false;
    for pending in batch {
        #[cfg(test)]
        {
            let gate = locked(&services.gate).clone();
            gate.pass();
        }
        let Pending { entry, id } = pending;
        match judge(entry, &ca, &entries, shared.now()) {
            Ok(None) => {}
            Ok(Some(known)) => {
                let before = entries.insert((entry.service.host.clone(), entry.service.name.clone()), known.clone());
                if before == Some(Known { verified: false, ..known.clone() }) {
                    confirmed = true;
                } else {
                    taken.push((pending, known));
                }
            }
            Err(code) => refuse(shared, *id, entry.hash(), Some(&entry.service), code),
        }
    }
    if taken.is_empty() && !confirmed {
        return;
    }
    if let Err(e) = services.replace(made_for, entries) {
        eprintln!("pledge: the services' entries could not be written, so they are not used: {e}");
        for (Pending { entry, id }, _) in taken {
            refuse(shared, *id, entry.hash(), Some(&entry.service), "not-stored");
        }
        return;
    }
    for (Pending { entry, .. }, known) in taken {
        shared.event(
            "service-entry-taken",
            json!({
                "host": entry.service.host, "name": entry.service.name, "url": known.url,
                "host_key": known.host_key.fingerprint().as_str(), "service_key": known.service_key.as_str(),
                "at": known.at.to_string(), "hash": known.hash.to_string(),
            }),
        );
    }
}
