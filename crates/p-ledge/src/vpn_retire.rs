//! What ends a VPN key (`adr/vpn-profiles-on-a-mac.md`, "What ends a VPN key"): the command that retires it
//! (`vpn.retire`, which is `pledge keys retire vpn`), the line `pledge keys list` shows for it, and the question whether
//! one is there, which a first setup asks.
//!
//! An expiry ends no key, a setup again keeps it, and retiring one of the four approval keys does not retire it.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::control::{Code, PRESENCE_TIMEOUT, presence_within};
use crate::dialog::Wait;
use crate::error::{Error, Result};
use crate::paths::check_private;
use crate::shared::Shared;
use crate::vpn_key::{DIR_NAME, FILE_NAME, VpnKey, is_there};
use crate::vpn_state::{CERTIFICATE_FILE, PROFILE_FILE, SITE_FILE, TLS_ROOT_FILE, kept, site_of};

/// Whether a VPN key lies in the state directory `state`, whatever it is: a first setup takes none that is there.
///
/// # Errors
///
/// [`Error::Io`] if the place cannot be examined.
pub(crate) fn is_held(state: &Path) -> Result<bool> {
    is_there(&state.join(DIR_NAME).join(FILE_NAME))
}

/// What `keys.list` says of the VPN key, beside the keys: `None` where there is none. A key that cannot be used is
/// listed all the same, since retiring is the way out of it.
pub(crate) fn listed(state: &Path) -> Option<Value> {
    let unusable = |code: &str, problem: &dyn std::fmt::Display| {
        Some(json!({"usable": false, "code": code, "problem": problem.to_string()}))
    };
    let held = match VpnKey::held(state) {
        Ok(Some(held)) => held,
        Ok(None) => return None,
        Err(e) => return unusable("bad-vpn-key", &e),
    };
    match kept(state) {
        // A certificate kept for another key is not this key's.
        Ok(Some(certificate)) if certificate.key[..] == *held.point() => {
            Some(json!({"usable": true, "certificate": true, "not_after": certificate.not_after.to_string()}))
        }
        Ok(_) => Some(json!({"usable": true, "certificate": false})),
        Err(e) => unusable("unavailable", &e),
    }
}

/// The line of `pledge keys list` for what [`listed`] gave.
#[must_use]
pub(crate) fn line(vpn: &Value) -> String {
    let show = |name: &str| crate::outside::text(vpn[name].as_str().unwrap_or(""));
    let what = match (vpn["usable"] == true, vpn["certificate"] == true) {
        (false, _) => format!("cannot be used: {}", show("problem")),
        (true, true) => format!("certificate until {}", show("not_after")),
        (true, false) => "no certificate".to_owned(),
    };
    format!("vpn     {what}\n")
}

fn unavailable(what: &str, e: &dyn std::fmt::Display) -> Code {
    eprintln!("pledge: vpn.retire: {}", crate::outside::bounded(&format!("{what}: {e}"), 300));
    Code::Unavailable
}

/// The names in `vpn/` that hold the key, what pledge kept for it and a profile written with it, with what status says
/// of the profile, the copy of `tls_root` which `security` read (written whether or not the trust was then given), and
/// `site.json`, the bundle's `vpn` that the key's certificates are checked against: a site that replaces its VPN CA
/// reaches a person through this and a setup again. The IPsec trust in `tls_root` stays.
fn ends_with_the_key(name: &str) -> bool {
    name == SITE_FILE
        || name == format!("{SITE_FILE}.new")
        || name == CERTIFICATE_FILE
        || name == format!("{CERTIFICATE_FILE}.new")
        || name == PROFILE_FILE
        || name == format!("{PROFILE_FILE}.new")
        || name == TLS_ROOT_FILE
        || name == format!("{TLS_ROOT_FILE}.new")
        || name == format!("{FILE_NAME}.new")
        || name.contains(".mobileconfig")
}

/// The command: retires the VPN key, while `pledge serve` runs.
///
/// After one presence check that names the site and says that the VPN key is deleted, and under the lock that every key
/// is made and retired under, it deletes the certificate pledge keeps for the key and its start, the profile file, the copy of `tls_root`, the bundle's `vpn`
/// (`site.json`), and last the key itself, so that a failure in between leaves a key that can be retired again. Then it records
/// `vpn-key-retired`.
///
/// # Errors
///
/// A [`Code`]: `not-found` where pledge holds no VPN key, `presence-denied`, `unavailable`.
pub fn retire(shared: &Shared) -> std::result::Result<Value, Code> {
    let state = shared.state_dir();
    if !is_held(state).map_err(|e| unavailable("the VPN key cannot be examined", &e))? {
        return Err(Code::NotFound);
    }
    let site = site_of(state).ok().flatten().map(|site| site.site);
    let question = match &site {
        Some(site) => format!("retire the VPN key for the site {site} (it is deleted)"),
        None => "retire the VPN key (it is deleted)".to_owned(),
    };
    presence_within(shared, &question, &Wait::up_to(PRESENCE_TIMEOUT))?;
    let _making = shared.lock_making().map_err(|_| Code::Unavailable)?;
    // The same once more: it may have gone while the question was open.
    if !is_held(state).map_err(|e| unavailable("the VPN key cannot be examined", &e))? {
        return Err(Code::NotFound);
    }
    let dir = state.join(DIR_NAME);
    check_private(&dir, true).map_err(|e| unavailable("the directory of the VPN key cannot be used", &e))?;
    let certificate = match kept(state) {
        Ok(kept) => kept.is_some(),
        // What is there is not a certificate pledge reads; it goes all the same.
        Err(_) => dir.join(CERTIFICATE_FILE).exists(),
    };
    remove(&dir).map_err(|e| unavailable("the VPN key could not be deleted", &e))?;
    shared.event("vpn-key-retired", json!({"site": site, "certificate": certificate}));
    Ok(json!({"site": site, "certificate": certificate}))
}

fn remove(dir: &Path) -> Result<()> {
    let context = |what: String| Error::io(what);
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).map_err(context(format!("reading {}", dir.display())))? {
        let name = entry.map_err(context(format!("reading {}", dir.display())))?.file_name();
        if let Some(name) = name.to_str().filter(|name| ends_with_the_key(name)) {
            names.push(name.to_owned());
        }
    }
    // The key last.
    let key = dir.join(FILE_NAME);
    for path in names.iter().map(|name| dir.join(name)).chain([key]) {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(Error::io(format!("deleting {}", path.display()))(e));
            }
            _ => {}
        }
    }
    fs::File::open(dir).and_then(|dir| dir.sync_all()).map_err(Error::io(format!("deleting in {}", dir.display())))
}

/// What `pledge keys retire vpn` tells the person after the answer `data` of `vpn.retire`.
#[must_use]
pub(crate) fn told(data: &Value) -> Vec<String> {
    let site = data["site"].as_str().map(crate::outside::text);
    let mut told = vec![format!(
        "the VPN key is deleted{}, with the profile file, the certificate and the VPN settings of the bundle pledge kept for it",
        site.as_ref().map_or(String::new(), |site| format!(" for the site {site}"))
    )];
    if let Some(site) = &site {
        told.push(format!(
            "on a Mac, remove the profile `{site} VPN` in System Settings: that removes the key's copy in the login keychain"
        ));
    }
    told.push(
        "tell an administrator: the certificate stays good at the gateway until it expires or the site revokes it"
            .into(),
    );
    told
}
