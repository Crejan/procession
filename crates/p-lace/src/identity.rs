//! Who is calling, learned in exactly one way per entrance (SPEC 5), as functions that take what the transport saw and
//! return a decision; nothing here opens a socket. The listeners (later) pass the TCP peer address, the headers, or
//! the credentials of a Unix peer.

use std::net::IpAddr;

use ipnet::IpNet;

use crate::config::{is_header_name, parse_net, ConfigError, ServerConfig};
use crate::model::{Actor, Surface};
use crate::validate;

/// Most groups one request may assert.
pub const MAX_ASSERTED_GROUPS: usize = 256;

/// A person as an entrance learned them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Login.
    pub login: String,
    /// Groups of this request.
    pub groups: Vec<String>,
    /// Display name, possibly empty.
    pub name: String,
    /// Mail, possibly empty.
    pub mail: String,
}

impl Identity {
    /// The caller, for `surface`.
    #[must_use]
    pub fn actor(&self, surface: Surface) -> Actor {
        Actor { login: self.login.clone(), groups: self.groups.clone(), ..Actor::new("", &[], surface) }
    }
}

/// Why a request's identity headers are refused. Both are HTTP 400; the first is logged as a warning (SPEC 5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyError {
    /// An identity header from a peer that is not a trusted proxy: a misconfigured proxy or a direct caller.
    UntrustedPeer,
    /// A header that is repeated, or whose value is not a login, group list, name or mail (the member is named).
    Malformed(&'static str),
}

/// The proxy entrance: which peers may assert identity, and under which header names.
#[derive(Debug, Clone)]
pub struct ProxyTrust {
    nets: Vec<IpNet>,
    user: String,
    groups: String,
    name: String,
    email: String,
}

impl ProxyTrust {
    /// From `[server]`.
    ///
    /// # Errors
    /// A prefix or header name that does not parse (`Config::check` refuses these first).
    pub fn new(s: &ServerConfig) -> Result<Self, ConfigError> {
        let bad = |m: &str, w: &str| ConfigError { file: "<server>".into(), member: m.into(), why: w.into() };
        let nets = s
            .trusted_proxies
            .iter()
            .map(|n| parse_net(n).ok_or_else(|| bad("server.trusted_proxies", "has an entry that is not an address or prefix")))
            .collect::<Result<Vec<_>, _>>()?;
        if ![&s.user_header, &s.groups_header, &s.name_header, &s.email_header].iter().all(|h| is_header_name(h)) {
            return Err(bad("server.*_header", "is not a header name"));
        }
        Ok(Self {
            nets,
            user: s.user_header.to_ascii_lowercase(),
            groups: s.groups_header.to_ascii_lowercase(),
            name: s.name_header.to_ascii_lowercase(),
            email: s.email_header.to_ascii_lowercase(),
        })
    }

    /// Whether `peer` (the TCP peer address, and nothing else: never `X-Forwarded-For`) may assert identity. An IPv4
    /// address mapped into IPv6 counts as the IPv4 address.
    #[must_use]
    pub fn is_trusted(&self, peer: IpAddr) -> bool {
        let peer = peer.to_canonical();
        self.nets.iter().any(|n| n.contains(&peer))
    }

    fn values<'a>(headers: &'a [(&'a str, &'a str)], lower_name: &str) -> Vec<&'a str> {
        headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case(lower_name)).map(|(_, v)| *v).collect()
    }

    /// Decide who a request is. `headers` is every (name, value) of the request.
    ///
    /// - No identity header: `Ok(None)` (the entrance answers 401, or looks at a bearer token).
    /// - An identity header from an untrusted peer: [`ProxyError::UntrustedPeer`], never "anonymous".
    /// - A trusted peer without a login header: `Ok(None)`.
    /// - A trusted peer with the login: the person; groups are split at commas, trimmed, empty entries dropped.
    ///
    /// # Errors
    /// [`ProxyError`], see above.
    pub fn identify(&self, peer: IpAddr, headers: &[(&str, &str)]) -> Result<Option<Identity>, ProxyError> {
        let user = Self::values(headers, &self.user);
        let groups = Self::values(headers, &self.groups);
        let name = Self::values(headers, &self.name);
        let email = Self::values(headers, &self.email);
        if user.is_empty() && groups.is_empty() && name.is_empty() && email.is_empty() {
            return Ok(None);
        }
        if !self.is_trusted(peer) {
            return Err(ProxyError::UntrustedPeer);
        }
        if user.len() > 1 {
            return Err(ProxyError::Malformed("login header repeated"));
        }
        if groups.len() > 1 || name.len() > 1 || email.len() > 1 {
            return Err(ProxyError::Malformed("identity header repeated"));
        }
        // Whole values first: `trim` would otherwise swallow a control character such as U+0085 that counts as space.
        for (member, vals) in [("login", &user), ("groups", &groups), ("name", &name), ("mail", &email)] {
            if vals.iter().any(|v| validate::plain(v, member, 8192).is_err()) {
                return Err(ProxyError::Malformed(member));
            }
        }
        let login = user.first().map_or("", |s| s.trim());
        if login.is_empty() {
            return Ok(None);
        }
        validate::account(login, "login").map_err(|_| ProxyError::Malformed("login"))?;
        let mut list: Vec<String> = Vec::new();
        for g in groups.first().map_or("", |s| *s).split(',').map(str::trim).filter(|g| !g.is_empty()) {
            validate::account(g, "groups").map_err(|_| ProxyError::Malformed("groups"))?;
            if !list.iter().any(|x| x == g) {
                list.push(g.to_owned());
            }
            if list.len() > MAX_ASSERTED_GROUPS {
                return Err(ProxyError::Malformed("groups"));
            }
        }
        let name = name.first().map_or("", |s| s.trim());
        validate::plain(name, "name", validate::MAX_NAME).map_err(|_| ProxyError::Malformed("name"))?;
        let mail = email.first().map_or("", |s| s.trim());
        validate::plain(mail, "mail", validate::MAX_LABEL_VALUE).map_err(|_| ProxyError::Malformed("mail"))?;
        Ok(Some(Identity { login: login.to_owned(), groups: list, name: name.to_owned(), mail: mail.to_owned() }))
    }
}

