//! The https client every program of this system uses to send something to a server it names (feature `https-client`; it needs
//! nothing of `formats`): `pact`'s signer, and `p-lace`'s host side that sends a bearer token to its server.
//!
//! What it is: **TLS 1.3 only**, the `ring` provider, **exactly one root**, taken from a PEM certificate, as the only trust
//! (no operating-system roots, no public roots), the server's name taken from the URL the ordinary way, no client certificate,
//! no revocation check, no pinning beyond the root. `ureq` offers every protocol version `rustls` has and has no setting for it,
//! so TLS 1.3 is a crypto provider with only the TLS 1.3 cipher suites (see [`tls13_only_provider`]).
//!
//! The URL rule that goes with it is [`crate::url_rule::check_url`]: call it on the URL before using it.
//!
//! `ureq` is pinned to an exact version (`=3.5.2`) in `Cargo.toml`, because this rests on two of its `unversioned` APIs that it
//! does not promise to keep. A crate that uses these functions must use the same `ureq` (the types are `ureq`'s): the version
//! is part of the contract, and an upgrade is checked against `pact`'s tests of a TLS 1.2 server and of the Unix-socket seam.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// Why a TLS configuration could not be made. Never holds the certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsConfigError {
    /// The root is not one certificate in PEM.
    RootNotACertificate,
}

impl fmt::Display for TlsConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TlsConfigError::RootNotACertificate => f.write_str("the TLS root is not a certificate in PEM"),
        }
    }
}

impl std::error::Error for TlsConfigError {}

/// A `ring` crypto provider with **only the TLS 1.3 cipher suites**: a server that speaks only TLS 1.2 then has nothing to agree
/// on, and the handshake fails with a protocol-version alert.
#[must_use]
pub fn tls13_only_provider() -> Arc<rustls::crypto::CryptoProvider> {
    let ring = rustls::crypto::ring::default_provider();
    let cipher_suites = ring.cipher_suites.iter().copied().filter(|s| s.tls13().is_some()).collect();
    Arc::new(rustls::crypto::CryptoProvider { cipher_suites, ..ring })
}

/// The TLS configuration for `ureq`: TLS 1.3 only, `root_pem` (one certificate) the only trust.
///
/// # Errors
/// [`TlsConfigError::RootNotACertificate`].
pub fn tls_config(root_pem: &str) -> Result<ureq::tls::TlsConfig, TlsConfigError> {
    let cert =
        ureq::tls::Certificate::from_pem(root_pem.as_bytes()).map_err(|_| TlsConfigError::RootNotACertificate)?;
    Ok(ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::new_with_certs(&[cert]))
        .unversioned_rustls_crypto_provider(tls13_only_provider())
        .build())
}

/// A `ureq` agent for https only, made from [`tls_config`]: no redirect is followed (a 3xx is the caller's to see, not to
/// follow, so a bearer token is never sent anywhere else), no proxy from the environment, a status is not an error, and the
/// given timeouts. A caller that needs more of `ureq` builds its own agent with [`tls_config`].
///
/// # Errors
/// [`TlsConfigError::RootNotACertificate`].
pub fn agent(root_pem: &str, connect: Duration, per_read: Duration) -> Result<ureq::Agent, TlsConfigError> {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(None)
        .https_only(true)
        .timeout_connect(Some(connect))
        .timeout_per_read(Some(per_read))
        .tls_config(tls_config(root_pem)?)
        .build();
    Ok(ureq::Agent::new_with_config(config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};

    fn root() -> String {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.self_signed(&key).unwrap().pem()
    }

    #[test]
    fn the_provider_has_tls13_suites_and_nothing_else() {
        let provider = tls13_only_provider();
        assert!(!provider.cipher_suites.is_empty());
        assert!(provider.cipher_suites.iter().all(|s| s.tls13().is_some()), "no TLS 1.2 suite");
    }

    #[test]
    fn one_certificate_in_pem_makes_a_config_and_an_agent_and_anything_else_is_refused_without_holding_it() {
        assert!(tls_config(&root()).is_ok());
        assert!(agent(&root(), Duration::from_secs(5), Duration::from_secs(5)).is_ok());
        for junk in ["", "not a certificate", "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"] {
            let error = tls_config(junk).unwrap_err();
            assert_eq!(error, TlsConfigError::RootNotACertificate, "{junk}");
            assert_eq!(error.to_string(), "the TLS root is not a certificate in PEM");
            assert!(agent(junk, Duration::from_secs(1), Duration::from_secs(1)).is_err());
        }
    }
}
