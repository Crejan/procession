//! The keys pledge made, written down when it makes them: `own-keys.json` in the state directory.
//!
//! A key holder lists what lies where it keeps keys. On a Mac another program of the person's account can put a
//! whole key there that reads as the holder's own (`doc/keys-on-a-mac.md`, attack 15). So what counts as pledge's
//! key is what a `create` returned, by its public half, with the purpose and the protection it was made with. A
//! key a holder merely lists is shown, never used and never named to a site.
//!
//! The file is the person's, as `config.json` is: it stands against what lies in a holder's place, not against a
//! program that writes pledge's own state. A deleted file is not made again from a record that shows it existed.

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use crate::agent::host_key::fingerprint;
use crate::dialog::Dialogs;
use crate::error::{Error, Result};
use crate::holder::{HeldKey, Protection};
use crate::record::read_and_verify;

/// The file's name in the state directory.
pub const FILE_NAME: &str = "own-keys.json";

/// The member of the record's event `started` that shows the file was there.
pub const SHOWN: &str = "own_keys_file";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// The public key blob, base64.
    public: String,
    /// The purpose it was made for.
    purpose: String,
    /// `none` or `presence`.
    protection: String,
    /// When it was made, or `before` for one taken from the record at the first start.
    made: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct File {
    keys: Vec<Entry>,
}

fn protection_word(protection: Protection) -> &'static str {
    match protection {
        Protection::None => "none",
        Protection::Presence => "presence",
    }
}

/// The purpose a key's stored description names, if it reads.
fn purpose_of(meta: &[u8]) -> Option<String> {
    p_ermit::json::from_slice::<crate::shared::KeyMeta>(meta).ok().map(|meta| meta.purpose)
}

/// The keys pledge wrote down.
pub struct OwnKeys {
    path: PathBuf,
    keys: Vec<Entry>,
}

impl OwnKeys {
    /// The file at `path`; `None` if there is none yet.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] if it does not read: pledge then does not start, since an entry could have been lost.
    pub fn open(path: &Path) -> Result<Option<Self>> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::io(format!("reading {}", path.display()))(e)),
        };
        let file: File = p_ermit::json::from_slice(&bytes)
            .map_err(|e| Error::Corrupt { path: path.to_owned(), problem: e.to_string() })?;
        Ok(Some(Self { path: path.to_owned(), keys: file.keys }))
    }

    /// A start without the file. Where the record shows the file was there ([`SHOWN`]), nothing is taken from it and
    /// nothing is written: no key counts, and the person is told. Else this is the first start with the file: of the
    /// keys the holders list, those the record shows pledge made (an event `key-created` with the key's fingerprint
    /// and purpose, and no `key-retired` after it) are written down. Any other is said on standard error and left
    /// out. A record that does not verify shows no key.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the file cannot be written.
    pub fn without_file(path: &Path, held: &[HeldKey], record: &Path, person: &dyn Dialogs) -> Result<Self> {
        let report = read_and_verify(record);
        // Also in a record that does not verify: this only takes keys away.
        if report.as_ref().is_ok_and(|report| report.entries.iter().any(|entry| entry[SHOWN] == true)) {
            person.tell(&format!(
                "{} is gone, and the record shows that it was there: it is not made again from the record, and no key the key holder lists counts as pledge's. Put the file back from a backup and start pledge again. Without one: delete each key `pledge keys list` shows as `not-own` with `pledge keys retire FINGERPRINT`, make new keys (`pledge setup`, or `pledge keys create`), and have an administrator enter the new ones and block the old. If you did not remove the file, find out what writes in pledge's state directory",
                path.display()
            ));
            return Ok(Self { path: path.to_owned(), keys: Vec::new() });
        }
        let mut made: Vec<(String, String)> = Vec::new();
        match report {
            Ok(report) if report.breaks.is_empty() => {
                for entry in &report.entries {
                    let Some(key) = entry["key_fingerprint"].as_str() else { continue };
                    match (entry["event"].as_str(), entry["purpose"].as_str()) {
                        (Some("key-created"), Some(purpose)) => made.push((key.to_owned(), purpose.to_owned())),
                        (Some("key-retired"), _) => made.retain(|(fingerprint, _)| fingerprint != key),
                        _ => {}
                    }
                }
            }
            _ if held.is_empty() => {}
            _ => eprintln!("pledge: the record does not verify, so it does not show which keys pledge made"),
        }
        let mut keys = Vec::new();
        for key in held {
            let print = fingerprint(&key.blob);
            match purpose_of(&key.meta) {
                Some(purpose) if made.contains(&(print.clone(), purpose.clone())) => keys.push(Entry {
                    public: STANDARD.encode(&key.blob),
                    purpose,
                    protection: protection_word(key.protection).to_owned(),
                    made: "before".to_owned(),
                }),
                _ => eprintln!(
                    "pledge: the key holder lists the key {print}, and the record does not show that pledge made it: it is not used and not named to a site. `pledge keys list` shows it; `pledge keys retire {print}` deletes it"
                ),
            }
        }
        let own = Self { path: path.to_owned(), keys };
        own.write()?;
        Ok(own)
    }

    /// Whether pledge made the key `blob`, for `purpose` and with `protection`.
    #[must_use]
    pub fn has(&self, blob: &[u8], purpose: &str, protection: Protection) -> bool {
        let public = STANDARD.encode(blob);
        self.keys
            .iter()
            .any(|key| key.public == public && key.purpose == purpose && key.protection == protection_word(protection))
    }

    /// Writes down the key a `create` just returned.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the file cannot be written: the key is then not pledge's.
    pub fn add(&mut self, blob: &[u8], purpose: &str, protection: Protection, made: &str) -> Result<()> {
        self.keys.push(Entry {
            public: STANDARD.encode(blob),
            purpose: purpose.to_owned(),
            protection: protection_word(protection).to_owned(),
            made: made.to_owned(),
        });
        self.write().inspect_err(|_| {
            self.keys.pop();
        })
    }

    /// Forgets a key that was retired.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the file cannot be written.
    pub fn remove(&mut self, blob: &[u8]) -> Result<()> {
        let public = STANDARD.encode(blob);
        if !self.keys.iter().any(|key| key.public == public) {
            return Ok(());
        }
        self.keys.retain(|key| key.public != public);
        self.write()
    }

    fn write(&self) -> Result<()> {
        let mut bytes =
            serde_json::to_vec_pretty(&File { keys: self.keys.clone() }).map_err(|e| Error::Refused(e.to_string()))?;
        bytes.push(b'\n');
        let temp = self.path.with_extension("json.new");
        let context = format!("writing {}", self.path.display());
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)
            .map_err(Error::io(context.clone()))?;
        file.write_all(&bytes).and_then(|()| file.sync_all()).map_err(Error::io(context.clone()))?;
        fs::rename(&temp, &self.path).map_err(Error::io(context.clone()))?;
        // The name too: a key that was made is pledge's after a crash.
        self.path.parent().map_or(Ok(()), |dir| fs::File::open(dir)?.sync_all()).map_err(Error::io(context))
    }
}
