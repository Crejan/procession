//! What pledge keeps of the broker across restarts (`SPEC.md`, section 4, "Stage 2";
//! the designer's rules): `broker-state.json` in the state directory.
//!
//! - **Restrictions** (anything in a standing that takes something away: `blocked`, `blocked_keys`,
//!   `withdrawn`): kept, and in force after a restart until a newer verified standing says otherwise.
//!   A restart must not lift a restriction.
//! - **Certificates** of the person's approval keys: kept, but verified again when loaded; what does not
//!   verify, or has ended, is dropped.
//! - **What permits** (the person's groups): shown from disk marked as of when, never trusted: nothing is
//!   issued on them; issuing needs a standing verified on the current connection.
//! - pledge's own withdrawals and whether the broker stored each.
//!
//! The file is owner-only, written to a temporary file and renamed, carries a `v`, and is refused whole
//! rather than read in part (`p_act::settings` does the reading).

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Where one of pledge's own withdrawals stands at the broker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Withdrawal {
    /// Withdrawn here; the broker has not been told (no connection yet).
    NotTold,
    /// Told; the broker has it in force but did not store it.
    InForce,
    /// The broker stored it.
    Stored,
}

impl Withdrawal {
    /// How `pledge agents list` says it.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::NotTold => "not told",
            Self::InForce => "not stored yet",
            Self::Stored => "stored",
        }
    }
}

/// The file's content.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Persisted {
    /// The format's version: 1.
    pub v: u32,
    /// An administrator blocked the person.
    #[serde(default)]
    pub blocked: bool,
    /// Fingerprints of the person's keys an administrator blocked.
    #[serde(default)]
    pub blocked_keys: Vec<String>,
    /// Identifiers of delegations an administrator withdrew.
    #[serde(default)]
    pub withdrawn: Vec<String>,
    /// The approval keys' certificates that verified, as `-cert.pub` lines.
    #[serde(default)]
    pub certificates: Vec<Cert>,
    /// The person's groups as the last verified standing gave them.
    #[serde(default)]
    pub groups: Vec<String>,
    /// When that standing came (Unix time).
    #[serde(default)]
    pub groups_as_of: Option<i64>,
    /// The `at` of that standing: when the broker made it, as it wrote it (UTC to the second). Shown, never decided on.
    #[serde(default)]
    pub standing_at: Option<String>,
    /// pledge's own withdrawals.
    #[serde(default)]
    pub withdrawals: BTreeMap<String, Withdrawal>,
    /// The tag of the release the site pins, as the last verified standing named it. Shown, never decided on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_release: Option<String>,
    /// The tags the person was told about: each once, the latest [`MAX_RELEASES_TOLD`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub releases_told: Vec<String>,
    /// The site CA's revocation list the broker sent and that verified under the TLS root: one PEM block `X509 CRL`, the one of
    /// the highest `CRLNumber` seen. It is written into every bundle pledge makes and checked against the broker's own certificate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_crl: Option<String>,
}

/// Tags of releases that are remembered as told.
const MAX_RELEASES_TOLD: usize = 32;

/// A certificate that verified, and for which role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cert {
    /// `confirmed` or `automatic`.
    pub role: String,
    /// The `-cert.pub` line.
    pub line: String,
}

/// What a verified standing says, as `apply` takes it.
#[derive(Debug, Clone, Copy)]
pub struct Applied<'a> {
    /// The person is blocked.
    pub blocked: bool,
    /// Blocked keys' fingerprints.
    pub blocked_keys: &'a [String],
    /// Withdrawn delegations' identifiers.
    pub withdrawn: &'a [String],
    /// Certificate lines.
    pub certificates: &'a [String],
    /// Group names.
    pub groups: &'a [String],
    /// When it came (Unix time).
    pub now: i64,
    /// The standing's own `at`, for showing.
    pub at: Option<&'a str>,
}

/// What a standing changed, for the record and for what is waiting.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The person became blocked.
    pub newly_blocked: bool,
    /// Delegations newly withdrawn.
    pub newly_withdrawn: Vec<String>,
    /// Keys newly blocked.
    pub newly_blocked_keys: Vec<String>,
    /// Why the file could not be written, if it could not. The restrictions are in memory and in force all the same.
    pub unsaved: Option<String>,
}

