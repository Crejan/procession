//! The VPN in a person's onboarding (`doc/approval-formats.md`, sections 10 and 12): the bundle's `vpn` member, and the
//! certificate signing request for the key pledge makes for it. The certificate that comes back is
//! [`crate::vpn_certificate`].

use p_act::broker_tls::anchors_distinct;
use p_act::sign::PublicKey;
use p_act::url_rule::is_dns_name;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1, EcdsaKeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

use crate::strict::{FormatError, Members, wrong};
use crate::x509::{
    BIT_STRING, CONTEXT_0, Certificate, Der, ECDSA_WITH_SHA256, INTEGER, OID, P256_INFO, POINT_BYTES, SEQUENCE, SET,
    UTF8_STRING, element, pem_certificate,
};

/// A signing request is at most this many bytes of DER.
pub const MAX_REQUEST_BYTES: usize = 1024;

const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];

/// The key exchange the site's responder takes for a profile pledge writes (`vpn.key_exchange`,
/// `doc/approval-formats.md`, section 10).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyExchange {
    /// X25519 alone. What a bundle without the member says, and what a bundle of before the member means.
    #[default]
    Classical,
    /// X25519 with ML-KEM-768 added, on a Mac that takes it.
    Hybrid,
}

impl KeyExchange {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "classical" => Some(Self::Classical),
            "hybrid" => Some(Self::Hybrid),
            _ => None,
        }
    }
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
    /// The DNS name under which the site names its segments' identities.
    pub domain: String,
    /// Where pledge renews the VPN certificate: `https://<DNS name>` or `https://<DNS name>:<port>`.
    pub signer: String,
    /// The key exchange the site's responder takes: `classical` where the bundle says nothing.
    pub key_exchange: KeyExchange,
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
        let domain = m.name("domain", "a DNS name", is_dns_name)?;
        let signer = m.name("signer", "https://<DNS name> or https://<DNS name>:<port>", is_signer)?;
        let key_exchange = if m.has("key_exchange") {
            m.parsed("key_exchange", "\"classical\" or \"hybrid\"", KeyExchange::parse)?
        } else {
            KeyExchange::Classical
        };
        m.finish()?;
        let one = || wrong("client_ca", "one PEM certificate");
        let der = pem_certificate(&client_ca).ok_or_else(one)?;
        let ca = Certificate::read(&der).ok_or_else(one)?;
        if !ca.is_ca {
            return Err(wrong("client_ca", "a CA's certificate"));
        }
        let root = pem_certificate(tls_root).ok_or_else(|| wrong("tls_root", "one PEM certificate"))?;
        let root = Certificate::read(&root).ok_or_else(|| wrong("tls_root", "one PEM certificate"))?;
        let same = |anchor: &PublicKey| anchors_distinct(&client_ca, &anchor.to_string()).is_err();
        if ca.key_info == root.key_info || same(approvals_ca) || same(ssh_ca) {
            return Err(wrong("client_ca", "another key than the TLS root's, the approvals CA's and the SSH CA's"));
        }
        Ok(Self { server, remote_id, client_ca, domain, signer, key_exchange })
    }
}

/// Whether `url` is the form a bundle names its signer in: `https`, a DNS name, perhaps a port, and nothing else.
fn is_signer(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| match rest.split_once(':') {
        Some((host, port)) => {
            is_dns_name(host) && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p > 0)
        }
        None => is_dns_name(rest),
    })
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

    /// The request of `person` for the key `key`, whose point is `point`: the one form [`read`](Self::read) takes,
    /// signed by that key and read back.
    ///
    /// # Errors
    /// [`FormatError::Wrong`]; the key did not sign, or what came of it is not a request.
    pub(crate) fn sign(person: &str, point: &[u8; POINT_BYTES], key: &EcdsaKeyPair) -> Result<Self, FormatError> {
        let failed = || wrong("vpn_request", "a signing request signed by its own key");
        let info = info(person, point).ok_or_else(failed)?;
        let signature = key.sign(&SystemRandom::new(), &info).map_err(|_| failed())?;
        let der = element(BIT_STRING, &[&[0], signature.as_ref()])
            .zip(element(SEQUENCE, &[ECDSA_WITH_SHA256]))
            .and_then(|(signature, algorithm)| element(SEQUENCE, &[&info, &algorithm, &signature]))
            .ok_or_else(failed)?;
        Self::read(der, person)
    }

    /// The point of its key: the VPN key, as a certificate over it holds it.
    #[must_use]
    pub fn point(&self) -> &[u8; POINT_BYTES] {
        &self.point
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

/// The signed part of `person`'s request for the key at `point`: version 1, one common name, the key, no attribute.
fn info(person: &str, point: &[u8; POINT_BYTES]) -> Option<Vec<u8>> {
    let attribute = element(SEQUENCE, &[&element(OID, &[COMMON_NAME])?, &element(UTF8_STRING, &[person.as_bytes()])?])?;
    let name = element(SEQUENCE, &[&element(SET, &[&attribute])?])?;
    let key = element(SEQUENCE, &[P256_INFO, point])?;
    element(SEQUENCE, &[&element(INTEGER, &[&[0]])?, &name, &key, &element(CONTEXT_0, &[])?])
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
