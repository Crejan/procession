//! What pledge keeps of a person's VPN beside the VPN key (`SPEC.md`, section 2), and the command that takes the
//! certificate (`vpn.certificate`; `doc/approval-formats.md`, section 14).
//!
//! Files in `vpn/` of the state directory, each 0600 in the directory of mode 0700, written atomically and synced:
//!
//! - `site.json`: the bundle's `vpn`, as a setup (and a setup again) from a bundle with `vpn` leaves it. The checks of a
//!   certificate need its `client_ca` and `domain`. A setup again does not change `client_ca`; retiring the VPN key
//!   deletes the file.
//! - `certificate.json`: the chain and the point of the VPN key it is over, the certificate's start and its end. The
//!   start is what point 6 compares with, so that an older certificate is not taken back after a restart.
//! - `<site>.mobileconfig` and `profile.json`, on a Mac: the profile written for the certificate (`vpn_profile.rs`) and
//!   what `pledge status` says of it. `tls-root.pem`: the site's TLS root, written for `security`.
//!
//! A certificate that fails a check changes no file.

use std::fs;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::Timestamp;
use p_act::url_rule::is_dns_name;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::control::Code;
use crate::error::{Error, Result};
use crate::paths::{check_private, ensure_private_dir};
use crate::pkcs12;
use crate::setup_code::wipe;
use crate::shared::Shared;
use crate::vpn::Vpn;
use crate::vpn_certificate::{Held, POINT_BYTES, Refused, VpnCertificate};
use crate::vpn_key::{DIR_NAME, FILE_NAME as KEY_FILE, VpnKey, put, read};
use crate::vpn_profile;

/// The bundle's VPN, kept.
pub const SITE_FILE: &str = "site.json";
/// The certificate that was taken, kept.
pub const CERTIFICATE_FILE: &str = "certificate.json";
/// What `pledge status` says of the profile that was written.
pub const PROFILE_FILE: &str = "profile.json";
/// The site's TLS root, for `security`.
const TLS_ROOT_FILE: &str = "tls-root.pem";
/// Either JSON file is far below this.
const MAX_BYTES: usize = 16 * 1024;

/// The arguments of `vpn.certificate`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeArgs {
    /// The certificate's file, `<person>-<site>.vpn`, base64.
    file: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteFile {
    v: u32,
    site: String,
    person: String,
    vpn: VpnMembers,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VpnMembers {
    server: String,
    remote_id: String,
    client_ca: String,
    domain: String,
    signer: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CertificateFile {
    v: u32,
    site: String,
    person: String,
    /// The point of the VPN key it is over, in hex.
    key: String,
    not_before: String,
    not_after: String,
    /// The person's certificate, then the intermediate, each in DER, base64.
    chain: [String; 2],
}

/// The site a person's VPN is for, as the last setup from a bundle with `vpn` kept it.
pub(crate) struct Site {
    pub(crate) site: String,
    pub(crate) person: String,
    pub(crate) vpn: Vpn,
}

/// What pledge holds of the certificate for the VPN key.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    /// The point of the key it is over.
    pub(crate) key: [u8; POINT_BYTES],
    /// Its start.
    pub(crate) not_before: Timestamp,
    /// Its end.
    pub(crate) not_after: Timestamp,
}

fn private_dir(state: &Path) -> Result<Option<std::path::PathBuf>> {
    let dir = state.join(DIR_NAME);
    match fs::symlink_metadata(&dir) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io(format!("examining {}", dir.display()))(e)),
    }
    check_private(&dir, true)?;
    Ok(Some(dir))
}

fn file_of<T: for<'de> Deserialize<'de>>(state: &Path, name: &str) -> Result<Option<T>> {
    let Some(path) = private_dir(state)?.map(|dir| dir.join(name)) else { return Ok(None) };
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io(format!("examining {}", path.display()))(e)),
    }
    let bytes = read(&path, MAX_BYTES)?;
    p_ermit::json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| Error::Corrupt { path, problem: format!("is not what pledge writes: {e}") })
}

fn write_file<T: Serialize>(state: &Path, name: &str, content: &T) -> Result<()> {
    let dir = state.join(DIR_NAME);
    ensure_private_dir(&dir)?;
    let path = dir.join(name);
    let mut bytes = serde_json::to_vec_pretty(content).map_err(|e| Error::Refused(e.to_string()))?;
    bytes.push(b'\n');
    let temp = path.with_extension("json.new");
    put(&temp, &path, &bytes).inspect_err(|_| drop(fs::remove_file(&temp)))?;
    fs::File::open(&dir).and_then(|dir| dir.sync_all()).map_err(Error::io(format!("writing {}", path.display())))
}

