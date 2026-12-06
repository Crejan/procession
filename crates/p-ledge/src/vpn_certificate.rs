//! The certificate for a person's VPN, as it comes back to pledge (`doc/approval-formats.md`, section 14): the file
//! `<person>-<site>.vpn`, and the checks, which a renewal's answer passes too. Nothing here keeps or writes anything:
//! a certificate that fails one check changes nothing.

use p_act::Timestamp;
use p_act::limits::CLOCK_TOLERANCE_SECONDS;
use p_ermit::text::is_login;

use crate::strict::{FormatError, Members, is_site_name};
use crate::vpn::Vpn;
pub use crate::x509::POINT_BYTES;
use crate::x509::{Certificate, Der, P256_INFO, SEQUENCE, pem_certificate};

/// A certificate's file is at most this many bytes.
pub const MAX_FILE_BYTES: usize = 16 * 1024;

/// What pledge holds, against which a certificate is judged.
#[derive(Debug, Clone, Copy)]
pub struct Held<'a> {
    /// The person pledge is set up for.
    pub person: &'a str,
    /// The `vpn` of the bundle pledge is set up with.
    pub vpn: &'a Vpn,
    /// The point of the VPN key: that of the signing request pledge sent, or at a renewal of the key it renews with.
    pub key: &'a [u8; POINT_BYTES],
    /// The `notBefore` of the certificate pledge holds for that key, if it holds one.
    pub start: Option<Timestamp>,
}

/// One of the certificate's identities, which gets one profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// `<person>@<segment>.<vpn.domain>`.
    pub name: String,
    /// The segment's label in it.
    pub segment: String,
}

/// A certificate that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpnCertificate {
    /// The person's certificate, then the intermediate that issued it, in DER.
    pub chain: [Vec<u8>; 2],
    /// The person's certificate's start. pledge keeps it: a later one has to start later.
    pub not_before: Timestamp,
    /// The person's certificate's end.
    pub not_after: Timestamp,
    /// Its identities, in the certificate's order; at least one.
    pub identities: Vec<Identity>,
}

/// One of the two certificates of a chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The person's own.
    Person,
    /// The signer's, which issued it.
    Intermediate,
}

impl std::fmt::Display for Which {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Person => "the person's certificate",
            Self::Intermediate => "the intermediate",
        })
    }
}

/// Why a certificate was not taken. A name from the certificate is here in its escape form.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    /// The file breaks the format.
    #[error(transparent)]
    Document(#[from] FormatError),
    /// The document is for another site.
    #[error("it is for another site")]
    OtherSite,
    /// The document is for another person.
    #[error("it is for another person")]
    OtherPerson,
    /// The bundle's `vpn.client_ca` is not a certificate.
    #[error("the VPN's CA does not read as a certificate")]
    Anchor,
    /// Not one PEM certificate, or one pledge cannot read.
    #[error("{0} does not read as one PEM certificate")]
    Unreadable(Which),
    /// The signature is not the issuer's.
    #[error("{0} is not signed by the key that has to have issued it")]
    Signature(Which),
    /// The intermediate's basic constraints do not say that it is a CA's.
    #[error("the intermediate is not a CA's certificate")]
    NotACa,
    /// The person's certificate says that it is a CA's.
    #[error("the person's certificate is a CA's")]
    ACa,
    /// The key of the VPN's root stands where the intermediate belongs.
    #[error("the intermediate holds the key of the VPN's root: the chain is not one of three")]
    NoIntermediate,
    /// Not yet valid, or not valid any more.
    #[error("{0} is not valid now")]
    NotValidNow(Which),
    /// The certificate's key is not the VPN key.
    #[error("the certificate is not for pledge's VPN key")]
    OtherKey,
    /// A name in or under `vpn.domain` that is not this person's identity for one segment.
    #[error("the certificate names `{0}`, which under the VPN's domain is no identity of this person")]
    Name(String),
    /// An identity that is there twice.
    #[error("the certificate names `{0}` twice")]
    Twice(String),
    /// No identity.
    #[error("the certificate has no identity under the VPN's domain")]
    NoIdentity,
    /// Its start is not later than that of the certificate pledge holds.
    #[error("it does not start later than the certificate pledge holds")]
    NotNewer,
}

