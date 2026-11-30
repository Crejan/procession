//! The enrolment request: what a person's pledge sends back once it has made its keys (`doc/approval-formats.md`,
//! section 12). It answers one site bundle and carries a tag under the same one-time code.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::sign::{PublicKey, sign_enrolment, signature_to_base64, verify_enrolment};
use p_act::sshsig::SshsigSigner;
use p_act::{CallId, DocumentHash, Timestamp};
use serde::Serialize;

use crate::setup_code::{SetupCode, Tagged};
use crate::site_bundle::SiteBundle;
use crate::strict::{FormatError, Members, is_site_name, wrong};

/// A request's document is at most this many bytes.
pub const MAX_DOC_BYTES: usize = 4 * 1024;
/// A request's file is at most this many bytes.
pub const MAX_FILE_BYTES: usize = 16 * 1024;

/// The four keys pledge makes for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    /// Approvals the person was asked for.
    pub confirmed: PublicKey,
    /// Approvals given without asking.
    pub automatic: PublicKey,
    /// Agents' certificates.
    pub delegation: PublicKey,
    /// pledge's sign-in to the broker, and this request.
    pub connection: PublicKey,
}

/// A request whose tag and signature verified.
#[derive(Debug, Clone)]
pub struct Enrolment {
    /// The site's name.
    pub site: String,
    /// The person.
    pub person: String,
    /// The bundle's invitation.
    pub invite: String,
    /// The digest of the bundle's document.
    pub bundle: DocumentHash,
    /// When pledge made it, by its own clock. Nothing is decided on it.
    pub at: Timestamp,
    /// The person's keys.
    pub keys: Keys,
}

#[derive(Serialize)]
struct Doc<'a> {
    v: u8,
    #[serde(rename = "type")]
    kind: &'a str,
    site: &'a str,
    person: &'a str,
    invite: &'a str,
    bundle: String,
    at: String,
    keys: DocKeys,
}

#[derive(Serialize)]
struct DocKeys {
    confirmed: String,
    automatic: String,
    delegation: String,
    connection: String,
}

#[derive(Serialize)]
struct Envelope {
    doc: String,
    doc_sig: String,
    mac: String,
}

fn to_line(value: &impl Serialize) -> Result<Vec<u8>, FormatError> {
    serde_json::to_vec(value).map_err(|_| FormatError::NotAnObject)
}

impl Enrolment {
    /// Writes the file of the request that answers `bundle`, signed by `connection` (the key `keys.connection`) and
    /// tagged under `code`. What it returns has been read back, so a signer that is another key is refused here.
    ///
    /// # Errors
    ///
    /// [`FormatError`]: the signing failed, or what came of it is not a request [`open`](Self::open) takes.
    pub fn write(
        bundle: &SiteBundle,
        code: &SetupCode,
        keys: &Keys,
        at: Timestamp,
        connection: &(impl SshsigSigner + ?Sized),
    ) -> Result<Vec<u8>, FormatError> {
        let content = bundle.content();
        let doc = to_line(&Doc {
            v: 1,
            kind: "enrolment",
            site: &content.site,
            person: &content.person,
            invite: &content.invite,
            bundle: bundle.hash().to_string(),
            at: at.to_string(),
            keys: DocKeys {
                confirmed: keys.confirmed.to_string(),
                automatic: keys.automatic.to_string(),
                delegation: keys.delegation.to_string(),
                connection: keys.connection.to_string(),
            },
        })?;
        let sig = sign_enrolment(connection, &doc)?;
        let mut file = to_line(&Envelope {
            doc: STANDARD.encode(&doc),
            doc_sig: signature_to_base64(&sig),
            mac: STANDARD.encode(code.tag(Tagged::Enrolment, &doc)),
        })?;
        file.push(b'\n');
        Self::open(&file, code)?;
        Ok(file)
    }

    /// Reads a request's file: the tag is checked under `code`, then the document is read, then its signature is
    /// verified by the connection key in it. Whether it answers a given bundle is the caller's to judge.
    ///
    /// # Errors
    ///
    /// [`FormatError`].
    pub fn open(file: &[u8], code: &SetupCode) -> Result<Self, FormatError> {
        let mut envelope = Members::parse_line(file, MAX_FILE_BYTES)?;
        let doc = envelope.base64("doc")?;
        let sig = envelope.signature("doc_sig")?;
        let mac = envelope.base64("mac")?;
        envelope.finish()?;
        code.check(Tagged::Enrolment, &doc, &mac)?;
        let request = read(&doc)?;
        verify_enrolment(&request.person, &request.keys.connection, &sig, &doc)?;
        Ok(request)
    }
}

fn read(doc: &[u8]) -> Result<Enrolment, FormatError> {
    let mut m = Members::parse(doc, MAX_DOC_BYTES)?;
    m.header("enrolment")?;
    let site = m.name("site", "a site's name", is_site_name)?;
    let person = m.name("person", "a person's name", p_ermit::text::is_login)?;
    let invite = m.name("invite", "a version 4 UUID", |s| CallId::parse(s).is_ok())?;
    let bundle = m.parsed("bundle", "a digest, sha256:<64 hex digits>", |s| s.parse().ok())?;
    let at = m.parsed("at", "a UTC time to the second", |s| s.parse().ok())?;
    let mut k = m.object("keys")?;
    let keys = Keys {
        confirmed: k.key("confirmed")?,
        automatic: k.key("automatic")?,
        delegation: k.key("delegation")?,
        connection: k.key("connection")?,
    };
    k.finish()?;
    m.finish()?;
    let all = [&keys.confirmed, &keys.automatic, &keys.delegation, &keys.connection];
    if all.iter().enumerate().any(|(i, key)| all[..i].contains(key)) {
        return Err(wrong("keys", "four different keys"));
    }
    Ok(Enrolment { site, person, invite, bundle, at, keys })
}