/// Keeps the VPN of the bundle for `person` at `site`, where it is not kept as it is.
///
/// # Errors
///
/// [`Error`] if the directory is not the person's alone or a file cannot be written.
pub(crate) fn keep_site(state: &Path, site: &str, person: &str, vpn: &Vpn) -> Result<()> {
    let file = SiteFile {
        v: 1,
        site: site.to_owned(),
        person: person.to_owned(),
        vpn: VpnMembers {
            server: vpn.server.clone(),
            remote_id: vpn.remote_id.clone(),
            client_ca: vpn.client_ca.clone(),
            domain: vpn.domain.clone(),
            signer: vpn.signer.clone(),
        },
    };
    if matches!(site_of(state), Ok(Some(held)) if held.site == site && held.person == person && held.vpn == *vpn) {
        return Ok(());
    }
    write_file(state, SITE_FILE, &file)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileFile {
    v: u32,
    site: String,
    /// When pledge wrote it.
    written: String,
    /// The start of the certificate it was written for.
    not_before: String,
    /// The identities it names, in its order.
    identities: Vec<String>,
}

/// What pledge says of the profile it wrote last.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) written: Timestamp,
    /// The start of the certificate it was written for.
    pub(crate) not_before: Timestamp,
    pub(crate) identities: Vec<String>,
}

/// The site pledge keeps; `None` if no setup has kept one.
///
/// # Errors
///
/// [`Error`] if what lies there is not what pledge wrote, or its directory is not the person's alone.
pub(crate) fn site_of(state: &Path) -> Result<Option<Site>> {
    let Some(file) = file_of::<SiteFile>(state, SITE_FILE)? else { return Ok(None) };
    let path = state.join(DIR_NAME).join(SITE_FILE);
    let corrupt = |problem: &str| Error::Corrupt { path: path.clone(), problem: problem.into() };
    if file.v != 1 || !crate::strict::is_site_name(&file.site) || !p_ermit::text::is_login(&file.person) {
        return Err(corrupt("is not what pledge writes"));
    }
    let VpnMembers { server, remote_id, client_ca, domain, signer } = file.vpn;
    if !is_dns_name(&domain) {
        return Err(corrupt("names no domain"));
    }
    Ok(Some(Site { site: file.site, person: file.person, vpn: Vpn { server, remote_id, client_ca, domain, signer } }))
}

/// The certificate pledge holds; `None` if it holds none.
///
/// # Errors
///
/// [`Error`] if what lies there is not what pledge wrote, or its directory is not the person's alone.
pub(crate) fn kept(state: &Path) -> Result<Option<Kept>> {
    let Some(file) = file_of::<CertificateFile>(state, CERTIFICATE_FILE)? else { return Ok(None) };
    let path = state.join(DIR_NAME).join(CERTIFICATE_FILE);
    let corrupt = || Error::Corrupt { path: path.clone(), problem: "is not what pledge writes".into() };
    let key = from_hex(&file.key).ok_or_else(corrupt)?;
    let time = |text: &str| text.parse::<Timestamp>().map_err(|_| corrupt());
    let (not_before, not_after) = (time(&file.not_before)?, time(&file.not_after)?);
    if file.v != 1 || file.chain.iter().any(|der| STANDARD.decode(der).is_err()) || not_after < not_before {
        return Err(corrupt());
    }
    Ok(Some(Kept { key, not_before, not_after }))
}

/// The profile pledge wrote last; `None` if it wrote none.
///
/// # Errors
///
/// [`Error`] if what lies there is not what pledge wrote, or its directory is not the person's alone.
pub(crate) fn written(state: &Path) -> Result<Option<Written>> {
    let Some(file) = file_of::<ProfileFile>(state, PROFILE_FILE)? else { return Ok(None) };
    let path = state.join(DIR_NAME).join(PROFILE_FILE);
    let corrupt = || Error::Corrupt { path: path.clone(), problem: "is not what pledge writes".into() };
    let time = |text: &str| text.parse::<Timestamp>().map_err(|_| corrupt());
    let (written, not_before) = (time(&file.written)?, time(&file.not_before)?);
    if file.v != 1 || !crate::strict::is_site_name(&file.site) || file.identities.is_empty() {
        return Err(corrupt());
    }
    Ok(Some(Written { written, not_before, identities: file.identities }))
}

