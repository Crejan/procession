//! `<service> setup`: the service's key and its certificate, made with `ssh-keygen`.
//! It is the same command for the first time and for every renewal: it **keeps the
//! service's key and replaces the certificate** (30 days). A root timer on the host
//! runs it with no arguments once 20 of the 30 days have passed (`SPEC.md`, "The two
//! parts"; `doc/approvals.md`, section 7). In a site the provisioning runs it once as
//! root; the service itself never reads the host key.
//!
//! `--if-due` is the form the daily timer runs: it does nothing while more than 10 of the 30 days
//! remain, and renews otherwise, or at once when there is no certificate, the key changed or another
//! key than the host key issued the certificate. A failed renewal is an error, so the timer's unit shows
//! as failed and the next day tries again. Which key the host key is, it reads from the public half
//! beside it, `<host key>.pub`. A run without that is an error: nothing is then called not due, and what
//! is due for another reason is renewed all the same.
//!
//! The certificate is replaced by a rename, so the service, which reads it on every
//! signature (`ssh-keygen -Y sign` is given the certificate file), sees the old one or
//! the new one and never half of one, and needs no restart. A renewal that fails leaves
//! the old certificate as it was; a first run that fails leaves no key behind.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Stdio;

use crate::sign::{Fingerprint, PublicKey};

/// How long a certificate is valid, as `ssh-keygen -V`.
/// How long a service certificate is valid, as `ssh-keygen -V` writes it.
pub const VALIDITY: &str = "+30d";

/// Renew when this many days or fewer remain.
pub const RENEW_WHEN_DAYS_LEFT: i64 = 10;

/// What `run` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    /// A key and a certificate were made.
    Made,
    /// The key was kept and the certificate replaced.
    Renewed,
}

/// Why a renewal is due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    NoKey,
    PublicKeyMissing,
    NoCertificate,
    /// The certificate is there and cannot be read.
    Unreadable(String),
    /// The certificate certifies another key than the service's.
    KeyChanged,
    /// Another key than the host key issued the certificate.
    HostKeyChanged,
    /// The certificate has no end: not one this makes.
    NoEnd,
    /// Seconds left (negative once it has ended): not more than ten days.
    Remaining(i64),
}

/// Whether a renewal is due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Due {
    /// More than ten days remain: seconds left.
    No(i64),
    Yes(Reason),
    /// It would be no, but whether the host key issued the certificate cannot be told: why.
    Unknown(String),
}

/// What is found in the directory of the key and the certificate, and beside the host key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The host key, by its public half: why not, if that is missing or not a public key this reads.
    pub host_key: Result<Fingerprint, String>,
    /// The service's public key bytes: `None` if there is no key (or no public half).
    pub key: Option<Result<Vec<u8>, Reason>>,
    /// The certificate: `None` if absent.
    pub certificate: Option<Result<crate::service::certificate::Facts, String>>,
}

/// The rule: nothing while **more than** ten days remain; a renewal otherwise, and at once when there
/// is no key, no certificate, one that cannot be read or has no end, one for another key, or one by another key than
/// the host key. Where the host key is not known it is never no.
#[must_use]
pub fn decide(found: &Found, now: i64) -> Due {
    match (&found.key, &found.certificate) {
        (None, _) => Due::Yes(Reason::NoKey),
        (Some(Err(reason)), _) => Due::Yes(reason.clone()),
        (Some(Ok(_)), None) => Due::Yes(Reason::NoCertificate),
        (Some(Ok(_)), Some(Err(why))) => Due::Yes(Reason::Unreadable(why.clone())),
        (Some(Ok(key)), Some(Ok(cert))) => {
            if &cert.subject != key {
                return Due::Yes(Reason::KeyChanged);
            }
            if found.host_key.as_ref().is_ok_and(|host_key| *host_key != cert.issuer) {
                return Due::Yes(Reason::HostKeyChanged);
            }
            let Ok(end) = i64::try_from(cert.valid_before) else { return Due::Yes(Reason::NoEnd) };
            if cert.valid_before == u64::MAX {
                return Due::Yes(Reason::NoEnd);
            }
            let left = end - now;
            if left <= RENEW_WHEN_DAYS_LEFT * 86_400 {
                return Due::Yes(Reason::Remaining(left));
            }
            match &found.host_key {
                Ok(_) => Due::No(left),
                Err(why) => Due::Unknown(why.clone()),
            }
        }
    }
}