impl VpnCertificate {
    /// Reads a certificate's file for pledge as it is set up for the site `site`, and checks it at `now`.
    ///
    /// # Errors
    ///
    /// [`Refused`]: the file breaks the format, is for another site or person, or the certificate fails a check of
    /// [`check`](Self::check).
    pub fn open(file: &[u8], site: &str, held: &Held<'_>, now: Timestamp) -> Result<Self, Refused> {
        let mut m = Members::parse_line(file, MAX_FILE_BYTES)?;
        m.header("vpn-certificate")?;
        let for_site = m.name("site", "a site's name", is_site_name)?;
        let for_person = m.name("person", "a person's name", is_login)?;
        let [person, intermediate] = m.pems("chain")?;
        m.finish()?;
        if for_site != site {
            return Err(Refused::OtherSite);
        }
        if for_person != held.person {
            return Err(Refused::OtherPerson);
        }
        Self::check([&person, &intermediate], held, now)
    }

    /// The checks of a certificate, for the document's `chain` and for a renewal's answer: `chain` is the person's
    /// certificate and the intermediate, each one PEM certificate.
    ///
    /// # Errors
    ///
    /// [`Refused`]: the first check that fails.
    pub fn check(chain: [&str; 2], held: &Held<'_>, now: Timestamp) -> Result<Self, Refused> {
        let [person_pem, intermediate_pem] = chain;
        let root = pem_certificate(&held.vpn.client_ca).ok_or(Refused::Anchor)?;
        let root = Certificate::read(&root).ok_or(Refused::Anchor)?;
        let unreadable = |which| move || Refused::Unreadable(which);
        let intermediate_der = pem_certificate(intermediate_pem).ok_or_else(unreadable(Which::Intermediate))?;
        let intermediate = Certificate::read(&intermediate_der).ok_or_else(unreadable(Which::Intermediate))?;
        let person_der = pem_certificate(person_pem).ok_or_else(unreadable(Which::Person))?;
        let person = Certificate::read(&person_der).ok_or_else(unreadable(Which::Person))?;

        if !intermediate.signed_by(&root) {
            return Err(Refused::Signature(Which::Intermediate));
        }
        if !intermediate.is_ca {
            return Err(Refused::NotACa);
        }
        // The root signs its own key too: with it as the "intermediate", what the root signed itself would pass.
        if intermediate.key() == root.key() {
            return Err(Refused::NoIntermediate);
        }
        valid(&intermediate, Which::Intermediate, now)?;
        if !person.signed_by(&intermediate) {
            return Err(Refused::Signature(Which::Person));
        }
        if person.is_ca {
            return Err(Refused::ACa);
        }
        let (not_before, not_after) = valid(&person, Which::Person, now)?;
        let point = Der::only(person.key_info, SEQUENCE).and_then(|info| info.strip_prefix(P256_INFO));
        if point != Some(&held.key[..]) {
            return Err(Refused::OtherKey);
        }
        let names = person.mail_names().ok_or_else(unreadable(Which::Person))?;
        let identities = identities(&names, held.person, &held.vpn.domain)?;
        if held.start.is_some_and(|start| not_before <= start) {
            return Err(Refused::NotNewer);
        }
        Ok(Self { chain: [person_der.to_vec(), intermediate_der.to_vec()], not_before, not_after, identities })
    }
}

