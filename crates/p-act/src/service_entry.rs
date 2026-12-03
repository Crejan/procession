//! A service's entry in the broker's list of services (`doc/approval-formats.md`, section 13): the service writes it
//! ([`ServiceEntry::compose`]), the broker and pledge read it and **verify** it ([`ServiceEntry::verify`]). An entry that
//! was only read is a claim of whoever sent it.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde_json::value::RawValue;
use thiserror::Error;

use crate::call::{MAX_PARAMS, ServiceId};
use crate::error::ParseError;
use crate::hash::DocumentHash;
use crate::limits::CLOCK_TOLERANCE_SECONDS;
use crate::object::{Object, check_bytes};
use crate::sign::{
    Certificate, PublicKey, SignError, certificate_from_blob, certificate_issuer, certificate_line_blob, issued_by,
    sign_service_entry, signature_certificate, signature_from_base64, signature_to_base64, valid_between,
    verify_service_entry,
};
use crate::sshsig::SshsigSigner;
use crate::text;
use crate::time::Timestamp;
use crate::url_rule::{check_url, is_dns_name};

const MAX_DOC_BYTES: usize = 4 * 1024;
const MAX_ENTRY_BYTES: usize = 16 * 1024;
const HOST_CERTIFICATE: u32 = 2;

/// The positions of a service's parameters a delegation may narrow: per action (the call's words), from a position's
/// name to its place in the call's `params`. Empty for a service that has none; no action in it is empty.
pub type Narrowable = BTreeMap<String, BTreeMap<String, usize>>;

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
    /// What a delegation may narrow, by name.
    pub narrowable: Narrowable,
}

/// What a verifier trusts for the host's key.
#[derive(Debug, Clone, Copy)]
pub enum HostTrust<'a> {
    /// The site's SSH CA, which issued the host's certificate: pledge's trust, from the site bundle.
    SshCa(&'a PublicKey),
    /// The host's key itself: the broker's trust, from its site file. The certificate must certify exactly this key. Its
    /// issuer is not judged; its own signature is, and everything else that needs no CA.
    HostKey(&'a PublicKey),
}

/// Why an entry is not good.
#[derive(Debug, Error)]
pub enum EntryFault {
    #[error("`at` is more than {CLOCK_TOLERANCE_SECONDS} seconds ahead of the clock")]
    AtAhead,
    #[error("`at` is not later than that of the entry held")]
    NotLater,
    #[error("the host's certificate does not name the host")]
    HostNotNamed,
    #[error("the host's certificate has a critical option")]
    HostCriticalOption,
    #[error("the host's certificate is not valid yet")]
    HostNotYetValid,
    #[error("the host's certificate has expired")]
    HostExpired,
    #[error("the host's certificate certifies another key than the host's")]
    OtherHostKey,
    #[error("the host's certificate was issued by another key than the site's SSH CA")]
    OtherIssuer,
    #[error("the host's certificate is refused: {0}")]
    HostCertificate(SignError),
    #[error("the entry's signature is refused: {0}")]
    Signature(SignError),
}

impl EntryFault {
    /// The fault as a log has it: a code of a closed list, nothing of the entry.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            EntryFault::AtAhead => "at-ahead",
            EntryFault::NotLater => "not-later",
            EntryFault::HostNotNamed => "host-certificate-name",
            EntryFault::HostCriticalOption => "host-certificate-option",
            EntryFault::HostNotYetValid => "host-certificate-not-yet-valid",
            EntryFault::HostExpired => "host-certificate-expired",
            EntryFault::OtherHostKey => "host-certificate-key",
            EntryFault::OtherIssuer => "host-certificate-issuer",
            EntryFault::HostCertificate(_) | EntryFault::Signature(_) if self.is_the_verifiers() => "ssh-keygen",
            EntryFault::HostCertificate(_) => "host-certificate-signature",
            EntryFault::Signature(_) => "signature",
        }
    }

    /// Whether nothing was verified because `ssh-keygen` could not be used: the verifier's fault, not the entry's.
    #[must_use]
    pub fn is_the_verifiers(&self) -> bool {
        match self {
            EntryFault::HostCertificate(e) | EntryFault::Signature(e) => {
                matches!(e, SignError::Keygen(_) | SignError::Run(_) | SignError::InputNotRead)
            }
            _ => false,
        }
    }
}