/// Looks at the key and the certificate in `out`, and at the public half of `host_key`. The host key itself is not read.
#[must_use]
pub fn inspect(host_key: &Path, out: &Path) -> Found {
    let (key, public, cert) = (out.join("service-key"), out.join("service-key.pub"), out.join("service-key-cert.pub"));
    let key_found = if !key.exists() {
        None
    } else {
        Some(match std::fs::read_to_string(&public) {
            Err(_) => Err(Reason::PublicKeyMissing),
            Ok(text) => crate::service::certificate::ed25519_public(&text).map_err(Reason::Unreadable),
        })
    };
    let certificate = cert.exists().then(|| {
        std::fs::read_to_string(&cert)
            .map_err(|e| e.to_string())
            .and_then(|text| crate::service::certificate::facts(text.trim()))
    });
    Found { host_key: public_half(host_key), key: key_found, certificate }
}

/// The host key as the file beside it has it, `<host key>.pub`.
fn public_half(host_key: &Path) -> Result<Fingerprint, String> {
    let mut name = host_key.as_os_str().to_owned();
    name.push(".pub");
    let file = Path::new(&name);
    std::fs::read_to_string(file)
        .map_err(|e| e.to_string())
        .and_then(|line| PublicKey::parse(&line).map_err(|e| e.to_string()))
        .map(|key| key.fingerprint())
        .map_err(|why| {
            format!("cannot tell whether the host key issued the certificate, its public half {}: {why}", path(file))
        })
}

/// What `run_if_due` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IfDue {
    /// Nothing: the whole days left.
    NotDue(i64),
    Did(Done, Reason),
}

/// The renewing form: `run` only when [`decide`] says it is due.
///
/// # Errors
/// What `run` says; a failed renewal is an error and the old certificate stays. A public half of the host key that is
/// missing or cannot be read, also after a renewal that was due for another reason.
pub fn run_if_due(host_key: &Path, host: &str, out: &Path, now: i64, service: &str) -> Result<IfDue, String> {
    let found = inspect(host_key, out);
    match decide(&found, now) {
        Due::No(left) => Ok(IfDue::NotDue(left.div_euclid(86_400))),
        Due::Unknown(why) => Err(why),
        Due::Yes(reason) => {
            let done = run(host_key, host, out, service)?;
            match found.host_key {
                Ok(_) => Ok(IfDue::Did(done, reason)),
                Err(why) => Err(format!("the certificate was made ({reason:?}), but the next run {why}")),
            }
        }
    }
}

