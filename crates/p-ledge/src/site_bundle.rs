//! The site bundle: what an administrator sends a person so that their pledge can be set up
//! (`doc/approval-formats.md`, section 10).

use std::net::Ipv4Addr;

use p_act::broker::is_release_tag;
use p_act::sign::PublicKey;
use p_act::url_rule::is_dns_name;
use p_act::{CallId, DocumentHash, Timestamp};

use crate::backup::Backup;
use crate::config::BrokerEntry;
use crate::setup_code::{SetupCode, Tagged};
use crate::strict::{FormatError, Members, is_site_name, wrong};
use crate::vpn::Vpn;

/// A bundle's document is at most this many bytes.
pub const MAX_DOC_BYTES: usize = 256 * 1024;
/// A bundle's file is at most this many bytes.
pub const MAX_FILE_BYTES: usize = 512 * 1024;

/// The pledge a site has pinned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The release's tag.
    pub tag: String,
    /// The digest of the release's package.
    pub sha256: DocumentHash,
}

/// What a bundle says.
#[derive(Debug, Clone)]
pub struct Content {
    /// The site's name.
    pub site: String,
    /// The person it was made for.
    pub person: String,
    /// The invitation: a random id, a UUID.
    pub invite: String,
    /// From this time on it is void.
    pub expires: Timestamp,
    /// The broker as `config.json` gets it, with the three anchors: the TLS root, as its `site_ca` the approvals CA,
    /// and the SSH CA.
    pub broker: BrokerEntry,
    /// The site's SSH CA, which certifies its hosts' keys.
    pub ssh_ca: PublicKey,
    /// The pinned pledge.
    pub release: Release,
    /// The site's VPN, if it has one for persons.
    pub vpn: Option<Vpn>,
    /// Where this person's Mac backs up, if the site says.
    pub backup: Option<Backup>,
}

/// A bundle whose tag verified.
#[derive(Debug, Clone)]
pub struct SiteBundle {
    doc: Vec<u8>,
    content: Content,
}

fn is_address(s: &str) -> bool {
    s.rsplit_once(':').is_some_and(|(host, port)| {
        (is_dns_name(host) || host.parse::<Ipv4Addr>().is_ok())
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|p| p > 0)
    })
}

impl SiteBundle {
    /// Reads a bundle's file: the tag is checked under `code` first, and only then is the document read. Whether it
    /// has expired is the caller's to judge.
    ///
    /// # Errors
    ///
    /// [`FormatError`]: the envelope or the document breaks the format, or [`FormatError::Tag`].
    pub fn open(file: &[u8], code: &SetupCode) -> Result<Self, FormatError> {
        let mut envelope = Members::parse_line(file, MAX_FILE_BYTES)?;
        let doc = envelope.base64("doc")?;
        let mac = envelope.base64("mac")?;
        envelope.finish()?;
        code.check(Tagged::PledgeSetup, &doc, &mac)?;
        let content = read(&doc)?;
        Ok(Self { doc, content })
    }

    /// The release a bundle names, read without the format's rules from a bundle whose tag verified under `code`: for
    /// the words of a refusal, which say what the bundle was made for. Nothing of the bundle is taken by it.
    #[must_use]
    pub fn named_release(file: &[u8], code: &SetupCode) -> Option<String> {
        let mut envelope = Members::parse_line(file, MAX_FILE_BYTES).ok()?;
        let doc = envelope.base64("doc").ok()?;
        let mac = envelope.base64("mac").ok()?;
        code.check(Tagged::PledgeSetup, &doc, &mac).ok()?;
        let mut document = Members::parse(&doc, MAX_DOC_BYTES).ok()?;
        document.object("release").ok()?.name("tag", "a release's tag", is_release_tag).ok()
    }

    /// What it says.
    #[must_use]
    pub fn content(&self) -> &Content {
        &self.content
    }

    /// The digest of its document, which an enrolment request names.
    #[must_use]
    pub fn hash(&self) -> DocumentHash {
        DocumentHash::of(&self.doc)
    }
}

fn read(doc: &[u8]) -> Result<Content, FormatError> {
    let mut m = Members::parse(doc, MAX_DOC_BYTES)?;
    m.header("pledge-setup")?;
    let site = m.name("site", "a site's name", is_site_name)?;
    let person = m.name("person", "a person's name", p_ermit::text::is_login)?;
    let invite = m.name("invite", "a version 4 UUID", |s| CallId::parse(s).is_ok())?;
    let expires = m.parsed("expires", "a UTC time to the second", |s| s.parse().ok())?;
    let mut b = m.object("broker")?;
    let address = b.name("address", "host:port", is_address)?;
    let server_name = b.name("server_name", "a DNS name", is_dns_name)?;
    b.finish()?;
    let tls_root = m.pem("tls_root")?;
    let approvals_ca = m.key("approvals_ca")?;
    let ssh_ca = m.key("ssh_ca")?;
    let mut r = m.object("release")?;
    let tag = r.name("tag", "a release's tag", is_release_tag)?;
    let sha256 = r.parsed("sha256", "a digest, sha256:<64 hex digits>", |s| s.parse().ok())?;
    r.finish()?;
    let vpn = m.has("vpn").then(|| m.object("vpn")).transpose()?;
    let backup = m.has("backup").then(|| m.object("backup")).transpose()?;
    m.finish()?;

    if tls_root.matches("-----BEGIN CERTIFICATE-----").count() != 1 {
        return Err(wrong("tls_root", "one PEM certificate"));
    }
    let mut broker = BrokerEntry {
        address,
        server_name: Some(server_name),
        tls_root,
        site_ca: approvals_ca.to_string(),
        ssh_ca: None,
        site: Some(site.clone()),
    };
    broker.check().map_err(|_| wrong("tls_root", "one PEM certificate of another key than the approvals CA's"))?;
    broker.ssh_ca = Some(ssh_ca.to_string());
    broker.check().map_err(|_| wrong("ssh_ca", "another key than the approvals CA's and the TLS root's"))?;
    let vpn = vpn.map(|m| Vpn::read(m, &broker.tls_root, &approvals_ca, &ssh_ca)).transpose()?;
    let backup = backup.map(|m| Backup::read(m, &broker.tls_root, &approvals_ca, &ssh_ca, vpn.as_ref())).transpose()?;
    Ok(Content { site, person, invite, expires, broker, ssh_ca, release: Release { tag, sha256 }, vpn, backup })
}
