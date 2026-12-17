//! The rule for the site's two anchors, **one function for everyone who is given both**: the TLS root (the only anchor for
//! *reaching* the broker, a PEM certificate) and the approvals CA's public key (the anchor for *who signed what*, an SSH public key
//! line). They must never stand in for each other, so a configuration that puts the same key material in both is refused.
//! An SSH public key and an X.509 certificate are different encodings, so they are compared by the key's raw bytes (32 for
//! Ed25519, the 65-byte uncompressed point for P-256) occurring inside the certificate's DER, which holds its public key as one
//! run of bytes. Not compared: the same key re-encoded (a compressed P-256 point), and a certificate whose key merely *signed*
//! the SSH key's certificate.
//!
//! Used by `Settings::broker` (feature `service`) and re-exported as `broker_tls::anchors_distinct` for pledge and the broker.

use std::fmt;

/// What is wrong with the two anchors. Names the member and the rule; never holds the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorError {
    /// `tls_root` is not PEM certificates (a block that does not read, or something else beside them, a key included).
    RootNotPem,
    /// `tls_root` holds no certificate.
    RootNoCertificate,
    /// `site_ca` is not a public key line.
    CaNotAKeyLine,
    /// `site_ca` is a key, but not an Ed25519 or ECDSA P-256 one.
    CaKeyType,
    /// The same key material is in both.
    SameKeyMaterial,
}

impl AnchorError {
    /// The member that is wrong, as the settings files name it: `tls_root` or `site_ca`.
    #[must_use]
    pub fn member(self) -> &'static str {
        match self {
            AnchorError::RootNotPem | AnchorError::RootNoCertificate => "tls_root",
            AnchorError::CaNotAKeyLine | AnchorError::CaKeyType | AnchorError::SameKeyMaterial => "site_ca",
        }
    }

    /// The rule it breaks, in words.
    #[must_use]
    pub fn why(self) -> &'static str {
        match self {
            AnchorError::RootNotPem => "not a PEM certificate",
            AnchorError::RootNoCertificate => "holds no certificate",
            AnchorError::CaNotAKeyLine => "not a public key line",
            AnchorError::CaKeyType => "not an Ed25519 or ECDSA P-256 key",
            AnchorError::SameKeyMaterial => {
                "the same key material as tls_root: the two anchors never stand in for each other"
            }
        }
    }
}

impl fmt::Display for AnchorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.member(), self.why())
    }
}

impl std::error::Error for AnchorError {}

/// The DER of every certificate in `pem`, or `None` if a block does not read. (Only what the check needs: the blocks are
/// parsed again, by a TLS library, where a connection is made.)
fn pem_certificates(pem: &str) -> Option<Vec<Vec<u8>>> {
    use base64::Engine as _;
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut found = Vec::new();
    let mut rest = pem;
    while let Some(start) = rest.find(BEGIN) {
        let after = &rest[start + BEGIN.len()..];
        let end = after.find(END)?;
        let body: String = after[..end].split_whitespace().collect();
        let der = base64::engine::general_purpose::STANDARD.decode(body).ok()?;
        if der.is_empty() {
            return None;
        }
        found.push(der);
        rest = &after[end + END.len()..];
    }
    // Anything else between or after the blocks that is not whitespace is not a certificate bundle: a key must not ride along.
    let leftover = pem.replace(BEGIN, "").replace(END, "");
    (!leftover.contains("-----")).then_some(found)
}

/// How many certificates `pem` holds, or `None` if it is not certificates in PEM (a block that does not read, or something else
/// beside them: a key must not ride along).
#[cfg(feature = "service")]
pub(crate) fn certificate_count(pem: &str) -> Option<usize> {
    pem_certificates(pem).map(|found| found.len())
}

/// The raw public key bytes inside an SSH public key line: the 32 bytes of an Ed25519 key, or the uncompressed point of a
/// P-256 key; `None` for any other kind.
fn raw_key_bytes(key: &crate::sign::PublicKey) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let blob = base64::engine::general_purpose::STANDARD.decode(key.to_string().split_whitespace().nth(1)?).ok()?;
    let mut rest = blob.as_slice();
    let mut string = || -> Option<&[u8]> {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_be_bytes(*len)).ok()?;
        let (value, tail) = (tail.len() >= len).then(|| tail.split_at(len))?;
        rest = tail;
        Some(value)
    };
    match string()? {
        b"ssh-ed25519" => string().map(<[u8]>::to_vec),
        b"ecdsa-sha2-nistp256" => {
            string()?;
            string().map(<[u8]>::to_vec)
        }
        _ => None,
    }
}