/// The certificate's start and end, if it is valid at `now`: the tolerated clock difference at the start, none at the
/// end.
fn valid(certificate: &Certificate<'_>, which: Which, now: Timestamp) -> Result<(Timestamp, Timestamp), Refused> {
    let (not_before, not_after) = certificate.validity().ok_or(Refused::Unreadable(which))?;
    if not_before.unix() > now.unix().saturating_add(CLOCK_TOLERANCE_SECONDS) || now > not_after {
        return Err(Refused::NotValidNow(which));
    }
    Ok((not_before, not_after))
}

/// A name as an error says it.
fn said(name: &[u8]) -> String {
    crate::outside::bounded(&String::from_utf8_lossy(name), crate::outside::MAX_ERROR_CHARS * 2)
}

/// The identities among the e-mail form names of a certificate. A name whose domain is `domain` or lies under it, in
/// whatever case, has to be an identity of `person`; every other name is read for nothing.
fn identities(names: &[&[u8]], person: &str, domain: &str) -> Result<Vec<Identity>, Refused> {
    let mut found: Vec<Identity> = Vec::new();
    for &name in names {
        // A name without an `@` is taken for a domain, so that the domain alone does not pass as another name.
        let host = name.rsplit(|b| *b == b'@').next().unwrap_or(name);
        let under = host.len().checked_sub(domain.len()).is_some_and(|before| {
            host[before..].eq_ignore_ascii_case(domain.as_bytes()) && (before == 0 || host[before - 1] == b'.')
        });
        if !under {
            continue;
        }
        let segment = std::str::from_utf8(name)
            .ok()
            .and_then(|name| name.strip_prefix(person)?.strip_prefix('@')?.strip_suffix(domain)?.strip_suffix('.'))
            .filter(|segment| is_label(segment))
            .ok_or_else(|| Refused::Name(said(name)))?;
        if found.iter().any(|identity| identity.segment == segment) {
            return Err(Refused::Twice(said(name)));
        }
        found.push(Identity { name: format!("{person}@{segment}.{domain}"), segment: segment.to_owned() });
    }
    if found.is_empty() {
        return Err(Refused::NoIdentity);
    }
    Ok(found)
}

/// `[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?`.
fn is_label(label: &str) -> bool {
    let edge = |b: Option<u8>| b.is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    label.len() <= 63
        && edge(label.bytes().next())
        && edge(label.bytes().last())
        && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOMAIN: &str = "vpn.lab.example";

    fn read(name: &[u8]) -> Result<Vec<Identity>, Refused> {
        identities(&[b"eva@users.vpn.lab.example", name], "eva", DOMAIN)
    }

    #[test]
    fn a_name_under_the_vpns_domain_is_this_persons_identity_or_refuses_the_certificate() {
        for other in [
            &b"eva@lab.example"[..],
            b"eva@admins.evilvpn.lab.example",
            b"eva@evilvpn.lab.example",
            b"eva@admins.vpn.lab.example.evil.example",
            b"kim@other.example",
        ] {
            assert_eq!(read(other).expect("read for nothing").len(), 1, "{}", other.escape_ascii());
        }
        let long = format!("eva@{}.{DOMAIN}", "a".repeat(64));
        for refused in [
            &b"eva@admins.VPN.lab.example"[..],
            b"Eva@admins.vpn.lab.example",
            b"evax@admins.vpn.lab.example",
            b"eva@x@admins.vpn.lab.example",
            b"@admins.vpn.lab.example",
            b"eva@-a.vpn.lab.example",
            b"eva@a-.vpn.lab.example",
            b"eva@.vpn.lab.example",
            b"eva@vpn.lab.example",
            b"vpn.lab.example",
            b"admins.vpn.lab.example",
            long.as_bytes(),
        ] {
            let result = read(refused);
            assert!(matches!(result, Err(Refused::Name(_))), "{}: {result:?}", refused.escape_ascii());
        }
        let hostile = read(b"\x1b[31m\xff@admins.vpn.lab.example").expect_err("refused").to_string();
        crate::outside::assert_clean(&hostile, "a refused name");
        assert!(hostile.contains("admins.vpn.lab.example"), "the name is said: {hostile}");
    }
}
