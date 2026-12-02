//! Tokens (SPEC 5.3): for what has no browser. A token is `place_` and 64 hex digits (32 random bytes). Only the
//! SHA-256 of the 32 bytes is kept; the secret is shown once. A presented token is compared against every stored hash
//! in constant time. A scope decides which kinds of request it may make; the owner's decisions about host and person
//! tokens are the two constructors of an [`Actor`] below.

use jiff::{SignedDuration, Timestamp};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::{Refusal, Result};
use crate::model::{Actor, Credential, Person, Surface};
use crate::validate;

/// Every token starts with this.
pub const PREFIX: &str = "place_";
const BYTES: usize = 32;

/// What a token is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Every `GET` of the API (scripts, lifecycle tooling).
    Read,
    /// One host: the notice and `busy` of its resource, and reserve/release of that resource for the login the
    /// request names.
    Host {
        /// The resource.
        resource: String,
    },
    /// A person, for themselves: the API as that person, never an administrator, never the token, import and
    /// resource-administration routes.
    Person {
        /// The person's login.
        login: String,
    },
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Scope::Read => f.write_str("read"),
            Scope::Host { resource } => write!(f, "host:{resource}"),
            Scope::Person { login } => write!(f, "person:{login}"),
        }
    }
}

impl Scope {
    /// `read`, `host:<resource>` or `person:<login>`.
    ///
    /// # Errors
    /// `invalid` (the value is not echoed).
    pub fn parse(s: &str) -> Result<Scope> {
        let scope = if s == "read" {
            Scope::Read
        } else if let Some(r) = s.strip_prefix("host:") {
            validate::word(r, "scope")?;
            Scope::Host { resource: r.to_owned() }
        } else if let Some(l) = s.strip_prefix("person:") {
            validate::account(l, "scope")?;
            Scope::Person { login: l.to_owned() }
        } else {
            return Err(Refusal::invalid("scope", "is not read, host:<resource> or person:<login>").into());
        };
        Ok(scope)
    }
}

/// The kind of request a route is, for [`Scope::permits`]. The router maps each of its routes to one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    /// A `GET` not listed below.
    Read,
    /// `GET resources/<id>/notice`.
    Notice(String),
    /// `GET resources/<id>/busy`.
    Busy(String),
    /// Reserve a resource.
    Reserve(String),
    /// Release a reservation of a resource.
    Release(String),
    /// Any other change a person makes (extend, share, hand over, note, an action).
    Write,
    /// Token administration.
    Tokens,
    /// Import.
    Import,
    /// Create, edit or retire a resource.
    ResourceAdmin,
}

impl Scope {
    /// Whether a token of this scope may make a request of this kind. This is the whole table of 5.3: a host token
    /// is refused for another resource and for every other route; a read token for everything but `GET`; a person
    /// token for token, import and resource-administration routes.
    #[must_use]
    pub fn permits(&self, need: &Need) -> bool {
        use Need::{Busy, Import, Notice, Read, Release, Reserve, ResourceAdmin, Tokens};
        match self {
            Scope::Read => matches!(need, Read | Notice(_) | Busy(_)),
            Scope::Host { resource } => match need {
                Notice(r) | Busy(r) | Reserve(r) | Release(r) => r == resource,
                _ => false,
            },
            Scope::Person { .. } => !matches!(need, Tokens | Import | ResourceAdmin),
        }
    }
}

