//! How long the service's certificate has left: read from the certificate line
//! itself (`<type> <base64> [comment]`), so that `sys kit` needs no program on a
//! host that is not well.

/// A warning when fewer days than this are left (`doc/approvals.md`, section 7).
pub const WARN_BELOW_DAYS: i64 = 5;

/// What a certificate line says that matters here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// When it ends, in seconds since the epoch (`u64::MAX`: never).
    pub valid_before: u64,
    /// The wire form of the key it certifies (what [`ed25519_public`] gives for the same key).
    pub subject: Vec<u8>,
    /// The key the certificate says issued it: a claim, its signature is not verified here.
    pub issuer: crate::sign::Fingerprint,
}

/// Reads a certificate line **with p-act's own certificate reader** (`sign::certificate_from_blob`: the one parser of an
/// SSH certificate; it refuses what is cut short, has bytes after its signature, or is not one of the key types of the
/// system).
///
/// # Errors
/// Why the line is not a certificate this reads.
pub fn facts(line: &str) -> Result<Facts, String> {
    let blob = crate::sign::certificate_line_blob(line).map_err(|e| e.to_string())?;
    let cert = crate::sign::certificate_from_blob(&blob).map_err(|e| e.to_string())?;
    Ok(Facts { valid_before: cert.valid_before, subject: cert.key_blob, issuer: cert.issuer })
}

/// When the certificate in `line` ends, in seconds since the epoch.
///
/// # Errors
/// Why the line is not a certificate this reads.
pub fn valid_before(line: &str) -> Result<u64, String> {
    facts(line).map(|f| f.valid_before)
}

/// The wire form of the key on a public key line (`ssh-ed25519 <base64> [comment]`), the same bytes a certificate for that
/// key carries as the key it certifies. Ed25519 only: the service's key is one. Read with `PublicKey::parse`.
///
/// # Errors
/// Why the line is not an Ed25519 public key.
pub fn ed25519_public(line: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let mut words = line.split_whitespace();
    let (kind, data) = (words.next().ok_or("empty")?, words.next().ok_or("no key data")?);
    if kind != "ssh-ed25519" {
        return Err(format!("`{}` is not an Ed25519 public key", p_ermit::text::escape_clipped(kind, 64).text));
    }
    let key = crate::sign::PublicKey::parse(&format!("{kind} {data}")).map_err(|e| e.to_string())?;
    let shown = key.to_string();
    let encoded = shown.split(' ').nth(1).ok_or("no key data")?;
    base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| "the key data is not base64".to_owned())
}

/// The whole days left of the certificate in the file at `path` at `now` (seconds since the
/// epoch): negative once it has ended. `None` if it has no end.
///
/// # Errors
/// Why the file cannot be read or is not a certificate this reads.
pub fn days_left(path: &std::path::Path, now: i64) -> Result<Option<i64>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let end = valid_before(text.trim())?;
    if end == u64::MAX {
        return Ok(None);
    }
    let end = i64::try_from(end).map_err(|_| "the end is out of range")?;
    Ok(Some((end - now).div_euclid(86_400)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn keygen(args: &[&str]) {
        let out = Command::new("ssh-keygen").args(args).stdin(Stdio::null()).output().expect("ssh-keygen");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    fn certificate(dir: &std::path::Path, kind: &[&str], validity: &str) -> std::path::PathBuf {
        let (ca, key) = (dir.join("ca"), dir.join("key"));
        for file in [&ca, &key] {
            let mut args = vec!["-q", "-N", "", "-C", ""];
            args.extend(kind);
            args.extend(["-f", file.to_str().unwrap()]);
            keygen(&args);
        }
        keygen(&[
            "-q",
            "-s",
            ca.to_str().unwrap(),
            "-I",
            "x",
            "-n",
            "x",
            "-V",
            validity,
            "-O",
            "clear",
            dir.join("key.pub").to_str().unwrap(),
        ]);
        dir.join("key-cert.pub")
    }

    fn now() -> i64 {
        crate::Timestamp::now().unwrap().unix()
    }

    #[test]
    fn the_days_left_are_read_from_the_certificate_for_both_key_types() {
        for kind in [&["-t", "ed25519"][..], &["-t", "ecdsa", "-b", "256"]] {
            for (validity, lo, hi) in
                [("+30d", 29, 30), ("+3d", 2, 3), ("+10h", 0, 0), ("20200101Z:20200102Z", -9999, -1)]
            {
                let guard = tempfile::tempdir().unwrap();
                let dir = guard.path().to_path_buf();
                let path = certificate(&dir, kind, validity);
                let days = days_left(&path, now()).unwrap().unwrap();
                assert!((lo..=hi).contains(&days), "{kind:?} {validity}: {days}");
            }
        }
    }

    #[test]
    fn the_certificate_is_read_by_the_one_reader_so_its_subject_is_the_public_keys_wire_form_and_trailing_bytes_are_refused()
     {
        use base64::Engine as _;
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let path = certificate(&dir, &["-t", "ed25519"], "+30d");
        let line = std::fs::read_to_string(&path).unwrap();
        let public = std::fs::read_to_string(dir.join("key.pub")).unwrap();
        let facts = facts(line.trim()).unwrap();
        assert_eq!(facts.subject, ed25519_public(public.trim()).unwrap(), "the same bytes for the same key");
        // What p-act's reader refuses and the old one in this file did not: bytes after the signature.
        let mut words = line.trim().splitn(3, ' ');
        let (kind, b64) = (words.next().unwrap(), words.next().unwrap());
        let mut blob = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
        blob.push(0);
        let padded = format!("{kind} {}", base64::engine::general_purpose::STANDARD.encode(&blob));
        assert!(valid_before(&padded).unwrap_err().contains("after its signature"), "{padded}");
        // A public key with a comment still reads; one that is not Ed25519 says so without echoing what it is raw.
        assert!(ed25519_public(&format!("{} a comment", public.trim())).is_ok());
        let e = ed25519_public("ecdsa\u{85}x AAAA").unwrap_err();
        assert!(p_ermit::text::check(&e).is_ok() && e.contains("not an Ed25519"), "{e}");
    }

    #[test]
    fn what_is_not_a_certificate_this_reads_is_said_so() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        assert!(valid_before("").is_err());
        assert!(valid_before("ssh-ed25519 AAAA").is_err());
        assert!(valid_before("ssh-ed25519-cert-v01@openssh.com !!!").is_err());
        let plain = dir.join("plain");
        keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", plain.to_str().unwrap()]);
        let line = std::fs::read_to_string(dir.join("plain.pub")).unwrap();
        assert!(valid_before(&line).is_err(), "a key that is not a certificate");
        assert!(days_left(&dir.join("absent"), 0).is_err());
    }
}