/// The member `narrowable` (section 13): no empty object at either level, and no two names of an action at one place.
/// A member that is there is never empty: a service with nothing to narrow leaves it out.
fn read_narrowable(object: Object) -> Result<Narrowable, ParseError> {
    let refused = ParseError::MalformedNarrowable;
    let mut all = Narrowable::new();
    for (action, positions) in object.into_members() {
        if !text::is_action(&action) || action.len() > text::MAX_TOOL_NAME_CHARS {
            return Err(refused("has a key that is not an action of at most 64 characters"));
        }
        let mut places = BTreeMap::new();
        for (name, place) in read_object(&positions)?.into_members() {
            if !text::is_position_name(&name) {
                return Err(refused("has a position name that is not [a-z][a-z0-9_]{0,31}"));
            }
            let place = serde_json::from_str::<usize>(place.get()).ok().filter(|place| *place < MAX_PARAMS);
            let Some(place) = place else { return Err(refused("has a place that is not an integer from 0 to 63")) };
            if places.values().any(|taken| *taken == place) {
                return Err(refused("has two names of one action at one place"));
            }
            places.insert(name, place);
        }
        if places.is_empty() {
            return Err(refused("has an action without a position"));
        }
        all.insert(action, places);
    }
    if all.is_empty() {
        return Err(refused("is empty"));
    }
    Ok(all)
}

fn read_object(raw: &RawValue) -> Result<Object, ParseError> {
    Object::parse(raw.get(), "narrowable.").map_err(|e| match e {
        ParseError::NotJson(_) => ParseError::MalformedNarrowable("has an action whose value is not an object"),
        other => other,
    })
}

/// `https` and a DNS name: an entry is read on other machines, so never loopback.
#[must_use]
pub fn is_service_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let host = authority.rsplit_once(':').map_or(authority, |(host, _)| host);
    check_url(url).is_ok() && is_dns_name(host)
}

#[derive(Serialize)]
struct DocWire<'a> {
    v: u8,
    #[serde(rename = "type")]
    kind: &'a str,
    host: &'a str,
    name: &'a str,
    url: &'a str,
    at: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    narrowable: &'a Narrowable,
}

#[derive(Serialize)]
struct EntryWire<'a> {
    doc: String,
    doc_sig: String,
    host_cert: &'a str,
}

fn envelope(doc: &[u8], doc_sig: &str, host_cert: &str) -> Vec<u8> {
    let wire = EntryWire { doc: STANDARD.encode(doc), doc_sig: signature_to_base64(doc_sig), host_cert };
    serde_json::to_vec(&wire).unwrap_or_default()
}

impl ServiceEntry {
    /// Write and sign a new entry with the service's key, certified by its host's key. The document's bytes are produced
    /// here, once; what was written is read back with the reader's rules. `host_cert_line` is `<type> <base64>`. An
    /// empty `narrowable` leaves the member out.
    pub fn compose(
        signer: &(impl SshsigSigner + ?Sized),
        service: &ServiceId,
        url: &str,
        at: Timestamp,
        host_cert_line: &str,
        narrowable: &Narrowable,
    ) -> Result<ServiceEntry, SignError> {
        let (host, name, at) = (&service.host, &service.name, at.to_string());
        let wire = DocWire { v: 1, kind: "service", host, name, url, at, narrowable };
        let doc = serde_json::to_vec(&wire).map_err(|e| ParseError::NotJson(e.to_string()))?;
        let sig = sign_service_entry(signer, &doc)?;
        ServiceEntry::from_parts(doc, sig, host_cert_line.to_owned())
    }

