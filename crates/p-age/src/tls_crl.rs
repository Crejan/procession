//! The site CA's revocation list that the broker carries to pledge (the setting `tls_crl`, a path; ADR
//! `a-hosts-revoked-tls-certificates-reach-pact-in-the-agents-bundle`).
//!
//! **The broker judges only the form** (`p_act::tls_crl::TlsCrl::parse`: one PEM block `X509 CRL`, at most 16 KiB of DER,
//! version 2, a number) and hands the list on as it is. It does not verify the signature, never says that a host is
//! revoked, and a list past its time is carried like any other: pledge verifies under the TLS root and decides what the
//! list is worth. A file that fails the form is not taken and the list held stays, with one line on standard error.
//!
//! The file follows the rule of a settings file (owned by root or the broker's user, not writable by group or others),
//! as the certificates do: a list that anyone can replace is a list that anyone can withhold a newer one behind.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use p_act::settings::read_checked;
use p_act::tls_crl::{MAX_DER_BYTES, TlsCrl};

/// The file is a PEM block of at most this many bytes: the list's DER in base64 with its lines.
const MAX_FILE_BYTES: u64 = (MAX_DER_BYTES / 3 * 4 + MAX_DER_BYTES / 48 + 128) as u64;

/// What identifies a file as it was when it was read: modification time, length, inode.
type Seen = (i64, i64, u64, u64);

/// The setting, the list that is held and what the file looked like when it was read.
#[derive(Debug)]
pub struct TlsCrlInput {
    path: PathBuf,
    held: Option<Arc<TlsCrl>>,
    seen: Option<Seen>,
    pub(crate) last_check: SystemTime,
}

fn seen(path: &Path) -> Option<Seen> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path).ok()?;
    Some((m.mtime(), m.mtime_nsec(), m.len(), m.ino()))
}

fn read(path: &Path) -> Result<TlsCrl, String> {
    let bytes = read_checked(path, MAX_FILE_BYTES).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "the file is not UTF-8".to_owned())?;
    TlsCrl::parse(&text).map_err(|e| e.to_string())
}

impl TlsCrlInput {
    /// Read the file now. A file that is not there or fails the form leaves nothing held, and says so on standard error.
    #[must_use]
    pub fn start(path: PathBuf, now: SystemTime) -> TlsCrlInput {
        let mut input = TlsCrlInput { path, held: None, seen: None, last_check: now };
        input.look(true);
        input
    }

    /// Read the file again if it is not the file that was read last. `true`: the list held is now another one.
    pub fn reread_if_changed(&mut self, now: SystemTime) -> bool {
        self.last_check = now;
        if seen(&self.path) == self.seen {
            return false;
        }
        self.look(false)
    }

    fn look(&mut self, first: bool) -> bool {
        self.seen = seen(&self.path);
        match read(&self.path) {
            Ok(list) => {
                if self.held.as_deref().is_some_and(|held| held.der() == list.der()) {
                    return false;
                }
                self.held = Some(Arc::new(list));
                true
            }
            Err(why) => {
                // A file that is not there yet is the site's business, not a fault, unless it is the start.
                if first || self.seen.is_some() {
                    eprintln!("page: tls_crl {}: not taken: {why}", self.path.display());
                }
                false
            }
        }
    }

    /// The list that is held, if one is.
    #[must_use]
    pub fn held(&self) -> Option<&Arc<TlsCrl>> {
        self.held.as_ref()
    }
}