// --- the Unix socket -----------------------------------------------------------------------------------------

/// What the local account database says; a trait so that tests need no particular accounts.
pub trait LocalAccounts {
    /// The login of `uid`, if it has one.
    fn login(&self, uid: u32) -> Option<String>;
    /// The names of the groups of `login` (with primary group `gid`), from NSS.
    fn groups(&self, login: &str, gid: u32) -> Vec<String>;
}

/// The system's account database: `getpwuid` through p-ermit, `getgrouplist` and group names through `nix`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemAccounts;

impl LocalAccounts for SystemAccounts {
    fn login(&self, uid: u32) -> Option<String> {
        p_ermit::peer::account_of(uid)
    }

    fn groups(&self, login: &str, gid: u32) -> Vec<String> {
        use nix::unistd::{Gid, Group};
        let Ok(c) = std::ffi::CString::new(login) else { return Vec::new() };
        let mut names: Vec<String> =
            group_ids(&c, gid).into_iter().filter_map(|g| Group::from_gid(Gid::from_raw(g)).ok().flatten().map(|g| g.name)).collect();
        names.sort();
        names.dedup();
        names
    }
}

/// The group ids of `login` with primary group `gid`, from `getgrouplist` (nix does not offer it on macOS).
fn group_ids(login: &std::ffi::CStr, gid: u32) -> Vec<u32> {
    let mut size: libc::c_int = 64;
    loop {
        let mut buffer = vec![0_u32; usize::try_from(size).unwrap_or(64)];
        let mut count = size;
        // SAFETY: `login` is NUL-terminated; `buffer` holds `count` entries of 4 bytes, which is the size
        // `getgrouplist` is told, and it writes at most that many and sets `count` to the number it wanted or wrote.
        let status = unsafe { libc::getgrouplist(login.as_ptr(), gid as _, buffer.as_mut_ptr().cast(), &raw mut count) };
        if status >= 0 {
            buffer.truncate(usize::try_from(count).unwrap_or(0));
            return buffer;
        }
        // Too small: it says how many it needs. Give up on an answer that does not grow, or is absurd.
        if count <= size || count > 65_536 {
            return Vec::new();
        }
        size = count;
    }
}

/// Why a local peer is not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocketError {
    /// The uid has no login.
    NoAccount,
    /// The login is not one the register can carry (see `validate::account`).
    BadLogin,
}

/// Identity of a caller on the local socket: the kernel's uid, the passwd name, the groups from NSS. Root is an
/// administrator (`is_root`). Every local account may connect.
///
/// # Errors
/// [`SocketError`].
pub fn socket_identity(uid: u32, gid: u32, accounts: &dyn LocalAccounts) -> Result<(Identity, bool), SocketError> {
    let login = accounts.login(uid).ok_or(SocketError::NoAccount)?;
    validate::account(&login, "login").map_err(|_| SocketError::BadLogin)?;
    let groups: Vec<String> = accounts.groups(&login, gid).into_iter().filter(|g| validate::account(g, "groups").is_ok()).collect();
    Ok((Identity { login, groups, name: String::new(), mail: String::new() }, uid == 0))
}

/// The caller for a local peer, as an [`Actor`] of surface `Cli`.
///
/// # Errors
/// [`SocketError`].
pub fn socket_actor(uid: u32, gid: u32, accounts: &dyn LocalAccounts) -> Result<Actor, SocketError> {
    let (id, root) = socket_identity(uid, gid, accounts)?;
    let mut a = id.actor(Surface::Cli);
    a.is_root = root;
    Ok(a)
}