/// What became of a revocation list the broker sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrlTaken {
    /// It is the newest and is kept.
    Kept,
    /// It is not newer than the one held (an equal or lower `CRLNumber`): ignored, so that neither a broker nor a replay can
    /// put an older list back. Its number and the held one's.
    NotNewer(u64, u64),
    /// It failed a check and is not kept; the held one stays.
    Refused(p_act::tls_crl::TlsCrlError),
}

/// The broker's word as pledge holds it, in memory and in `broker-state.json`.
pub struct BrokerState {
    path: PathBuf,
    inner: Mutex<Persisted>,
}

impl BrokerState {
    /// Reads the file (a missing one is empty), re-verifying every certificate with `verify` and dropping
    /// what does not verify.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] if the file is refused: it is not read in part, and pledge does not start on it,
    /// because it could hold restrictions that cannot then be known.
    pub fn open(path: PathBuf, verify: &dyn Fn(&str) -> Option<String>) -> Result<Self> {
        let state = Self::open_unverified(path)?;
        state.reverify(verify)?;
        Ok(state)
    }

    /// Reads the file without judging its certificates yet; [`reverify`](Self::reverify) does, once whatever
    /// the judging needs (the key holder) is there.
    ///
    /// # Errors
    ///
    /// As [`open`](Self::open).
    pub fn open_unverified(path: PathBuf) -> Result<Self> {
        let read = p_act::settings::read_optional::<Persisted>(&path).map_err(|e| Error::Corrupt {
            path: path.clone(),
            problem: crate::outside::bounded(&e.to_string(), 200),
        })?;
        let persisted = read.unwrap_or(Persisted { v: 1, ..Persisted::default() });
        if persisted.v != 1 {
            return Err(Error::Corrupt { path, problem: "the file's version is not 1".into() });
        }
        Ok(Self { path, inner: Mutex::new(persisted) })
    }

    /// Drops every certificate that does not verify (or no longer verifies).
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the file cannot be rewritten.
    pub fn reverify(&self, verify: &dyn Fn(&str) -> Option<String>) -> Result<()> {
        let changed = {
            let mut p = self.inner.lock().map_err(|_| Error::Refused("poisoned".into()))?;
            let before = p.certificates.len();
            p.certificates.retain(|cert| verify(&cert.line).as_deref() == Some(cert.role.as_str()));
            p.certificates.len() != before
        };
        if changed {
            self.save()?;
        }
        Ok(())
    }

    /// A copy of what is held.
    #[must_use]
    pub fn get(&self) -> Persisted {
        self.inner.lock().map(|p| p.clone()).unwrap_or_default()
    }