fn write_certificate(state: &Path, site: &Site, key: &[u8; POINT_BYTES], taken: &VpnCertificate) -> Result<()> {
    let [person, intermediate] = &taken.chain;
    write_file(
        state,
        CERTIFICATE_FILE,
        &CertificateFile {
            v: 1,
            site: site.site.clone(),
            person: site.person.clone(),
            key: hex(key),
            not_before: taken.not_before.to_string(),
            not_after: taken.not_after.to_string(),
            chain: [STANDARD.encode(person), STANDARD.encode(intermediate)],
        },
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Option<[u8; POINT_BYTES]> {
    let digits = text.as_bytes();
    if digits.len() != POINT_BYTES * 2 {
        return None;
    }
    let value = |d: u8| char::from(d).to_digit(16).and_then(|d| u8::try_from(d).ok());
    let mut out = [0_u8; POINT_BYTES];
    for (byte, pair) in out.iter_mut().zip(digits.chunks(2)) {
        *byte = value(pair[0])? << 4 | value(pair[1])?;
    }
    Some(out)
}

fn say(why: &str) {
    eprintln!("pledge: vpn.certificate: {}", crate::outside::bounded(why, 300));
}

/// The code a refused certificate is answered with; the reason is said on pledge's terminal.
fn code_of(refused: &Refused) -> Code {
    match refused {
        Refused::OtherSite => Code::OtherSite,
        Refused::OtherPerson => Code::OtherPerson,
        Refused::NotNewer => Code::NotNewer,
        _ => Code::BadVpnCertificate,
    }
}

/// The profile for `taken`, built and written: the PKCS#12 of the VPN key and the certificate, the `.mobileconfig`
/// around it, and the file `vpn/<site>.mobileconfig`, replaced whole. Nothing of the key or the password is kept
/// beside that file.
fn write_profile(state: &Path, site: &Site, taken: &VpnCertificate) -> Result<std::path::PathBuf> {
    let dir = state.join(DIR_NAME);
    let mut key = read(&dir.join(KEY_FILE), 1024)?;
    let password = vpn_profile::password(&ring::rand::SystemRandom::new());
    let made = password.and_then(|password| {
        let name = format!("{} VPN", site.site);
        let identity =
            pkcs12::Identity { key: &key, certificate: &taken.chain[0], intermediate: &taken.chain[1], name: &name };
        let pkcs12 = pkcs12::build(&identity, &password)?;
        let input = vpn_profile::Input {
            site: &site.site,
            person: &site.person,
            vpn: &site.vpn,
            identities: &taken.identities,
            pkcs12: &pkcs12,
            password: &password,
        };
        let file = vpn_profile::mobileconfig(&input);
        wipe(&mut password.into_bytes());
        file
    });
    wipe(&mut key);
    let file = made?;
    let path = dir.join(format!("{}.mobileconfig", site.site));
    let temp = path.with_extension("mobileconfig.new");
    put(&temp, &path, &file).inspect_err(|_| drop(fs::remove_file(&temp)))?;
    fs::File::open(&dir).and_then(|dir| dir.sync_all()).map_err(Error::io(format!("writing {}", path.display())))?;
    Ok(path)
}

/// What the person is told and what came of the steps that hand the profile over.
struct HandedOver {
    /// Why the site's TLS root is not trusted for the VPN, if it is not.
    trust: Option<String>,
    /// Why `open` did not list the profile, if it did not.
    opened: Option<String>,
}

/// Trusts the site's TLS root for the IPsec policy, where it is not, and has the system list the profile at `file`.
/// The first asks the person, and may wait for the answer, so no lock is held for it.
fn hand_over(shared: &Shared, file: &Path) -> HandedOver {
    HandedOver { trust: trust_for_vpn(shared).err(), opened: shared.host.open(file).err() }
}

fn trust_for_vpn(shared: &Shared) -> std::result::Result<(), String> {
    let root = shared
        .approvals
        .config()
        .broker
        .as_ref()
        .map(|broker| broker.tls_root.clone())
        .ok_or("pledge holds no TLS root of the site")?;
    let state = shared.state_dir();
    let path = state.join(DIR_NAME).join(TLS_ROOT_FILE);
    {
        let _making = shared.making.lock().map_err(|_| "pledge's lock is poisoned".to_owned())?;
        put(&path.with_extension("pem.new"), &path, root.as_bytes()).map_err(|e| e.to_string())?;
    }
    if shared.host.ipsec_trusts(&path) == Ok(true) {
        return Ok(());
    }
    shared.host.trust_for_ipsec(&path)
}

/// The command: takes the certificate's file for the VPN key pledge holds, against the VPN the bundle named.
///
/// A certificate that passes every check is kept (the chain and its start), recorded, and answered with what it names.
/// On a Mac the profile for it is written first, then handed over: the site's TLS root is trusted for the VPN where it
/// is not, and the system lists the profile for the person to install. One that fails a check changes nothing.
///
/// # Errors
///
/// A [`Code`]: `not-built` with a key holder, `no-vpn` where pledge holds no VPN of a bundle or no VPN key,
/// `bad-vpn-key`, `other-site`, `other-person`, `not-newer`, `bad-vpn-certificate` for any other check, `unavailable`
/// where a file cannot be written.
pub fn take(shared: &Shared, args: TakeArgs) -> std::result::Result<Value, Code> {
    let file = STANDARD.decode(args.file).map_err(|_| Code::BadArguments)?;
    // What a setup writes into `vpn/` it writes under this lock.
    let making = shared.making.lock().map_err(|_| Code::Unavailable)?;
    if shared.form != "files" || shared.holders.asks() || crate::setup::names_a_holder(shared)? {
        say("a key holder is in use, and where the VPN key lies with a key holder is open: that is not built");
        return Err(Code::NotBuilt);
    }
    let state = shared.state_dir();
    let unavailable = |what: &str, e: &dyn std::fmt::Display| {
        say(&format!("{what}: {e}"));
        Code::Unavailable
    };
    let site =
        site_of(state).map_err(|e| unavailable("the kept VPN of the bundle cannot be used", &e))?.ok_or_else(|| {
            say("pledge was not set up from a bundle with a VPN");
            Code::NoVpn
        })?;
    let key = VpnKey::held(state)
        .map_err(|e| {
            say(&format!("the VPN key cannot be used: {e}"));
            Code::BadVpnKey
        })?
        .ok_or_else(|| {
            say("pledge holds no VPN key: a setup again from the site's bundle makes one");
            Code::NoVpn
        })?;
    let point = <[u8; POINT_BYTES]>::try_from(key.point()).map_err(|_| Code::BadVpnKey)?;
    // The start of what pledge holds for this key; a certificate for another key is not the one point 6 speaks of.
    let start = kept(state)
        .map_err(|e| unavailable("the kept certificate cannot be used", &e))?
        .filter(|held| held.key == point)
        .map(|held| held.not_before);
    let held = Held { person: &site.person, vpn: &site.vpn, key: &point, start };
    let taken = VpnCertificate::open(&file, &site.site, &held, shared.now()).map_err(|refused| {
        say(&format!("the certificate is refused: {refused}"));
        code_of(&refused)
    })?;
    // The profile first: a failure to write it leaves the certificate untaken, so that the same file can be taken
    // again. A profile written for a certificate that is then not kept is replaced by the next one.
    let profile = shared
        .host
        .writes_profiles()
        .then(|| write_profile(state, &site, &taken))
        .transpose()
        .map_err(|e| unavailable("the profile could not be written", &e))?;
    write_certificate(state, &site, &point, &taken)
        .map_err(|e| unavailable("the certificate could not be kept", &e))?;
    let identities: Vec<&str> = taken.identities.iter().map(|identity| identity.name.as_str()).collect();
    let fingerprint = fingerprint(&taken.chain[0]);
    shared.event(
        "vpn-certificate-taken",
        json!({
            "site": site.site, "person": site.person, "fingerprint": fingerprint,
            "not_before": taken.not_before.to_string(), "not_after": taken.not_after.to_string(),
            "identities": identities,
        }),
    );
    let mut reply = json!({
        "site": site.site, "person": site.person, "not_before": taken.not_before.to_string(),
        "not_after": taken.not_after.to_string(), "identities": identities, "profiles": "not-built",
    });
    let Some(path) = profile else {
        say("the certificate is kept; profiles are written on a Mac only");
        return Ok(reply);
    };
    let remembered = ProfileFile {
        v: 1,
        site: site.site.clone(),
        written: shared.now().to_string(),
        not_before: taken.not_before.to_string(),
        identities: identities.iter().map(|name| (*name).to_owned()).collect(),
    };
    if let Err(e) = write_file(state, PROFILE_FILE, &remembered) {
        // The profile is there and so is the certificate; only what `pledge status` says of it is old.
        say(&format!("the profile is written, but what status says of it could not be kept: {e}"));
    }
    shared.event(
        "vpn-profile-written",
        json!({
            "site": site.site, "person": site.person, "fingerprint": fingerprint,
            "not_before": taken.not_before.to_string(), "identities": identities,
        }),
    );
    drop(making);
    let handed = hand_over(shared, &path);
    let told = vpn_profile::words(&site.site, &path, handed.trust.as_deref(), handed.opened.as_deref());
    for line in &told {
        say(line);
    }
    reply["profiles"] = json!("written");
    reply["profile_file"] = json!(path.to_str());
    reply["opened"] = json!(handed.opened.is_none());
    reply["trusted"] = json!(handed.trust.is_none());
    reply["told"] = json!(told);
    Ok(reply)
}

/// A certificate's fingerprint as `openssl x509 -fingerprint -sha256` prints it.
fn fingerprint(der: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, der);
    digest.as_ref().iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}
