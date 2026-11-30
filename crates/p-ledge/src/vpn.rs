//! The VPN in a person's onboarding (`doc/approval-formats.md`, sections 10 and 12): the bundle's `vpn` member, and the
//! certificate signing request for the key pledge makes for it. What is read here of X.509 and PKCS#10 is read
//! strictly: one form of each, nothing left over.

use p_act::broker_tls::anchors_distinct;
use p_act::sign::PublicKey;
use p_act::url_rule::is_dns_name;
use ring::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;

use crate::strict::{FormatError, Members, wrong};

/// A signing request is at most this many bytes of DER.
pub const MAX_REQUEST_BYTES: usize = 1024;

const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const OID: u8 = 0x06;
const UTF8_STRING: u8 = 0x0c;
const BOOLEAN: u8 = 0x01;
const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
/// `[0]` and `[3]`, constructed.
const CONTEXT_0: u8 = 0xa0;
const CONTEXT_3: u8 = 0xa3;

const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
/// The content of an `AlgorithmIdentifier`: ecdsa-with-SHA256, without parameters.
const ECDSA_WITH_SHA256: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
/// A `SubjectPublicKeyInfo`'s content before the point: id-ecPublicKey on P-256, then a bit string of 66 bytes of which
/// the first says that no bit is unused.
const P256_INFO: &[u8] = &[
    0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03,
    0x01, 0x07, 0x03, 0x42, 0x00,
];
const POINT_BYTES: usize = 65;

/// Elements of DER, one after the other: one-byte tags, minimal lengths up to 64 KiB.
struct Der<'a>(&'a [u8]);

impl<'a> Der<'a> {
    /// The next element: its tag, its content, and all of it.
    fn next(&mut self) -> Option<(u8, &'a [u8], &'a [u8])> {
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
    fn take(&mut self, tag: u8) -> Option<&'a [u8]> {
        self.next().filter(|(found, ..)| *found == tag).map(|(_, content, _)| content)
    }

    fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }

    /// The content of `bytes`, which is one element with the tag `tag` and nothing else.
    fn only(bytes: &'a [u8], tag: u8) -> Option<&'a [u8]> {
        let mut der = Der(bytes);
        let content = der.take(tag)?;
        der.end().map(|()| content)
    }
}

/// A certificate's `SubjectPublicKeyInfo`, and whether its basic constraints say that it is a CA's.
fn certificate(der: &[u8]) -> Option<(&[u8], bool)> {
    let mut certificate = Der(Der::only(der, SEQUENCE)?);
    let mut to_be_signed = Der(certificate.take(SEQUENCE)?);
    to_be_signed.take(CONTEXT_0)?;
    to_be_signed.take(INTEGER)?;
    // The algorithm, the issuer, the validity, the subject.
    for _ in 0..4 {
        to_be_signed.take(SEQUENCE)?;
    }
    let (_, _, key) = to_be_signed.next().filter(|(tag, ..)| *tag == SEQUENCE)?;
    let mut constraints = None;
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
        }
    }
    to_be_signed.end()?;
    let is_ca = match constraints {
        Some(value) => Der(Der::only(value, SEQUENCE)?).take(BOOLEAN) == Some(&[0xff][..]),
        None => false,
    };
    Some((key, is_ca))
}

fn pem_certificate(pem: &str) -> Option<CertificateDer<'static>> {
    let mut all = CertificateDer::pem_slice_iter(pem.as_bytes());
    let one = all.next()?.ok()?;
    (all.next().is_none() && pem.matches("-----BEGIN ").count() == 1).then_some(one)
}

/// What a bundle says of the site's VPN. It holds no key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vpn {
    /// The DNS name the client connects to.
    pub server: String,
    /// The DNS name the server authenticates as, under the bundle's `tls_root`.
    pub remote_id: String,
    /// The root of the VPN's own CA, which issues persons' VPN certificates, PEM.
    pub client_ca: String,
}

