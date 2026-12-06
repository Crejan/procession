//! What pledge reads of X.509 and PKCS#10 for the site's VPN (`doc/approval-formats.md`, sections 10, 12 and 14).
//! It is read strictly: one form of each, nothing left over.

use p_act::Timestamp;
use ring::signature::{
    ECDSA_P256_SHA256_ASN1, ECDSA_P256_SHA384_ASN1, ECDSA_P384_SHA256_ASN1, ECDSA_P384_SHA384_ASN1, UnparsedPublicKey,
};
use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;

pub(crate) const INTEGER: u8 = 0x02;
pub(crate) const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
pub(crate) const OID: u8 = 0x06;
pub(crate) const UTF8_STRING: u8 = 0x0c;
const BOOLEAN: u8 = 0x01;
const UTC_TIME: u8 = 0x17;
const GENERALIZED_TIME: u8 = 0x18;
pub(crate) const SEQUENCE: u8 = 0x30;
pub(crate) const SET: u8 = 0x31;
/// `[0]` and `[3]`, constructed.
pub(crate) const CONTEXT_0: u8 = 0xa0;
const CONTEXT_3: u8 = 0xa3;
/// An `rfc822Name` among a certificate's general names: `[1]`, primitive, and the form no reader may be given.
const RFC822_NAME: u8 = 0x81;
const RFC822_NAME_CONSTRUCTED: u8 = 0xa1;

const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
const SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11];
/// The content of an `AlgorithmIdentifier`: ecdsa-with-SHA256 and -SHA384, without parameters.
pub(crate) const ECDSA_WITH_SHA256: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const ECDSA_WITH_SHA384: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
/// The content of an `AlgorithmIdentifier`: id-ecPublicKey on P-256 and on P-384.
const P256_KEY: &[u8] =
    &[0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const P384_KEY: &[u8] =
    &[0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x22];
/// A `SubjectPublicKeyInfo`'s content before the point: id-ecPublicKey on P-256, then a bit string of 66 bytes of which
/// the first says that no bit is unused.
pub(crate) const P256_INFO: &[u8] = &[
    0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03,
    0x01, 0x07, 0x03, 0x42, 0x00,
];
/// An uncompressed P-256 point.
pub const POINT_BYTES: usize = 65;

/// Elements of DER, one after the other: one-byte tags, minimal lengths up to 64 KiB.
pub(crate) struct Der<'a>(pub(crate) &'a [u8]);

impl<'a> Der<'a> {
    /// The next element: its tag, its content, and all of it.
    pub(crate) fn next(&mut self) -> Option<(u8, &'a [u8], &'a [u8])> {
        let all = self.0;
        let (&tag, rest) = all.split_first()?;
        let (&first, rest) = rest.split_first()?;
        let (length, rest) = match first {
            0..=0x7f => (usize::from(first), rest),
            0x81 => rest.split_first().filter(|(l, _)| **l >= 0x80).map(|(l, rest)| (usize::from(*l), rest))?,
            0x82 => {
                let (bytes, rest) = rest.split_first_chunk::<2>()?;
                (Some(usize::from(u16::from_be_bytes(*bytes))).filter(|l| *l >= 0x100)?, rest)
            }
            _ => return None,
        };
        if tag & 0x1f == 0x1f || rest.len() < length {
            return None;
        }
        let (content, rest) = rest.split_at(length);
        self.0 = rest;
        Some((tag, content, &all[..all.len() - rest.len()]))
    }

    /// The content of the next element, which has the tag `tag`.
    pub(crate) fn take(&mut self, tag: u8) -> Option<&'a [u8]> {
        self.next().filter(|(found, ..)| *found == tag).map(|(_, content, _)| content)
    }

    pub(crate) fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }

    /// The content of `bytes`, which is one element with the tag `tag` and nothing else.
    pub(crate) fn only(bytes: &'a [u8], tag: u8) -> Option<&'a [u8]> {
        let mut der = Der(bytes);
        let content = der.take(tag)?;
        der.end().map(|()| content)
    }
}

