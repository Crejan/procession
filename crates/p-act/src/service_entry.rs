//! A service's entry in the broker's list of services (`doc/approval-formats.md`, section 13), read and **not
//! verified**. What makes an entry good is in that section and is not built.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::call::ServiceId;
use crate::error::ParseError;
use crate::object::{Object, check_bytes};
use crate::sign::{
    Certificate, PublicKey, SignError, certificate_from_blob, certificate_line_blob, signature_certificate,
    signature_from_base64,
};
use crate::text;
use crate::time::Timestamp;
use crate::url_rule::{check_url, is_dns_name};

const MAX_DOC_BYTES: usize = 4 * 1024;
const MAX_ENTRY_BYTES: usize = 16 * 1024;
const HOST_CERTIFICATE: u32 = 2;

/// An entry as it was received. Nothing in it is verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceEntry {
    /// The document's bytes, which the signature is over.
    pub doc: Vec<u8>,
    /// The armoured signature by the service's key.
    pub doc_sig: String,
    /// The service's certificate, read out of the signature.
    pub service_cert: Certificate,
    /// The host's certificate, as a line.
    pub host_cert_line: String,
    /// What that certificate says.
    pub host_cert: Certificate,
    /// The key it certifies.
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
    check_url(url).is_ok() && is_dns_name(host)
}

impl ServiceEntry {
    /// Read an entry, which one line feed may end. **Not verified.** Refused: an entry or a document that breaks the
    /// format, a signature that carries no certificate, a host certificate that is not one of an Ed25519 or P-256 key.
    pub fn parse_unverified(entry: &[u8]) -> Result<ServiceEntry, SignError> {
        let entry = entry.strip_suffix(b"\n").unwrap_or(entry);
        let mut o = Object::parse(check_bytes(entry, MAX_ENTRY_BYTES)?, "")?;
        let doc = STANDARD.decode(o.take_string("doc")?).map_err(|_| ParseError::MalformedBase64("doc"))?;
        let doc_sig = signature_from_base64(&o.take_string("doc_sig")?)?;
        let host_cert_line = o.take_string("host_cert")?;
        o.finish()?;
        let service_cert = signature_certificate(&doc_sig)?;
        if host_cert_line.split(' ').count() != 2 {
            return Err(ParseError::MalformedCertificateLine("host_cert").into());
        }
        let host_cert = certificate_from_blob(&certificate_line_blob(&host_cert_line)?)?;
        if host_cert.cert_type != HOST_CERTIFICATE {
            return Err(SignError::NotHostCertificate);
        }
        let host_key = PublicKey::from_blob(&host_cert.key_blob)?;

        let mut d = Object::parse(check_bytes(&doc, MAX_DOC_BYTES)?, "")?;
        d.take_header("service")?;
        let host = d.take_string("host")?;
        let name = d.take_string("name")?;
        let url = d.take_string("url")?;
        let at = d.take_string("at")?.parse()?;
        d.finish()?;
        if !text::is_host_name(&host) {
            return Err(ParseError::MalformedHost(host).into());
        }
        if !text::is_service_name(&name) {
            return Err(ParseError::MalformedServiceName(name).into());
        }
        if !is_service_url(&url) {
            return Err(ParseError::MalformedUrl.into());
        }
        let service = ServiceId { host, name };
        Ok(ServiceEntry { doc, doc_sig, service_cert, host_cert_line, host_cert, host_key, service, url, at })
    }
}