/// What is stored of a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenRecord {
    /// A short name for `list` and `revoke`: the first 12 hex digits of the hash.
    pub id: String,
    /// SHA-256 of the 32 secret bytes.
    pub hash: [u8; 32],
    /// What it is for.
    pub scope: Scope,
    /// Who made it.
    pub created_by: String,
    /// When.
    pub created: Timestamp,
    /// When it stops working, if it does.
    pub expires: Option<Timestamp>,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn unhex(s: &str) -> Option<[u8; BYTES]> {
    if s.len() != BYTES * 2 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let mut out = [0_u8; BYTES];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn digest(secret: &[u8; BYTES]) -> [u8; 32] {
    Sha256::digest(secret).into()
}

/// Make a token. Returns the secret, to be shown once and not kept, and the record to store.
///
/// # Errors
/// `invalid` for a scope naming something that is not a resource id or a login; `Storage` if the system has no
/// randomness.
pub fn generate(
    scope: Scope,
    created_by: &str,
    now: Timestamp,
    expires: Option<Timestamp>,
) -> Result<(String, TokenRecord)> {
    match &scope {
        Scope::Host { resource } => validate::word(resource, "resource")?,
        Scope::Person { login } => validate::login(login, "login")?,
        Scope::Read => {}
    }
    validate::login(created_by, "created_by")?;
    let mut secret = [0_u8; BYTES];
    getrandom::fill(&mut secret).map_err(|_| crate::Error::Storage("no source of randomness".into()))?;
    let hash = digest(&secret);
    let record =
        TokenRecord { id: hex(&hash[..6]), hash, scope, created_by: created_by.to_owned(), created: now, expires };
    Ok((format!("{PREFIX}{}", hex(&secret)), record))
}

/// The record a presented token belongs to, if it is one of `records` and has not expired. Every record is compared,
/// in constant time each, whatever the outcome: how long this takes tells nothing about which prefix matched.
#[must_use]
pub fn verify<'a>(presented: &str, records: &'a [TokenRecord], now: Timestamp) -> Option<&'a TokenRecord> {
    let secret = unhex(presented.strip_prefix(PREFIX)?)?;
    let hash = digest(&secret);
    let mut found = None;
    for r in records {
        if bool::from(r.hash.ct_eq(&hash)) {
            found = Some(r);
        }
    }
    found.filter(|r| r.expires.is_none_or(|e| e > now))
}

/// The caller of a host token: the login and groups the **request** names, for this one resource, never an
/// administrator, whatever the groups say (the groups count for `reserve_groups` only).
///
/// # Errors
/// `invalid` for a login or group that fails the rule for strings from outside.
pub fn host_actor(resource: &str, login: &str, groups: &[String]) -> Result<Actor> {
    validate::login(login, "login")?;
    groups.iter().try_for_each(|g| validate::account(g, "groups"))?;
    if groups.len() > crate::identity::MAX_ASSERTED_GROUPS {
        return Err(Refusal::invalid("groups", "has too many entries").into());
    }
    let mut a = Actor::new(login, &[], Surface::Host);
    a.groups = groups.to_vec();
    a.credential = Credential::Host { resource: resource.to_owned() };
    Ok(a)
}

/// The caller of a person token: the token's owner, with the groups last asserted through the proxy if that was at
/// most `max_age` ago, else with no group until the person next comes through the proxy. Never an administrator.
#[must_use]
pub fn person_actor(owner: &Person, now: Timestamp, max_age: SignedDuration) -> Actor {
    let mut a = Actor::new(&owner.login, &[], Surface::Api);
    a.groups = owner.fresh_groups(now, max_age).map(<[String]>::to_vec).unwrap_or_default();
    a.credential = Credential::PersonToken;
    a
}

/// One line of `place token list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenView {
    /// Short name.
    pub id: String,
    /// What it is for.
    pub scope: Scope,
    /// Who made it.
    pub created_by: String,
    /// Its end.
    pub expires: Option<Timestamp>,
    /// For a person token: when the groups it would act with were last asserted ("groups as of"); `None` for the
    /// others, and for a person who never came through the proxy.
    pub groups_as_of: Option<Timestamp>,
}

/// The view of `record`; `owner` is the person of a person token, if known.
#[must_use]
pub fn view(record: &TokenRecord, owner: Option<&Person>) -> TokenView {
    TokenView {
        id: record.id.clone(),
        scope: record.scope.clone(),
        created_by: record.created_by.clone(),
        expires: record.expires,
        groups_as_of: match &record.scope {
            Scope::Person { .. } => owner.and_then(|p| p.groups_at),
            _ => None,
        },
    }
}