    fn save(&self) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(&self.get()).map_err(|e| Error::Refused(e.to_string()))?;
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
        fs::rename(&temp, &self.path).map_err(Error::io(context))
    }

    /// Whether the person is blocked.
    #[must_use]
    pub fn is_blocked(&self) -> bool {
        self.get().blocked
    }

    /// The broker said `blocked` when it refused a sign-in: kept as a restriction like one from a standing, until a
    /// standing says otherwise. Whether it is new.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if it cannot be saved.
    pub fn note_blocked(&self) -> Result<bool> {
        let newly = {
            let mut p = self.inner.lock().map_err(|_| Error::Refused("poisoned".into()))?;
            let newly = !p.blocked;
            p.blocked = true;
            newly
        };
        self.save()?;
        Ok(newly)
    }

    /// Whether the key with this fingerprint is blocked.
    #[must_use]
    pub fn is_key_blocked(&self, fingerprint: &str) -> bool {
        self.get().blocked_keys.iter().any(|k| k == fingerprint)
    }

    /// Whether the broker's last standing names this delegation as withdrawn. pledge's own withdrawal is in its
    /// delegations.
    #[must_use]
    pub fn is_withdrawn(&self, delegation: &str) -> bool {
        let p = self.get();
        p.withdrawn.iter().any(|d| d == delegation)
    }

    /// The certificate line held for a role (`confirmed` or `automatic`).
    #[must_use]
    pub fn certificate_for(&self, role: &str) -> Option<String> {
        self.get().certificates.into_iter().find(|cert| cert.role == role).map(|cert| cert.line)
    }

    /// Replaces the restrictions, the certificates and the groups with those of a verified standing: a
    /// restriction that is absent lifts. Certificates are kept only if `verify` accepts them.
    ///
    /// A standing that cannot be saved is in force in memory all the same: the changes come back with the reason in
    /// [`Changes::unsaved`], so that what waits is refused.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] if the state is poisoned; nothing was applied then.
    pub fn apply(&self, standing: &Applied<'_>, verify: &dyn Fn(&str) -> Option<String>) -> Result<Changes> {
        let Applied { blocked, blocked_keys, withdrawn, certificates, groups, now, at } = *standing;
        let kept: Vec<Cert> =
            certificates.iter().filter_map(|line| verify(line).map(|role| Cert { role, line: line.clone() })).collect();
        let changes = {
            let mut p = self.inner.lock().map_err(|_| Error::Refused("poisoned".into()))?;
            let changes = Changes {
                newly_blocked: blocked && !p.blocked,
                newly_withdrawn: withdrawn.iter().filter(|d| !p.withdrawn.contains(d)).cloned().collect(),
                newly_blocked_keys: blocked_keys.iter().filter(|k| !p.blocked_keys.contains(k)).cloned().collect(),
                unsaved: None,
            };
            p.blocked = blocked;
            p.blocked_keys = blocked_keys.to_vec();
            p.withdrawn = withdrawn.to_vec();
            p.certificates = kept;
            p.groups = groups.to_vec();
            p.groups_as_of = Some(now);
            p.standing_at = at.map(str::to_owned);
            changes
        };
        let unsaved = self.save().err().map(|e| e.to_string());
        Ok(Changes { unsaved, ..changes })
    }

    /// Keeps the release a verified standing pins. Whether the person is to be told: it is not this pledge's (`own`), and
    /// they were not told of it before. In memory that stands also when it cannot be saved.
    pub fn note_release(&self, pinned: Option<&str>, own: Option<&str>) -> bool {
        let (tell, changed) = {
            let Ok(mut p) = self.inner.lock() else { return false };
            let new = pinned.filter(|tag| Some(*tag) != own && !p.releases_told.iter().any(|told| told == tag));
            let changed = new.is_some() || p.client_release.as_deref() != pinned;
            if let Some(tag) = new {
                p.releases_told.push(tag.to_owned());
                let over = p.releases_told.len().saturating_sub(MAX_RELEASES_TOLD);
                p.releases_told.drain(..over);
            }
            p.client_release = pinned.map(str::to_owned);
            (new.is_some(), changed)
        };
        if changed && let Err(e) = self.save() {
            eprintln!("pledge: the release the site pins could not be kept: {e}");
        }
        tell
    }

    /// A revocation list the broker sent, unjudged: kept only if its form is right, its issuer is the TLS root's subject and its
    /// signature verifies under the root's key, and only if its `CRLNumber` is higher than the held list's (the held list counts
    /// only while it verifies under this root: after another root was set up it is nothing). In memory that stands also when it
    /// cannot be saved.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the file cannot be written; the list is held in memory all the same.
    pub fn take_tls_crl(&self, pem: &str, tls_root: &str) -> Result<CrlTaken> {
        use p_act::tls_crl::TlsCrl;
        let list = match TlsCrl::parse(pem).and_then(|l| l.verify_under(tls_root).map(|()| l)) {
            Ok(list) => list,
            Err(e) => return Ok(CrlTaken::Refused(e)),
        };
        {
            let mut p = self.inner.lock().map_err(|_| Error::Refused("poisoned".into()))?;
            let held =
                p.tls_crl.as_deref().and_then(|h| TlsCrl::parse(h).ok()).filter(|h| h.verify_under(tls_root).is_ok());
            if let Some(held) = held.filter(|h| h.number() >= list.number()) {
                return Ok(CrlTaken::NotNewer(list.number(), held.number()));
            }
            p.tls_crl = Some(list.to_pem());
        }
        self.save()?;
        Ok(CrlTaken::Kept)
    }

    /// The revocation list that is held, if it verifies under `tls_root` now.
    #[must_use]
    pub fn tls_crl(&self, tls_root: &str) -> Option<p_act::tls_crl::TlsCrl> {
        use p_act::tls_crl::TlsCrl;
        let held = self.get().tls_crl?;
        TlsCrl::parse(&held).ok().filter(|l| l.verify_under(tls_root).is_ok())
    }

    /// When the broker made the standing whose restrictions and groups are kept ("as of"), if one was kept. Only shown.
    #[must_use]
    pub fn as_of(&self) -> Option<String> {
        self.get().standing_at.clone()
    }

    /// Notes a withdrawal pledge made itself (not told yet), unless already noted.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if it cannot be saved.
    pub fn note_withdrawal(&self, delegation: &str) -> Result<()> {
        {
            let mut p = self.inner.lock().map_err(|_| Error::Refused("poisoned".into()))?;
            p.withdrawals.entry(delegation.to_owned()).or_insert(Withdrawal::NotTold);
        }
        self.save()
    }

    /// Sets where a withdrawal stands.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if it cannot be saved.
    pub fn set_withdrawal(&self, delegation: &str, state: Withdrawal) -> Result<()> {
        {
            let mut p = self.inner.lock().map_err(|_| Error::Refused("poisoned".into()))?;
            p.withdrawals.insert(delegation.to_owned(), state);
        }
        self.save()
    }

    /// The withdrawals the broker has not stored.
    #[must_use]
    pub fn unstored_withdrawals(&self) -> Vec<String> {
        self.get().withdrawals.into_iter().filter(|(_, s)| *s != Withdrawal::Stored).map(|(d, _)| d).collect()
    }

    /// Where a withdrawal stands, if pledge made one.
    #[must_use]
    pub fn withdrawal(&self, delegation: &str) -> Option<Withdrawal> {
        self.get().withdrawals.get(delegation).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestDir;

    /// Accepts every certificate; its role is its comment's part after the colon.
    const ALWAYS: &dyn Fn(&str) -> Option<String> = &|line| line.rsplit(':').next().map(str::to_owned);
    const NEVER: &dyn Fn(&str) -> Option<String> = &|_| None;

    fn state(dir: &TestDir) -> BrokerState {
        BrokerState::open(dir.path().join("broker-state.json"), ALWAYS).expect("open")
    }

    fn mode(dir: &TestDir) -> u32 {
        std::os::unix::fs::PermissionsExt::mode(
            &fs::metadata(dir.path().join("broker-state.json")).expect("meta").permissions(),
        ) & 0o777
    }

    #[test]
    fn a_standing_replaces_the_restrictions_and_the_absence_of_one_lifts_it() {
        let dir = TestDir::new("bstate");
        let s = state(&dir);
        let strings = |a: &[&str]| a.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        let changes = s
            .apply(
                &Applied {
                    blocked: true,
                    blocked_keys: &strings(&["SHA256:k"]),
                    withdrawn: &strings(&["SHA256:d"]),
                    certificates: &[],
                    groups: &strings(&["ops"]),
                    now: 100,
                    at: None,
                },
                ALWAYS,
            )
            .expect("apply");
        assert_eq!(
            changes,
            Changes {
                newly_blocked: true,
                newly_withdrawn: strings(&["SHA256:d"]),
                newly_blocked_keys: strings(&["SHA256:k"]),
                unsaved: None,
            }
        );
        assert!(s.is_blocked() && s.is_key_blocked("SHA256:k") && s.is_withdrawn("SHA256:d"));
        // The same again: no change. A newer one that no longer lists them lifts them.
        let again = s
            .apply(
                &Applied {
                    blocked: true,
                    blocked_keys: &strings(&["SHA256:k"]),
                    withdrawn: &strings(&["SHA256:d"]),
                    certificates: &[],
                    groups: &[],
                    now: 101,
                    at: None,
                },
                ALWAYS,
            )
            .expect("apply");
        assert_eq!(again, Changes::default());
        s.apply(
            &Applied {
                blocked: false,
                blocked_keys: &[],
                withdrawn: &[],
                certificates: &[],
                groups: &[],
                now: 102,
                at: None,
            },
            ALWAYS,
        )
        .expect("apply");
        assert!(!s.is_blocked() && !s.is_key_blocked("SHA256:k") && !s.is_withdrawn("SHA256:d"));
        assert_eq!(mode(&dir), 0o600);
    }

    #[test]
    fn a_restart_does_not_lift_a_restriction_and_certificates_are_verified_again() {
        let dir = TestDir::new("bstate-restart");
        let s = state(&dir);
        let cert = "ssh-ed25519-cert-v01@openssh.com AAAA jan:confirmed".to_owned();
        s.apply(
            &Applied {
                blocked: true,
                blocked_keys: &["SHA256:k".into()],
                withdrawn: &["SHA256:d".into()],
                certificates: std::slice::from_ref(&cert),
                groups: &["ops".into()],
                now: 100,
                at: None,
            },
            ALWAYS,
        )
        .expect("apply");
        assert_eq!(s.certificate_for("confirmed").as_deref(), Some(cert.as_str()));
        drop(s);
        let again = state(&dir);
        assert!(again.is_blocked() && again.is_withdrawn("SHA256:d") && again.is_key_blocked("SHA256:k"));
        assert_eq!(again.get().groups_as_of, Some(100), "groups come back marked as of when");
        drop(again);
        // A certificate that no longer verifies is dropped (and the file says so); the restrictions stay.
        let dropped = BrokerState::open(dir.path().join("broker-state.json"), NEVER).expect("open");
        assert!(dropped.certificate_for("confirmed").is_none());
        assert!(dropped.is_blocked());
        let reread = state(&dir);
        assert!(reread.get().certificates.is_empty(), "written without it");
    }

    #[test]
    fn a_certificate_that_does_not_verify_is_not_kept_from_a_standing() {
        let dir = TestDir::new("bstate-cert");
        let s = state(&dir);
        let lines = ["a AAAA jan:confirmed".to_owned(), "b AAAA jan:automatic".to_owned()];
        s.apply(
            &Applied {
                blocked: false,
                blocked_keys: &[],
                withdrawn: &[],
                certificates: &lines,
                groups: &[],
                now: 1,
                at: None,
            },
            &|line| line.starts_with('b').then(|| "automatic".to_owned()),
        )
        .expect("apply");
        assert!(s.certificate_for("confirmed").is_none());
        assert!(s.certificate_for("automatic").is_some());
    }

    #[test]
    fn the_file_is_refused_whole_not_read_in_part() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("bstate-bad");
        let path = dir.path().join("broker-state.json");
        for (what, text, mode) in [
            ("an unknown member", r#"{"v":1,"surprise":true}"#, 0o600),
            ("a version that is not 1", r#"{"v":2}"#, 0o600),
            ("not an object", "[]", 0o600),
            ("a member twice", r#"{"v":1,"blocked":false,"blocked":true}"#, 0o600),
            ("a file others can write", r#"{"v":1}"#, 0o666),
        ] {
            fs::write(&path, text).expect("write");
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("chmod");
            assert!(matches!(BrokerState::open(path.clone(), ALWAYS), Err(Error::Corrupt { .. })), "{what}");
        }
    }

    #[test]
    fn withdrawals_are_noted_and_followed_until_the_broker_stores_them() {
        let dir = TestDir::new("bstate-w");
        let s = state(&dir);
        s.note_withdrawal("SHA256:a").expect("note");
        s.note_withdrawal("SHA256:b").expect("note");
        s.set_withdrawal("SHA256:a", Withdrawal::InForce).expect("set");
        assert_eq!(s.unstored_withdrawals(), ["SHA256:a", "SHA256:b"]);
        s.set_withdrawal("SHA256:a", Withdrawal::Stored).expect("set");
        s.note_withdrawal("SHA256:a").expect("noting again changes nothing");
        assert_eq!(s.withdrawal("SHA256:a"), Some(Withdrawal::Stored));
        assert_eq!(s.unstored_withdrawals(), ["SHA256:b"]);
        assert_eq!(Withdrawal::InForce.words(), "not stored yet");
    }
}