impl Vpn {
    /// Reads the member, of a bundle with these other three anchors.
    pub(crate) fn read(
        mut m: Members,
        tls_root: &str,
        approvals_ca: &PublicKey,
        ssh_ca: &PublicKey,
    ) -> Result<Self, FormatError> {
        let server = m.name("server", "a DNS name", is_dns_name)?;
        let remote_id = m.name("remote_id", "a DNS name", is_dns_name)?;
        let client_ca = m.pem("client_ca")?;
        m.finish()?;
        let one = || wrong("client_ca", "one PEM certificate");
        let der = pem_certificate(&client_ca).ok_or_else(one)?;
        let (key, is_ca) = certificate(&der).ok_or_else(one)?;
        if !is_ca {
            return Err(wrong("client_ca", "a CA's certificate"));
        }
        let root = pem_certificate(tls_root).ok_or_else(|| wrong("tls_root", "one PEM certificate"))?;
        let (root_key, _) = certificate(&root).ok_or_else(|| wrong("tls_root", "one PEM certificate"))?;
        let same = |anchor: &PublicKey| anchors_distinct(&client_ca, &anchor.to_string()).is_err();
        if key == root_key || same(approvals_ca) || same(ssh_ca) {
            return Err(wrong("client_ca", "another key than the TLS root's, the approvals CA's and the SSH CA's"));
        }
        Ok(Self { server, remote_id, client_ca })
    }
}

/// A signing request for the VPN, whose signature verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpnRequest {
    der: Vec<u8>,
    point: [u8; POINT_BYTES],
}

impl VpnRequest {
    /// Reads a PKCS#10 request: an ECDSA P-256 key, one common name that is `person`, no attribute, signed by its key
    /// with SHA-256.
    ///
    /// # Errors
    /// [`FormatError::Wrong`]; a request that is anything else.
    pub fn read(der: Vec<u8>, person: &str) -> Result<Self, FormatError> {
        let refused = |rule| wrong("vpn_request", rule);
        if der.len() > MAX_REQUEST_BYTES {
            return Err(refused("at most 1024 bytes"));
        }
        let (name, point) = parts(&der).ok_or_else(|| refused("a P-256 signing request in the one form there is"))?;
        if name != person.as_bytes() {
            return Err(refused("a signing request of the request's person"));
        }
        signed(&der, &point).ok_or_else(|| refused("a signing request signed by its own key"))?;
        Ok(Self { der, point })
    }

    /// The request, in DER.
    #[must_use]
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// Whether `key` is the request's key.
    #[must_use]
    pub(crate) fn is_key(&self, key: &PublicKey) -> bool {
        use base64::Engine as _;
        let blob = key
            .to_string()
            .split_once(' ')
            .and_then(|(_, b64)| base64::engine::general_purpose::STANDARD.decode(b64).ok());
        // The last part of a P-256 key's blob is its point.
        blob.is_some_and(|blob| blob.ends_with(&self.point))
    }
}

/// The common name and the point of the request's key.
fn parts(der: &[u8]) -> Option<(&[u8], [u8; POINT_BYTES])> {
    let mut request = Der(Der::only(der, SEQUENCE)?);
    let mut info = Der(request.take(SEQUENCE)?);
    if info.take(INTEGER)? != [0] {
        return None;
    }
    let attribute = Der::only(Der::only(info.take(SEQUENCE)?, SET)?, SEQUENCE)?;
    let mut attribute = Der(attribute);
    if attribute.take(OID)? != COMMON_NAME {
        return None;
    }
    let name = attribute.take(UTF8_STRING)?;
    attribute.end()?;
    let point = info.take(SEQUENCE)?.strip_prefix(P256_INFO)?;
    let point = <[u8; POINT_BYTES]>::try_from(point).ok().filter(|point| point[0] == 0x04)?;
    if !info.take(CONTEXT_0)?.is_empty() {
        return None;
    }
    info.end()?;
    if request.take(SEQUENCE)? != ECDSA_WITH_SHA256 {
        return None;
    }
    request.take(BIT_STRING)?;
    request.end()?;
    Some((name, point))
}

fn signed(der: &[u8], point: &[u8]) -> Option<()> {
    let mut request = Der(Der::only(der, SEQUENCE)?);
    let (_, _, info) = request.next()?;
    request.next()?;
    let signature = request.take(BIT_STRING)?.strip_prefix(&[0])?;
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, point).verify(info, signature).ok()
}