/// One element of DER with the tag `tag`, whose content is `parts` in this order; `None` if that is longer than the
/// 64 KiB [`Der`] reads.
pub(crate) fn element(tag: u8, parts: &[&[u8]]) -> Option<Vec<u8>> {
    let content = parts.concat();
    let length = u16::try_from(content.len()).ok()?;
    let [high, low] = length.to_be_bytes();
    let mut all = vec![tag];
    match length {
        0..=0x7f => all.push(low),
        0x80..=0xff => all.extend([0x81, low]),
        _ => all.extend([0x82, high, low]),
    }
    all.extend(content);
    Some(all)
}

/// What pledge reads of a certificate.
pub(crate) struct Certificate<'a> {
    /// The signed part, all of it: what the signature covers.
    signed: &'a [u8],
    /// The content of the signature's `AlgorithmIdentifier`, outside the signed part and inside it.
    algorithm: (&'a [u8], &'a [u8]),
    signature: &'a [u8],
    validity: &'a [u8],
    /// The `SubjectPublicKeyInfo`, all of it.
    pub(crate) key_info: &'a [u8],
    /// Whether its basic constraints say that it is a CA's.
    pub(crate) is_ca: bool,
    /// The value of its subject alternative names, if it has the extension.
    alt_names: Option<&'a [u8]>,
}

impl<'a> Certificate<'a> {
    pub(crate) fn read(der: &'a [u8]) -> Option<Self> {
        let mut certificate = Der(Der::only(der, SEQUENCE)?);
        let (_, content, signed) = certificate.next().filter(|(tag, ..)| *tag == SEQUENCE)?;
        let outer = certificate.take(SEQUENCE)?;
        let signature = certificate.take(BIT_STRING)?.strip_prefix(&[0])?;
        certificate.end()?;
        let mut to_be_signed = Der(content);
        to_be_signed.take(CONTEXT_0)?;
        to_be_signed.take(INTEGER)?;
        let inner = to_be_signed.take(SEQUENCE)?;
        // The issuer, the validity, the subject.
        to_be_signed.take(SEQUENCE)?;
        let validity = to_be_signed.take(SEQUENCE)?;
        to_be_signed.take(SEQUENCE)?;
        let (_, _, key_info) = to_be_signed.next().filter(|(tag, ..)| *tag == SEQUENCE)?;
        let mut constraints = None;
        let mut alt_names = None;
        while let Some((tag, content, _)) = to_be_signed.next() {
            if tag != CONTEXT_3 {
                continue;
            }
            let mut extensions = Der(Der::only(content, SEQUENCE)?);
            while extensions.end().is_none() {
                let mut extension = Der(extensions.take(SEQUENCE)?);
                let oid = extension.take(OID)?;
                let (mut tag, mut value, _) = extension.next()?;
                if tag == BOOLEAN {
                    (tag, value, _) = extension.next()?;
                }
                extension.end()?;
                if tag != OCTET_STRING {
                    return None;
                }
                if oid == BASIC_CONSTRAINTS && constraints.replace(value).is_some() {
                    return None;
                }
                if oid == SUBJECT_ALT_NAME && alt_names.replace(value).is_some() {
                    return None;
                }
            }
        }
        to_be_signed.end()?;
        let is_ca = match constraints {
            Some(value) => {
                let mut members = Der(Der::only(value, SEQUENCE)?);
                match members.next() {
                    Some((BOOLEAN, [0xff], _)) => true,
                    Some((BOOLEAN, [0x00], _)) | Some((INTEGER, ..)) | None => false,
                    Some(_) => return None,
                }
            }
            None => false,
        };
        Some(Self { signed, algorithm: (outer, inner), signature, validity, key_info, is_ca, alt_names })
    }