/// Makes `<out>/service-key` if it is not there, and replaces
/// `<out>/service-key-cert.pub` with a new certificate of `host_key` for
/// `probe@<host>`.
///
/// # Errors
/// What `ssh-keygen` said, or why a file could not be prepared.
pub fn run(host_key: &Path, host: &str, out: &Path, service: &str) -> Result<Done, String> {
    // Before anything is made or changed: a program that cannot be trusted is refused with its reason.
    system_keygen()?;
    let principal = format!("{service}@{host}");
    let created = !out.exists();
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    if created {
        // Not the umask's (0775 under 0002): a directory that holds a key and its certificate.
        std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    let (key, public, cert) = (out.join("service-key"), out.join("service-key.pub"), out.join("service-key-cert.pub"));
    let made = !key.exists();
    if made {
        keygen(&["-q", "-t", "ed25519", "-N", "", "-C", &principal, "-f", &path(&key)])?;
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    } else if !public.exists() {
        // The private half is there; the public half is derived from it.
        let derived = keygen_output(&["-y", "-f", &path(&key)])?;
        std::fs::write(&public, derived).map_err(|e| format!("{}: {e}", public.display()))?;
        std::fs::set_permissions(&public, std::fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
    }
    let issued = issue(host_key, &principal, out, &public, &cert, &key);
    if let (Err(_), true) = (&issued, made) {
        // A first run that failed leaves nothing half made.
        let _ = std::fs::remove_file(&key);
        let _ = std::fs::remove_file(&public);
    }
    issued?;
    Ok(if made { Done::Made } else { Done::Renewed })
}

/// Signs a copy of the public key in a directory of its own, and renames the certificate into place.
fn issue(host_key: &Path, principal: &str, out: &Path, public: &Path, cert: &Path, key: &Path) -> Result<(), String> {
    let work = out.join(format!(".renew-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let result = (|| {
        let staged = work.join("service-key.pub");
        std::fs::copy(public, &staged).map_err(|e| e.to_string())?;
        // The principal is the one the request's signature is verified under
        // (`approval-formats.md`, section 7); `-O clear`: no login extension.
        keygen(&[
            "-q",
            "-s",
            &path(host_key),
            "-I",
            principal,
            "-n",
            principal,
            "-V",
            VALIDITY,
            "-O",
            "clear",
            &path(&staged),
        ])?;
        let fresh = work.join("service-key-cert.pub");
        // The new certificate belongs to whoever the key belongs to (the service's account, after a chown),
        // and is readable by it.
        let owner = key.metadata().map_err(|e| e.to_string())?;
        std::fs::set_permissions(&fresh, std::fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
        // Not root's to keep: a failure to give it to the key's owner is not fatal on a host where this is not root.
        let _ = std::os::unix::fs::chown(&fresh, Some(owner.uid()), Some(owner.gid()));
        std::fs::rename(&fresh, cert).map_err(|e| format!("{}: {e}", cert.display()))
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn path(p: &Path) -> String {
    p.display().to_string()
}

/// The most of ssh-keygen's own words shown to the operator, in characters of the escaped text.
const MAX_KEYGEN_WORDS_CHARS: usize = 512;

fn keygen(args: &[&str]) -> Result<(), String> {
    keygen_output(args).map(|_| ())
}

/// The system's `ssh-keygen`, or why it cannot be used: the fixed `/usr/bin/ssh-keygen`, it and every directory above
/// it owned by root and not writable by group or others, OpenSSH 8.9 or later, started with a cleared environment
/// (`crate::keygen`). Not the one `PATH` would find.
///
/// # Errors
/// What is wrong, in words that name the path and the reason.
pub fn system_keygen() -> Result<&'static crate::keygen::Keygen, String> {
    crate::keygen::Keygen::system().map_err(|e| format!("ssh-keygen cannot be used: {e}"))
}

fn keygen_output(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = system_keygen()?
        .command()
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run ssh-keygen: {e}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        // What the program said goes to an operator at a terminal, so it is escaped and bounded, with the status (the rule for
        // text from a program that was run); it is never copied raw.
        let said = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "ssh-keygen failed ({}): {}",
            output.status,
            p_ermit::text::escape_clipped(said.trim(), MAX_KEYGEN_WORDS_CHARS).text
        ))
    }
}

/// What to tell the person who ran it. `command` is how the service's setup is run (`probe setup`).
#[must_use]
pub fn note(done: Done, command: &str) -> String {
    match done {
        Done::Made => format!(
            "Made the service's key and a certificate for it from the host key, valid 30 days. A root timer renews it: `{command}` again, with no arguments, once 20 days have passed (the runbook has the unit files)."
        ),
        Done::Renewed => {
            "Kept the service's key and replaced its certificate with a new one from the host key, valid 30 days."
                .to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::certificate::days_left;

    fn host_key(dir: &Path) -> std::path::PathBuf {
        let key = dir.join("host");
        keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", &path(&key)]).unwrap();
        key
    }

    fn now() -> i64 {
        crate::Timestamp::now().unwrap().unix()
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn the_first_run_makes_a_key_and_a_certificate_of_thirty_days_for_the_service_principal() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let host = host_key(&dir);
        let out = dir.join("probe");
        assert_eq!(run(&host, "a.example", &out, "probe"), Ok(Done::Made));
        assert_eq!(files(&out), ["service-key", "service-key-cert.pub", "service-key.pub"], "no leftover of the work");
        assert_eq!(std::fs::metadata(out.join("service-key")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(out.join("service-key-cert.pub")).unwrap().permissions().mode() & 0o777, 0o644);
        assert!(matches!(days_left(&out.join("service-key-cert.pub"), now()), Ok(Some(29 | 30))));
        let listed = keygen_output(&["-L", "-f", &path(&out.join("service-key-cert.pub"))]).unwrap();
        assert!(String::from_utf8_lossy(&listed).contains("probe@a.example"));
    }

    #[test]
    fn the_second_run_keeps_the_key_and_replaces_the_certificate() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let host = host_key(&dir);
        let out = dir.join("probe");
        run(&host, "a.example", &out, "probe").unwrap();
        let (key, public, cert) = (
            std::fs::read(out.join("service-key")).unwrap(),
            std::fs::read(out.join("service-key.pub")).unwrap(),
            std::fs::read(out.join("service-key-cert.pub")).unwrap(),
        );
        assert_eq!(run(&host, "a.example", &out, "probe"), Ok(Done::Renewed));
        assert_eq!(std::fs::read(out.join("service-key")).unwrap(), key, "the key is kept");
        assert_eq!(std::fs::read(out.join("service-key.pub")).unwrap(), public);
        assert_ne!(std::fs::read(out.join("service-key-cert.pub")).unwrap(), cert, "the certificate is new");
        assert_eq!(files(&out), ["service-key", "service-key-cert.pub", "service-key.pub"]);
        // Same command, run once more with the public half gone: derived from the private key.
        std::fs::remove_file(out.join("service-key.pub")).unwrap();
        assert_eq!(run(&host, "a.example", &out, "probe"), Ok(Done::Renewed));
        assert_eq!(std::fs::read(out.join("service-key.pub")).unwrap(), public);
    }

    #[test]
    fn a_signer_made_before_the_renewal_signs_with_the_new_certificate_and_no_restart() {
        use crate::sign::{Signer, sign_call, signature_certificate};
        use crate::{Call, CallContent, CallId, ServiceId, Timestamp};
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let host = host_key(&dir);
        let out = dir.join("probe");
        run(&host, "a.example", &out, "probe").unwrap();
        // An old certificate that ends soon, in its place: as if 20 days had passed.
        let old = out.join("service-key-cert.pub");
        let staged = dir.join("short");
        std::fs::create_dir(&staged).unwrap();
        std::fs::copy(out.join("service-key.pub"), staged.join("service-key.pub")).unwrap();
        keygen(&[
            "-q",
            "-s",
            &path(&host),
            "-I",
            "probe@a.example",
            "-n",
            "probe@a.example",
            "-V",
            "+2d",
            "-O",
            "clear",
            &path(&staged.join("service-key.pub")),
        ])
        .unwrap();
        std::fs::copy(staged.join("service-key-cert.pub"), &old).unwrap();
        let signer = Signer::certified(out.join("service-key")).unwrap();
        let call = Call::compose(&CallContent {
            id: CallId::parse("3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a11").unwrap(),
            deadline: Timestamp::from_unix(now() + 60).unwrap(),
            service: ServiceId { host: "a.example".into(), name: "probe".into() },
            action: "sys kit".into(),
            params: vec![],
            claim: None,
        })
        .unwrap();
        let before = signature_certificate(&sign_call(&signer, &call).unwrap()).unwrap().valid_before;
        run(&host, "a.example", &out, "probe").unwrap();
        let after = signature_certificate(&sign_call(&signer, &call).unwrap()).unwrap().valid_before;
        assert!(after > before + 20 * 86_400, "{before} -> {after}: the old signer used the new certificate");
    }

    #[test]
    fn a_renewal_that_fails_leaves_the_old_certificate_and_a_first_run_that_fails_leaves_no_key() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let host = host_key(&dir);
        let out = dir.join("probe");
        run(&host, "a.example", &out, "probe").unwrap();
        let cert = std::fs::read(out.join("service-key-cert.pub")).unwrap();
        let error = run(&dir.join("no-such-host-key"), "a.example", &out, "probe").unwrap_err();
        assert!(error.contains("ssh-keygen"), "{error}");
        assert_eq!(std::fs::read(out.join("service-key-cert.pub")).unwrap(), cert);
        assert_eq!(files(&out), ["service-key", "service-key-cert.pub", "service-key.pub"], "no leftover of the work");
        let fresh = dir.join("fresh");
        assert!(run(&dir.join("no-such-host-key"), "a.example", &fresh, "probe").is_err());
        assert_eq!(files(&fresh), Vec::<String>::new(), "nothing half made");
    }

    #[test]
    fn what_the_person_is_told_differs_for_a_renewal() {
        assert!(
            note(Done::Made, "probe setup").contains("20 days")
                && note(Done::Made, "probe setup").contains("`probe setup` again")
        );
        assert!(note(Done::Renewed, "probe setup").contains("Kept the service's key"));
    }

    // ---- the due rule, branch by branch ----------------------------------------------------

    fn cert_facts(subject: &[u8], ends_in: i64, now: i64) -> Found {
        let host_key = Fingerprint::of_blob(b"host key");
        Found {
            host_key: Ok(host_key.clone()),
            key: Some(Ok(b"key".to_vec())),
            certificate: Some(Ok(crate::service::certificate::Facts {
                valid_before: u64::try_from(now + ends_in).unwrap(),
                subject: subject.to_vec(),
                issuer: host_key,
            })),
        }
    }

    #[test]
    fn the_due_rule_does_nothing_while_more_than_ten_days_remain() {
        const DAY: i64 = 86_400;
        let now = 1_800_000_000;
        assert_eq!(decide(&cert_facts(b"key", 30 * DAY, now), now), Due::No(30 * DAY));
        assert_eq!(decide(&cert_facts(b"key", 20 * DAY, now), now), Due::No(20 * DAY));
        assert_eq!(decide(&cert_facts(b"key", 10 * DAY + 1, now), now), Due::No(10 * DAY + 1), "more than ten days");
        // Ten days or fewer: renew. Exactly ten is not "more than ten".
        assert_eq!(decide(&cert_facts(b"key", 10 * DAY, now), now), Due::Yes(Reason::Remaining(10 * DAY)));
        assert_eq!(decide(&cert_facts(b"key", 9 * DAY, now), now), Due::Yes(Reason::Remaining(9 * DAY)));
        assert_eq!(decide(&cert_facts(b"key", 1, now), now), Due::Yes(Reason::Remaining(1)));
        assert_eq!(decide(&cert_facts(b"key", 0, now), now), Due::Yes(Reason::Remaining(0)));
        assert_eq!(decide(&cert_facts(b"key", -5 * DAY, now), now), Due::Yes(Reason::Remaining(-5 * DAY)), "ended");
    }

    #[test]
    fn the_due_rule_renews_at_once_without_a_key_a_certificate_a_readable_one_or_for_the_key() {
        let now = 1_800_000_000;
        let good = cert_facts(b"key", 30 * 86_400, now);
        assert_eq!(decide(&Found { key: None, ..good.clone() }, now), Due::Yes(Reason::NoKey));
        assert_eq!(
            decide(&Found { key: Some(Err(Reason::PublicKeyMissing)), ..good.clone() }, now),
            Due::Yes(Reason::PublicKeyMissing)
        );
        assert_eq!(decide(&Found { certificate: None, ..good.clone() }, now), Due::Yes(Reason::NoCertificate));
        assert_eq!(
            decide(&Found { certificate: Some(Err("junk".into())), ..good }, now),
            Due::Yes(Reason::Unreadable("junk".into()))
        );
        assert_eq!(
            decide(&cert_facts(b"another key", 30 * 86_400, now), now),
            Due::Yes(Reason::KeyChanged),
            "the key changed"
        );
        let mut endless = cert_facts(b"key", 0, now);
        endless.certificate.as_mut().unwrap().as_mut().unwrap().valid_before = u64::MAX;
        assert_eq!(decide(&endless, now), Due::Yes(Reason::NoEnd));
    }

    #[test]
    fn the_due_rule_renews_at_once_what_another_key_issued_and_is_never_no_where_the_host_key_is_not_known() {
        const DAY: i64 = 86_400;
        let now = 1_800_000_000;
        let facts = |host_key, ends_in| Found { host_key, ..cert_facts(b"key", ends_in, now) };
        let another = || Ok(Fingerprint::of_blob(b"another"));
        assert_eq!(decide(&facts(another(), 30 * DAY), now), Due::Yes(Reason::HostKeyChanged));
        let unknown = || Err("gone".to_owned());
        assert_eq!(decide(&facts(unknown(), 30 * DAY), now), Due::Unknown("gone".into()));
        assert_eq!(decide(&facts(unknown(), DAY), now), Due::Yes(Reason::Remaining(DAY)), "due for another reason");
    }

    // ---- on files, with a real ssh-keygen ----------------------------------------------------

    /// Replaces the certificate by one that ends in `validity` (`ssh-keygen -V`), for the same key.
    fn certify(dir: &Path, host: &Path, out: &Path, validity: &str) {
        let staged = dir.join("staged");
        let _ = std::fs::remove_dir_all(&staged);
        std::fs::create_dir(&staged).unwrap();
        std::fs::copy(out.join("service-key.pub"), staged.join("service-key.pub")).unwrap();
        keygen(&[
            "-q",
            "-s",
            &path(host),
            "-I",
            "probe@a.example",
            "-n",
            "probe@a.example",
            "-V",
            validity,
            "-O",
            "clear",
            &path(&staged.join("service-key.pub")),
        ])
        .unwrap();
        std::fs::copy(staged.join("service-key-cert.pub"), out.join("service-key-cert.pub")).unwrap();
    }

    #[test]
    fn if_due_on_files_does_nothing_when_not_due_and_renews_when_due() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let host = host_key(&dir);
        let out = dir.join("probe");
        // Nothing there: made.
        assert!(matches!(
            run_if_due(&host, "a.example", &out, now(), "probe"),
            Ok(IfDue::Did(Done::Made, Reason::NoKey))
        ));
        // A fresh certificate: nothing is touched.
        let before =
            (std::fs::read(out.join("service-key")).unwrap(), std::fs::read(out.join("service-key-cert.pub")).unwrap());
        assert!(matches!(run_if_due(&host, "a.example", &out, now(), "probe"), Ok(IfDue::NotDue(29 | 30))));
        assert_eq!(
            (std::fs::read(out.join("service-key")).unwrap(), std::fs::read(out.join("service-key-cert.pub")).unwrap()),
            before
        );
        // 11 days left: not due. 9 days left: due, the key kept, the certificate new and good for 30 days.
        certify(&dir, &host, &out, "+11d");
        assert!(matches!(run_if_due(&host, "a.example", &out, now(), "probe"), Ok(IfDue::NotDue(10 | 11))));
        certify(&dir, &host, &out, "+9d");
        let (key, old) =
            (std::fs::read(out.join("service-key")).unwrap(), std::fs::read(out.join("service-key-cert.pub")).unwrap());
        assert!(matches!(
            run_if_due(&host, "a.example", &out, now(), "probe"),
            Ok(IfDue::Did(Done::Renewed, Reason::Remaining(_)))
        ));
        assert_eq!(std::fs::read(out.join("service-key")).unwrap(), key);
        assert_ne!(std::fs::read(out.join("service-key-cert.pub")).unwrap(), old);
        assert!(matches!(
            crate::service::certificate::days_left(&out.join("service-key-cert.pub"), now()),
            Ok(Some(29 | 30))
        ));
        // An ended certificate, a certificate that is junk, none: due.
        certify(&dir, &host, &out, "20200101Z:20200102Z");
        assert!(
            matches!(run_if_due(&host, "a.example", &out, now(), "probe"), Ok(IfDue::Did(Done::Renewed, Reason::Remaining(left))) if left < 0)
        );
        std::fs::write(out.join("service-key-cert.pub"), "junk").unwrap();
        assert!(matches!(
            run_if_due(&host, "a.example", &out, now(), "probe"),
            Ok(IfDue::Did(Done::Renewed, Reason::Unreadable(_)))
        ));
        std::fs::remove_file(out.join("service-key-cert.pub")).unwrap();
        assert!(matches!(
            run_if_due(&host, "a.example", &out, now(), "probe"),
            Ok(IfDue::Did(Done::Renewed, Reason::NoCertificate))
        ));
    }

    #[test]
    fn what_ssh_keygen_says_when_it_fails_is_escaped_bounded_and_comes_with_its_status() {
        // The program echoes the path it could not read, with a control character and a bidirectional mark in it.
        let error = keygen(&["-y", "-f", "/nonexistent/dir\u{85}x\u{202e}y"]).unwrap_err();
        assert!(error.starts_with("ssh-keygen failed (exit status: "), "{error}");
        assert!(p_ermit::text::check(&error).is_ok(), "{error:?}");
        assert!(error.chars().count() < 100 + MAX_KEYGEN_WORDS_CHARS, "{error}");
    }

    #[test]
    fn if_due_renews_at_once_when_the_key_changed_and_a_failed_renewal_is_an_error_that_keeps_the_old_certificate() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let host = host_key(&dir);
        let out = dir.join("probe");
        run(&host, "a.example", &out, "probe").unwrap();
        // The service's key is replaced (and its public half): the certificate is for the old one.
        let other = dir.join("other");
        keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", &path(&other)]).unwrap();
        std::fs::copy(&other, out.join("service-key")).unwrap();
        std::fs::copy(dir.join("other.pub"), out.join("service-key.pub")).unwrap();
        assert!(matches!(
            run_if_due(&host, "a.example", &out, now(), "probe"),
            Ok(IfDue::Did(Done::Renewed, Reason::KeyChanged))
        ));
        assert!(matches!(decide(&inspect(&host, &out), now()), Due::No(_)), "the new certificate is for the new key");
        // Due, and the host key cannot be read: an error, the old certificate stays.
        certify(&dir, &host, &out, "+3d");
        let old = std::fs::read(out.join("service-key-cert.pub")).unwrap();
        let error = run_if_due(&dir.join("no-such-host-key"), "a.example", &out, now(), "probe").unwrap_err();
        assert!(error.contains("ssh-keygen"), "{error}");
        assert_eq!(std::fs::read(out.join("service-key-cert.pub")).unwrap(), old);
    }

    #[test]
    fn if_due_renews_at_once_after_the_host_key_was_replaced_and_not_again() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let host = host_key(&dir);
        let out = dir.join("probe");
        let if_due = || run_if_due(&host, "a.example", &out, now(), "probe");
        let key = || ["service-key", "service-key.pub"].map(|name| std::fs::read(out.join(name)).unwrap());
        run(&host, "a.example", &out, "probe").unwrap();
        assert!(matches!(if_due(), Ok(IfDue::NotDue(29 | 30))), "by this host key");
        for file in ["host", "host.pub"] {
            std::fs::remove_file(dir.join(file)).unwrap();
        }
        assert_eq!(host_key(&dir), host, "another key under the same name");
        let before = key();
        assert_eq!(if_due(), Ok(IfDue::Did(Done::Renewed, Reason::HostKeyChanged)));
        assert_eq!(key(), before, "the service's key is kept");
        let line = std::fs::read_to_string(out.join("service-key-cert.pub")).unwrap();
        let issuer = crate::sign::certificate_issuer(line.trim()).unwrap();
        assert_eq!(issuer, PublicKey::read(&dir.join("host.pub")).unwrap().fingerprint());
        assert!(matches!(if_due(), Ok(IfDue::NotDue(29 | 30))), "by the new host key");
    }

    #[test]
    fn if_due_without_the_host_keys_public_half_is_an_error_and_renews_what_is_due_all_the_same() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        // The public half is the whole name with `.pub` behind it.
        let (host, public) = (dir.join("host.key"), dir.join("host.key.pub"));
        std::fs::rename(host_key(&dir), &host).unwrap();
        let out = dir.join("probe");
        let error = || run_if_due(&host, "a.example", &out, now(), "probe").unwrap_err();
        let certificate = || std::fs::read(out.join("service-key-cert.pub")).unwrap();
        run(&host, "a.example", &out, "probe").unwrap();
        let fresh = certificate();
        let cannot_tell =
            format!("cannot tell whether the host key issued the certificate, its public half {}: ", path(&public));
        assert!(error().starts_with(&cannot_tell), "missing: {}", error());
        std::fs::write(&public, "ssh-ed25519 AAAA").unwrap();
        assert!(error().starts_with(&cannot_tell), "not a public key: {}", error());
        assert_eq!(certificate(), fresh, "nothing was touched");
        certify(&dir, &host, &out, "+3d");
        let old = certificate();
        let said = error();
        assert!(said.starts_with("the certificate was made (Remaining(") && said.contains(&cannot_tell), "{said}");
        assert_ne!(certificate(), old, "renewed");
        std::fs::rename(dir.join("host.pub"), &public).unwrap();
        assert!(matches!(run_if_due(&host, "a.example", &out, now(), "probe"), Ok(IfDue::NotDue(29 | 30))));
    }
}