    /// Read an entry, which one line feed may end. **Not verified.** Refused: an entry or a document that breaks the
    /// format, a signature that carries no certificate, a host certificate that is not one of an Ed25519 or P-256 key.
    pub fn parse_unverified(entry: &[u8]) -> Result<ServiceEntry, SignError> {
        let entry = entry.strip_suffix(b"\n").unwrap_or(entry);
        let mut o = Object::parse(check_bytes(entry, MAX_ENTRY_BYTES)?, "")?;
        let doc = STANDARD.decode(o.take_string("doc")?).map_err(|_| ParseError::MalformedBase64("doc"))?;
        let doc_sig = signature_from_base64(&o.take_string("doc_sig")?)?;
        let host_cert_line = o.take_string("host_cert")?;
        o.finish()?;
        ServiceEntry::from_parts(doc, doc_sig, host_cert_line)
    }

    /// Read an entry from its three parts, as the messages carry them: the document's bytes, the armoured signature, the
    /// host's certificate. **Not verified**; refused as by [`ServiceEntry::parse_unverified`].
    pub fn from_parts(doc: Vec<u8>, doc_sig: String, host_cert_line: String) -> Result<ServiceEntry, SignError> {
        let len = envelope(&doc, &doc_sig, &host_cert_line).len();
        if len > MAX_ENTRY_BYTES {
            return Err(ParseError::TooLarge { len, limit: MAX_ENTRY_BYTES }.into());
        }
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
        let narrowable = d.take_optional_object("narrowable", "narrowable.")?.map(read_narrowable).transpose()?;
        let narrowable = narrowable.unwrap_or_default();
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
        Ok(ServiceEntry {
            doc,
            doc_sig,
            service_cert,
            host_cert_line,
            host_cert,
            host_key,
            service,
            url,
            at,
            narrowable,
        })
    }

    /// The entry as one line without a line feed; [`ServiceEntry::parse_unverified`] reads the same entry of it.
    #[must_use]
    pub fn envelope(&self) -> Vec<u8> {
        envelope(&self.doc, &self.doc_sig, &self.host_cert_line)
    }

    /// The hash of the document's bytes.
    #[must_use]
    pub fn hash(&self) -> DocumentHash {
        DocumentHash::of(&self.doc)
    }

    /// Point 3 of section 13: whether this entry may take the place of the one of the same host and name whose `at` is
    /// `held`.
    #[must_use]
    pub fn is_later_than(&self, held: Option<Timestamp>) -> bool {
        held.is_none_or(|held| self.at > held)
    }

    /// The whole of "When an entry is good" (section 13). `held` is the `at` of the entry the caller holds for the same
    /// host and name, `now` the caller's clock. Runs `ssh-keygen` twice, after everything that needs none.
    ///
    /// # Errors
    /// The first point that fails. An entry that fails one is not used.
    pub fn verify(&self, trust: HostTrust<'_>, held: Option<Timestamp>, now: Timestamp) -> Result<(), EntryFault> {
        if self.at.unix() > now.unix().saturating_add(CLOCK_TOLERANCE_SECONDS) {
            return Err(EntryFault::AtAhead);
        }
        if !self.is_later_than(held) {
            return Err(EntryFault::NotLater);
        }
        // Letter for letter, never by a pattern; a certificate without principals names no host.
        if !self.host_cert.principals.contains(&self.service.host) {
            return Err(EntryFault::HostNotNamed);
        }
        if !self.host_cert.critical_options.is_empty() {
            return Err(EntryFault::HostCriticalOption);
        }
        valid_between(self.host_cert.valid_after, self.host_cert.valid_before, now).map_err(|e| match e {
            SignError::CertificateNotYetValid => EntryFault::HostNotYetValid,
            _ => EntryFault::HostExpired,
        })?;
        if matches!(trust, HostTrust::HostKey(key) if self.host_key != *key) {
            return Err(EntryFault::OtherHostKey);
        }
        // The entry's signature first: a host's certificate is public, so this is where a stranger's entry ends.
        verify_service_entry(&self.service, &self.host_key, &self.doc_sig, &self.doc).map_err(EntryFault::Signature)?;
        match trust {
            HostTrust::SshCa(ca) => issued_by(&self.host_cert_line, ca),
            HostTrust::HostKey(_) => certificate_issuer(&self.host_cert_line).map(drop),
        }
        .map_err(|e| match e {
            SignError::WrongIssuer => EntryFault::OtherIssuer,
            other => EntryFault::HostCertificate(other),
        })
    }
}
