//! The broker's list of services: the latest entry of each service, as the service signed it
//! (`doc/approval-formats.md`, section 13). Kept in `services.json` in the state directory, written and read as the
//! register is, and carried to every pledge that is signed in. The broker keeps an entry only after it verified it; a
//! pledge verifies it again, against another anchor.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use p_act::broker::NotKeptReason;
use p_act::{DocumentHash, HostTrust, ServiceEntry, ServiceId, Timestamp};
use serde::{Deserialize, Serialize};

use crate::core::StateError;
use crate::crypto::Crypto;
use crate::perm;
use crate::site::Site;

/// The file's name in the state directory.
pub const FILE_NAME: &str = "services.json";

/// Entries of one host: a host has at most one service of a type, and the catalogue has fewer types than this. It bounds
/// what one host can take of the list by certifying service names of its own choosing.
pub const MAX_PER_HOST: usize = 8;
/// Entries in all: 64 hosts with the most each. A pledge is sent the whole list at every sign-in, and an entry is at most
/// 16 KiB (about 2 KiB in practice), so this is what bounds a sign-in and the file: 8 MiB, about 1 MiB in practice.
pub const MAX_ENTRIES: usize = 512;
/// The least time between two entries of one service: each one kept is written to disk and carried to every pledge, which
/// verifies it, so a host must not be able to have that done at will.
pub const KEEP_EVERY: Duration = Duration::from_secs(60);

/// One entry of the list, for `page status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    pub host: String,
    pub name: String,
    pub at: String,
}

#[derive(Debug, Clone)]
struct Kept {
    entry: Arc<ServiceEntry>,
    /// When this broker took it; `None` for one read from disk.
    taken: Option<SystemTime>,
}

/// The entries, by host and name.
#[derive(Debug, Clone, Default)]
pub struct Services(BTreeMap<(String, String), Kept>);

/// The list as it is kept on disk.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    /// The version of the file's format: 1.
    v: u32,
    /// Each in the form of section 13.
    entries: Vec<Row>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    doc: String,
    doc_sig: String,
    host_cert: String,
}

/// An entry that was refused: what the answer and the log need, not the entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// `-` where no name could be read.
    pub host: String,
    pub name: String,
    pub hash: DocumentHash,
    /// What the log says.
    pub code: &'static str,
    /// What the service is told.
    pub reason: NotKeptReason,
}

impl Refused {
    fn of(entry: &ServiceEntry, code: &'static str, reason: NotKeptReason) -> Refused {
        let ServiceId { host, name } = entry.service.clone();
        Refused { host, name, hash: entry.hash(), code, reason }
    }
}

/// What the site file says of an entry: why it is not one the broker may hold, if it is not.
fn foreign(entry: &ServiceEntry, site: &Site) -> Option<&'static str> {
    match site.host_key(&entry.service.host) {
        None => Some("unknown-host"),
        Some(key) if entry.host_key != *key => Some("host-certificate-key"),
        Some(_) => None,
    }
}

/// The checks of an entry that came from a service, all but the comparison with the list: it reads, its host is in the
/// site file, the host's certificate certifies the key the file has, and the rest of section 13. Blocks (`ssh-keygen`).
/// **Until a signature by a host of the site verified, every refusal is `bad-entry`** (and `at-ahead`, which says nothing
/// but the sender's own time): the log has the code.
///
/// # Errors
/// The first check that failed.
pub fn vet(
    crypto: &dyn Crypto,
    site: &Site,
    message: &p_act::broker::EntryMessage,
    now: Timestamp,
) -> Result<ServiceEntry, Refused> {
    let Ok(entry) = message.entry() else {
        let (host, name, hash) = ("-".to_owned(), "-".to_owned(), message.hash());
        return Err(Refused { host, name, hash, code: "malformed", reason: NotKeptReason::BadEntry });
    };
    let Some(key) = site.host_key(&entry.service.host) else {
        return Err(Refused::of(&entry, "unknown-host", NotKeptReason::BadEntry));
    };
    match crypto.verify_service_entry(&entry, HostTrust::HostKey(key), now) {
        Ok(()) => Ok(entry),
        Err(fault) => {
            let reason = match &fault {
                p_act::EntryFault::AtAhead => NotKeptReason::AtAhead,
                f if f.is_the_verifiers() => NotKeptReason::Unavailable,
                _ => NotKeptReason::BadEntry,
            };
            Err(Refused::of(&entry, fault.code(), reason))
        }
    }
}

