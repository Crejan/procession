//! The site CA's revocation list as the approval system carries it (feature `tls-crl`; ADR
//! `a-hosts-revoked-tls-certificates-reach-pact-in-the-agents-bundle`): one PEM block `X509 CRL`, at most 16 KiB of DER, in
//! the broker's setting `tls_crl`, in the message `tls-crl` from the broker to pledge, and in the agent's bundle as the member
//! `tls_crl` beside `tls_root`.
//!
//! Two checks, which different programs make:
//!
//! - [`TlsCrl::parse`], **the form**: one block, the size, a version 2 list, a `CRLNumber` that fits 64 bits (the site's writer
//!   uses the signing time in seconds). The broker makes this check and no other: it never judges whether the list is the
//!   site's.
//! - [`TlsCrl::verify_under`], **the root**: the list's issuer is the root certificate's subject and its signature verifies
//!   under the root's key. `pledge` and `pact` make it.
//!
//! A list that is past its `nextUpdate` is still a list: [`TlsCrl::is_past`] says so, so that it is reported, and nothing stops
//! because of it (the operator's rule of 2026-11-20).
//!
//! Nothing a list holds is ever in an error's text.

use crate::time::Timestamp;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use std::fmt;
use x509_parser::certificate::X509Certificate;
use x509_parser::prelude::{CertificateRevocationList, FromDer, X509Version};

/// A list is at most this many bytes of DER.
pub const MAX_DER_BYTES: usize = 16 * 1024;
const BEGIN: &str = "-----BEGIN X509 CRL-----\n";
const END: &str = "-----END X509 CRL-----";
/// The PEM of a full list: base64 is 4 bytes for 3, a line feed after 64 characters, and the two lines around it.
const MAX_PEM_BYTES: usize = MAX_DER_BYTES / 3 * 4 + MAX_DER_BYTES / 48 + 128;

/// Why a list was refused. Never holds the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsCrlError {
    /// Not exactly one PEM block `X509 CRL`.
    NotOneBlock,
    /// The DER is over [`MAX_DER_BYTES`].
    TooLarge,
    /// The DER is not a certificate revocation list.
    NotACrl,
    /// The list is not version 2.
    NotVersion2,
    /// The list has no `CRLNumber`, or one over 64 bits, or one that is not positive.
    BadNumber,
    /// A date of the list is out of the years 0000 to 9999.
    BadDate,
    /// The root is not one certificate in PEM.
    RootNotACertificate,
    /// The list's issuer is not the root's subject.
    WrongIssuer,
    /// The list's signature does not verify under the root's key.
    BadSignature,
}

impl fmt::Display for TlsCrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TlsCrlError::NotOneBlock => "the list is not one PEM block X509 CRL",
            TlsCrlError::TooLarge => "the list is over 16 KiB",
            TlsCrlError::NotACrl => "the list is not a certificate revocation list",
            TlsCrlError::NotVersion2 => "the list is not version 2",
            TlsCrlError::BadNumber => "the list has no CRLNumber that fits 64 bits",
            TlsCrlError::BadDate => "a date of the list is out of range",
            TlsCrlError::RootNotACertificate => "the TLS root is not a certificate in PEM",
            TlsCrlError::WrongIssuer => "the list's issuer is not the TLS root's subject",
            TlsCrlError::BadSignature => "the list's signature does not verify under the TLS root",
        })
    }
}

impl std::error::Error for TlsCrlError {}

/// A revocation list that passed the form check. Whether it is the site's is [`TlsCrl::verify_under`].
#[derive(Clone, PartialEq, Eq)]
pub struct TlsCrl {
    der: Vec<u8>,
    number: u64,
    this_update: Timestamp,
    next_update: Option<Timestamp>,
}

impl fmt::Debug for TlsCrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsCrl").field("number", &self.number).field("next_update", &self.next_update).finish()
    }
}

fn timestamp(t: x509_parser::time::ASN1Time) -> Result<Timestamp, TlsCrlError> {
    Timestamp::from_unix(t.timestamp()).ok_or(TlsCrlError::BadDate)
}

impl TlsCrl {
    /// The form check of one list: `pem` is one block `X509 CRL` (a line feed after each line, the last one optional) and
    /// nothing else.
    ///
    /// # Errors
    /// What is wrong with the form; see [`TlsCrlError`].
    pub fn parse(pem: &str) -> Result<TlsCrl, TlsCrlError> {
        if pem.len() > MAX_PEM_BYTES {
            return Err(TlsCrlError::TooLarge);
        }
        let body = pem.strip_prefix(BEGIN).ok_or(TlsCrlError::NotOneBlock)?;
        let end = body.find(END).ok_or(TlsCrlError::NotOneBlock)?;
        let (b64, after) = (&body[..end], &body[end + END.len()..]);
        if !(after.is_empty() || after == "\n") || b64.contains("-----") {
            return Err(TlsCrlError::NotOneBlock);
        }
        let b64: String = b64.split('\n').collect();
        let der = STANDARD.decode(b64.as_bytes()).map_err(|_| TlsCrlError::NotOneBlock)?;
        if der.len() > MAX_DER_BYTES {
            return Err(TlsCrlError::TooLarge);
        }
        let (rest, crl) = CertificateRevocationList::from_der(&der).map_err(|_| TlsCrlError::NotACrl)?;
        if !rest.is_empty() {
            return Err(TlsCrlError::NotACrl);
        }
        if crl.version() != Some(X509Version::V2) {
            return Err(TlsCrlError::NotVersion2);
        }
        let number =
            crl.crl_number().and_then(|n| u64::try_from(n).ok()).filter(|n| *n > 0).ok_or(TlsCrlError::BadNumber)?;
        let (this_update, next_update) = (timestamp(crl.last_update())?, crl.next_update().map(timestamp).transpose()?);
        Ok(TlsCrl { der, number, this_update, next_update })
    }

