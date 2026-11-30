//! A service's entry in the broker's list of services (`doc/approval-formats.md`, section 13), read and **not
//! verified**: an entry is good only once its host certificate verified under the site's SSH CA and its signature
//! under the key that certificate certifies. Neither is built.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::sign::{Certificate, PublicKey, signature_certificate};
use p_act::{ServiceId, Timestamp};

use crate::agent::host_key::HostKey;
use crate::config::is_service_name;
use crate::strict::{FormatError, Members};

/// An entry's document is at most this many bytes.
pub const MAX_DOC_BYTES: usize = 4 * 1024;
/// An entry is at most this many bytes.
pub const MAX_ENTRY_BYTES: usize = 16 * 1024;

const HOST_CERTIFICATE: u32 = 2;
const CERT_SUFFIX: &str = "-cert-v01@openssh.com";

/// An entry as it was received. Nothing in it is verified.
#[derive(Debug, Clone)]
pub struct ServiceEntry {
    /// The document's bytes, which the signature is over.
    pub doc: Vec<u8>,
    /// The armoured signature by the service's key.
    pub doc_sig: String,
    /// The service's certificate, read out of the signature.
    pub service_cert: Certificate,
    /// The host's certificate.
    pub host_cert: HostKey,
    /// The key the host's certificate certifies.
    pub host_key: PublicKey,
    /// The host and the service's name.
    pub service: ServiceId,
    /// Where an agent reaches it.
    pub url: String,
    /// When the service made the entry.
    pub at: Timestamp,
}

/// `https` and a DNS name: an entry is read on other machines, so never loopback.
fn is_service_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let host = authority.rsplit_once(':').map_or(authority, |(host, _)| host);
    p_act::url_rule::check_url(url).is_ok() && p_act::url_rule::is_dns_name(host)
}

/// `<type> <base64>` and nothing after it: a host certificate of an Ed25519 or P-256 key.
fn host_certificate(line: &str) -> Option<(HostKey, PublicKey)> {
    let (kind, b64) = line.split_once(' ')?;
    let cert = HostKey::parse(&STANDARD.decode(b64).ok()?)?;
    if cert.key_type != kind || cert.certificate.as_ref()?.cert_type != HOST_CERTIFICATE {
        return None;
    }
    let plain = kind.strip_suffix(CERT_SUFFIX)?;
    let key = PublicKey::parse(&format!("{plain} {}", STANDARD.encode(cert.plain_blob()))).ok()?;
    Some((cert, key))
}

impl ServiceEntry {
    /// Reads an entry. **Not verified.**
    ///
    /// # Errors
    ///
    /// [`FormatError`]: the entry or its document breaks the format, its signature carries no certificate, or its
    /// host certificate is none.
    pub fn parse_unverified(entry: &[u8]) -> Result<Self, FormatError> {
        let mut m = Members::parse_line(entry, MAX_ENTRY_BYTES)?;
        let doc = m.base64("doc")?;
        let doc_sig = m.signature("doc_sig")?;
        let (host_cert, host_key) =
            m.parsed("host_cert", "a host certificate's line without a comment", host_certificate)?;
        m.finish()?;
        let service_cert = signature_certificate(&doc_sig)?;

        let mut d = Members::parse(&doc, MAX_DOC_BYTES)?;
        d.header("service")?;
        let host = d.name("host", "a host's name", p_act::is_host_name)?;
        let name = d.name("name", "a service's name", is_service_name)?;
        let url = d.name("url", "an https URL with a DNS name", is_service_url)?;
        let at = d.parsed("at", "a UTC time to the second", |s| s.parse().ok())?;
        d.finish()?;
        Ok(Self { doc, doc_sig, service_cert, host_cert, host_key, service: ServiceId { host, name }, url, at })
    }
}