impl Services {
    /// The list as `site` allows it, and what was dropped: the entries of hosts that are not in the site file, or whose
    /// key there is another than the one their certificate certifies. A file that cannot be read whole is an error, as the
    /// register's is. **No file is an empty list**: the list says nothing that a service does not say again.
    ///
    /// # Errors
    /// Why the file cannot be used.
    pub fn read(path: &Path, site: &Site) -> Result<(Services, Vec<Refused>), StateError> {
        let shown = path.display().to_string();
        if !path.exists() {
            return Ok((Services::default(), Vec::new()));
        }
        perm::check_private_file(path)?;
        let bytes = std::fs::read(path).map_err(|source| StateError::Read { path: shown.clone(), source })?;
        let bad = |why: &str| StateError::Services { path: shown.clone(), why: why.to_owned() };
        let snapshot: Snapshot = p_ermit::json::from_slice(&bytes).map_err(|e| bad(&e.to_string()))?;
        if snapshot.v != 1 {
            return Err(bad("it is of a version this broker does not know"));
        }
        let (mut list, mut dropped) = (Services::default(), Vec::new());
        for row in &snapshot.entries {
            let text = serde_json::to_vec(row).map_err(|_| bad("an entry is not valid"))?;
            let entry = ServiceEntry::parse_unverified(&text).map_err(|_| bad("an entry is not valid"))?;
            let key = (entry.service.host.clone(), entry.service.name.clone());
            match foreign(&entry, site) {
                Some(code) => dropped.push(Refused::of(&entry, code, NotKeptReason::BadEntry)),
                None if list.0.contains_key(&key) => return Err(bad("a service is in it twice")),
                None => {
                    list.0.insert(key, Kept { entry: Arc::new(entry), taken: None });
                }
            }
        }
        Ok((list, dropped))
    }

    /// Write the whole list.
    ///
    /// # Errors
    /// What the system says.
    pub fn store(&self, path: &Path) -> std::io::Result<()> {
        let entries = self
            .0
            .values()
            .map(|kept| serde_json::from_slice(&kept.entry.envelope()))
            .collect::<Result<Vec<Row>, _>>()
            .map_err(std::io::Error::other)?;
        let bytes = serde_json::to_vec(&Snapshot { v: 1, entries }).map_err(std::io::Error::other)?;
        perm::replace_private_file(path, &bytes)
    }

    /// Put `entry`, which [`vet`] passed, into the list in memory. It is refused if it is not later than the entry of the
    /// same host and name, if that one was taken less than [`KEEP_EVERY`] ago, or if it is a new service and the list, or
    /// its host's part of it, is full.
    ///
    /// # Errors
    /// Why it is refused; the list is as it was.
    pub fn put(&mut self, entry: ServiceEntry, now: SystemTime) -> Result<Arc<ServiceEntry>, Refused> {
        let key = (entry.service.host.clone(), entry.service.name.clone());
        let refuse = |code, reason| Err(Refused::of(&entry, code, reason));
        match self.0.get(&key) {
            Some(held) => {
                if !entry.is_later_than(Some(held.entry.at)) {
                    return refuse("not-later", NotKeptReason::NotLater);
                }
                if held.taken.and_then(|t| now.duration_since(t).ok()).is_some_and(|since| since < KEEP_EVERY) {
                    return refuse("too-soon", NotKeptReason::TooSoon);
                }
            }
            None => {
                let of_host = self.0.keys().filter(|(host, _)| *host == key.0).count();
                if of_host >= MAX_PER_HOST {
                    return refuse("list-full-host", NotKeptReason::ListFull);
                }
                if self.0.len() >= MAX_ENTRIES {
                    return refuse("list-full", NotKeptReason::ListFull);
                }
            }
        }
        let entry = Arc::new(entry);
        self.0.insert(key, Kept { entry: Arc::clone(&entry), taken: Some(now) });
        Ok(entry)
    }

    /// Every entry, by host and name.
    pub fn entries(&self) -> impl Iterator<Item = &Arc<ServiceEntry>> {
        self.0.values().map(|kept| &kept.entry)
    }

    /// What `page status` shows. A service's name has no bound of its own in the formats: it is shown clipped.
    #[must_use]
    pub fn listed(&self) -> Vec<Listed> {
        self.entries()
            .map(|e| Listed {
                host: e.service.host.clone(),
                name: crate::util::shown(&e.service.name),
                at: e.at.to_string(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_bounded_in_all_and_a_full_one_still_takes_a_renewal() {
        let one = ServiceEntry::parse_unverified(include_bytes!("../../p-ledge/contrib/service-entry.json")).unwrap();
        let of = |host: usize, at: i64| {
            let mut entry = one.clone();
            entry.service.host = format!("h{host}");
            entry.at = Timestamp::from_unix(one.at.unix() + at).unwrap();
            entry
        };
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mut list = Services::default();
        for host in 0..MAX_ENTRIES {
            list.put(of(host, 0), now).unwrap();
        }
        assert_eq!(list.put(of(MAX_ENTRIES, 0), now).unwrap_err().code, "list-full");
        assert!(list.put(of(0, 61), now + KEEP_EVERY).is_ok());
        assert_eq!(list.entries().count(), MAX_ENTRIES);
    }
}