    /// Whether the list's issuer is the root's subject and its signature verifies under the root's key. `root_pem` is the
    /// PEM certificate that `tls_root` holds.
    ///
    /// # Errors
    /// [`TlsCrlError::RootNotACertificate`], [`TlsCrlError::WrongIssuer`], [`TlsCrlError::BadSignature`].
    pub fn verify_under(&self, root_pem: &str) -> Result<(), TlsCrlError> {
        let (_, pem) =
            x509_parser::pem::parse_x509_pem(root_pem.as_bytes()).map_err(|_| TlsCrlError::RootNotACertificate)?;
        let (_, root) = X509Certificate::from_der(&pem.contents).map_err(|_| TlsCrlError::RootNotACertificate)?;
        let (_, crl) = CertificateRevocationList::from_der(&self.der).map_err(|_| TlsCrlError::NotACrl)?;
        if crl.issuer().as_raw() != root.subject().as_raw() {
            return Err(TlsCrlError::WrongIssuer);
        }
        crl.verify_signature(root.public_key()).map_err(|_| TlsCrlError::BadSignature)
    }

    /// The `CRLNumber`: of two lists the higher is the newer.
    #[must_use]
    pub fn number(&self) -> u64 {
        self.number
    }

    /// When the list was made.
    #[must_use]
    pub fn this_update(&self) -> Timestamp {
        self.this_update
    }

    /// When the list says its next one is due; `None` if it says nothing.
    #[must_use]
    pub fn next_update(&self) -> Option<Timestamp> {
        self.next_update
    }

    /// Whether the list is past its `nextUpdate` at `now`. Such a list is used and said so; it never stops anything.
    #[must_use]
    pub fn is_past(&self, now: Timestamp) -> bool {
        self.next_update.is_some_and(|next| now >= next)
    }

    /// The DER of the list, for the verifier of a connection.
    #[must_use]
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// The list as one PEM block, the form that is carried and stored: 64 characters to a line, a line feed after each.
    #[must_use]
    pub fn to_pem(&self) -> String {
        let b64 = STANDARD.encode(&self.der);
        let mut pem = String::from(BEGIN);
        for line in b64.as_bytes().chunks(64) {
            pem.push_str(std::str::from_utf8(line).unwrap_or_default());
            pem.push('\n');
        }
        pem.push_str(END);
        pem.push('\n');
        pem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crl_testkit::{Life, SiteCa};

    #[test]
    fn a_list_the_root_signed_is_read_with_its_number_and_dates_and_a_list_of_another_root_is_not_the_sites() {
        let (ca, other) = (SiteCa::new(), SiteCa::new());
        let list = TlsCrl::parse(&ca.crl(1_700_000_000, Life::Current, &[5, 6])).unwrap();
        assert_eq!(list.number(), 1_700_000_000);
        assert!(list.next_update().unwrap() > list.this_update());
        assert!(!list.is_past(Timestamp::from_unix(1_800_000_000).unwrap()));
        list.verify_under(ca.root_pem()).unwrap();
        assert_eq!(list.verify_under(other.root_pem()), Err(TlsCrlError::WrongIssuer));
        let same_name = SiteCa::named("same name");
        let list_of_same_name = TlsCrl::parse(&same_name.crl(1, Life::Current, &[])).unwrap();
        assert_eq!(
            list_of_same_name.verify_under(SiteCa::named("same name").root_pem()),
            Err(TlsCrlError::BadSignature)
        );
        assert_eq!(list.verify_under("not a certificate"), Err(TlsCrlError::RootNotACertificate));
        let past = TlsCrl::parse(&ca.crl(2, Life::Past, &[])).unwrap();
        assert!(past.is_past(Timestamp::from_unix(1_800_000_000).unwrap()));
    }

    #[test]
    fn a_list_that_is_not_one_block_of_a_list_is_refused_in_form_and_the_error_holds_none_of_it() {
        let ca = SiteCa::new();
        let pem = ca.crl(7, Life::Current, &[]);
        assert_eq!(TlsCrl::parse(&pem).unwrap().to_pem(), pem);
        for bad in [
            String::new(),
            "nothing".to_owned(),
            ca.root_pem().to_owned(),
            format!("{pem}{pem}"),
            format!("{pem}x"),
            pem.replace("X509 CRL", "CERTIFICATE"),
            "-----BEGIN X509 CRL-----\nAAAA\n-----END X509 CRL-----\n".to_owned(),
            format!("-----BEGIN X509 CRL-----\n{}\n-----END X509 CRL-----\n", "A".repeat(30_000)),
        ] {
            let e = TlsCrl::parse(&bad).unwrap_err();
            assert!(!e.to_string().contains("AAAA"), "{e}");
        }
        // Too many revoked serials: over 16 KiB of DER.
        let many: Vec<u64> = (1..=900).collect();
        assert_eq!(TlsCrl::parse(&ca.crl(1, Life::Current, &many)), Err(TlsCrlError::TooLarge));
    }
}