    /// The bytes of its public key, without the algorithm that goes with them.
    pub(crate) fn key(&self) -> Option<&'a [u8]> {
        key_parts(self.key_info).map(|(_, key)| key)
    }

    /// Whether the key of `issuer` signed it: ECDSA over P-256 or P-384 with SHA-256 or SHA-384, nothing else.
    pub(crate) fn signed_by(&self, issuer: &Certificate<'_>) -> bool {
        let Some((kind, key)) = key_parts(issuer.key_info) else { return false };
        let (outer, inner) = self.algorithm;
        let algorithm = match (kind, outer) {
            (P256_KEY, ECDSA_WITH_SHA256) => &ECDSA_P256_SHA256_ASN1,
            (P256_KEY, ECDSA_WITH_SHA384) => &ECDSA_P256_SHA384_ASN1,
            (P384_KEY, ECDSA_WITH_SHA256) => &ECDSA_P384_SHA256_ASN1,
            (P384_KEY, ECDSA_WITH_SHA384) => &ECDSA_P384_SHA384_ASN1,
            _ => return false,
        };
        outer == inner && UnparsedPublicKey::new(algorithm, key).verify(self.signed, self.signature).is_ok()
    }

    /// Its `notBefore` and `notAfter`.
    pub(crate) fn validity(&self) -> Option<(Timestamp, Timestamp)> {
        let mut validity = Der(self.validity);
        let not_before = time(&mut validity)?;
        let not_after = time(&mut validity)?;
        validity.end()?;
        Some((not_before, not_after))
    }

    /// The `rfc822Name`s among its subject alternative names, as their bytes. Names of other kinds are passed over.
    pub(crate) fn mail_names(&self) -> Option<Vec<&'a [u8]>> {
        let Some(value) = self.alt_names else { return Some(Vec::new()) };
        let mut names = Der(Der::only(value, SEQUENCE)?);
        let mut found = Vec::new();
        while names.end().is_none() {
            match names.next()? {
                (RFC822_NAME, name, _) => found.push(name),
                (RFC822_NAME_CONSTRUCTED, ..) => return None,
                _ => {}
            }
        }
        Some(found)
    }
}

/// The content of the `AlgorithmIdentifier` and the key's bytes of a `SubjectPublicKeyInfo`.
fn key_parts(info: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut info = Der(Der::only(info, SEQUENCE)?);
    let kind = info.take(SEQUENCE)?;
    let key = info.take(BIT_STRING)?.strip_prefix(&[0])?;
    info.end()?;
    Some((kind, key))
}

/// A `Time` in one of the two forms RFC 5280 allows: to the second, in UTC.
fn time(from: &mut Der<'_>) -> Option<Timestamp> {
    let (tag, content, _) = from.next()?;
    let digits = content.strip_suffix(b"Z").filter(|d| d.iter().all(u8::is_ascii_digit))?;
    let digits = std::str::from_utf8(digits).ok()?;
    let (year, rest) = match (tag, digits.len()) {
        (UTC_TIME, 12) => {
            let (year, rest) = digits.split_at(2);
            (format!("{}{year}", if year < "50" { "20" } else { "19" }), rest)
        }
        (GENERALIZED_TIME, 14) => {
            let (year, rest) = digits.split_at(4);
            (year.to_owned(), rest)
        }
        _ => return None,
    };
    let two = |at: usize| &rest[at..at + 2];
    format!("{year}-{}-{}T{}:{}:{}Z", two(0), two(2), two(4), two(6), two(8)).parse().ok()
}

/// The DER of `pem`, which holds exactly one PEM certificate.
pub(crate) fn pem_certificate(pem: &str) -> Option<CertificateDer<'static>> {
    let mut all = CertificateDer::pem_slice_iter(pem.as_bytes());
    let one = all.next()?.ok()?;
    (all.next().is_none() && pem.matches("-----BEGIN ").count() == 1).then_some(one)
}