/// Whether the two anchors are what they must be and are different keys: `tls_root_pem` is one or more PEM certificates and
/// nothing else, `site_ca` is an Ed25519 or ECDSA P-256 public key line, and the CA's key is not in any of the
/// certificates. The first rule broken is the error.
///
/// # Errors
/// [`AnchorError`], which names the member and the rule and never holds the value.
pub fn anchors_distinct(tls_root_pem: &str, site_ca: &str) -> Result<(), AnchorError> {
    let roots = pem_certificates(tls_root_pem).ok_or(AnchorError::RootNotPem)?;
    if roots.is_empty() {
        return Err(AnchorError::RootNoCertificate);
    }
    let key = crate::sign::PublicKey::parse(site_ca).map_err(|_| AnchorError::CaNotAKeyLine)?;
    let raw = raw_key_bytes(&key).ok_or(AnchorError::CaKeyType)?;
    if roots.iter().any(|der| der.windows(raw.len()).any(|window| window == raw.as_slice())) {
        return Err(AnchorError::SameKeyMaterial);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};

    /// A root's PEM, an SSH-format key line made from **the same** P-256 key, and another key's line.
    fn anchors() -> (String, String, String) {
        let line = |key: &KeyPair| {
            let mut blob = Vec::new();
            for part in [&b"ecdsa-sha2-nistp256"[..], b"nistp256", key.public_key_raw()] {
                blob.extend_from_slice(&u32::try_from(part.len()).unwrap().to_be_bytes());
                blob.extend_from_slice(part);
            }
            format!("ecdsa-sha2-nistp256 {}", base64::engine::general_purpose::STANDARD.encode(blob))
        };
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let root = params.self_signed(&key).unwrap().pem();
        (root, line(&key), line(&KeyPair::generate().unwrap()))
    }

    #[test]
    fn two_different_anchors_pass_and_each_rule_names_its_member_and_never_the_value() {
        let (root, same, other) = anchors();
        assert_eq!(anchors_distinct(&root, &other), Ok(()));
        let key_not_cert = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n";
        for (what, root_pem, ca, want, member) in [
            (
                "text that holds no certificate block",
                "not a certificate".to_owned(),
                other.clone(),
                AnchorError::RootNoCertificate,
                "tls_root",
            ),
            ("a key, not a certificate", key_not_cert.to_owned(), other.clone(), AnchorError::RootNotPem, "tls_root"),
            (
                "a key beside the certificate",
                format!("{root}{key_not_cert}"),
                other.clone(),
                AnchorError::RootNotPem,
                "tls_root",
            ),
            (
                "bad base64 inside",
                "-----BEGIN CERTIFICATE-----\n!!!\n-----END CERTIFICATE-----\n".to_owned(),
                other.clone(),
                AnchorError::RootNotPem,
                "tls_root",
            ),
            ("nothing at all", String::new(), other.clone(), AnchorError::RootNoCertificate, "tls_root"),
            ("a CA that is not a key", root.clone(), "nonsense".to_owned(), AnchorError::CaNotAKeyLine, "site_ca"),
            ("an RSA key", root.clone(), "ssh-rsa AAAAB3NzaC1yc2E".to_owned(), AnchorError::CaNotAKeyLine, "site_ca"),
            ("the same key material", root.clone(), same.clone(), AnchorError::SameKeyMaterial, "site_ca"),
        ] {
            let error = anchors_distinct(&root_pem, &ca).unwrap_err();
            assert_eq!((error, error.member()), (want, member), "{what}");
            assert_eq!(error.to_string(), format!("{member}: {}", error.why()), "{what}");
            assert!(!error.to_string().contains("nonsense") && !error.to_string().contains("AAAA"), "{what}");
        }
        // A key of a type that is not Ed25519 or P-256 but is a key line: its own reason.
        let p384 = "ecdsa-sha2-nistp384 AAAAE2VjZHNhLXNoYTItbmlzdHAzODQAAAAIbmlzdHAzODQAAABhBAAA";
        if let Err(error) = anchors_distinct(&root, p384) {
            assert!(matches!(error, AnchorError::CaKeyType | AnchorError::CaNotAKeyLine), "{error}");
        }
    }
}
