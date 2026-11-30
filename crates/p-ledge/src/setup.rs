//! `pledge setup`, the side of `pledge serve`: from a site bundle and its one-time code to the four keys, `config.json`
//! and the enrolment request (`SPEC.md`, section 7, "Setting pledge up"; the formats are
//! `doc/approval-formats.md`, sections 10 to 12).
//!
//! Everything that can be refused is refused before anything is made. From the first key on nothing is undone: a
//! setup that fails there leaves keys, and a second one says so ([`Code::AlreadyExists`]). It never replaces a key.

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::sign::{Namespace, PublicKey, SignError};
use p_act::sshsig::SshsigSigner;
use ring::digest::{SHA256, digest};
use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject as _;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::config::{BrokerEntry, Config};
use crate::control::{Code, presence_within};
use crate::dialog::{Description, Outcome, Wait};
use crate::enrolment::{Enrolment, Keys};
use crate::holder::KeyType;
use crate::serve::{LinkPlan, start_link};
use crate::setup_code::{SetupCode, wipe_string};
use crate::shared::{KeyInfo, KeyMeta, Shared};
use crate::site_bundle::{Content, SiteBundle};
use crate::strict::FormatError;

/// The purposes of the four keys a setup makes, in the order it makes them.
pub const PURPOSES: [&str; 4] = ["confirmed", "automatic", "delegation", "connection"];

/// The arguments of `setup`. Not `Debug`: one of them is the code.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupArgs {
    /// The bundle's file, base64.
    bundle: String,
    /// The one-time code, as it was typed.
    code: String,
}

/// What a bundle that does not open is refused with. A wrong code and a changed document are one case: the tag says
/// no more.
#[must_use]
pub fn code_of(error: &FormatError) -> Code {
    match error {
        FormatError::Code => Code::BadCode,
        FormatError::Tag => Code::TagMismatch,
        _ => Code::BadBundle,
    }
}

fn say(why: &str) {
    eprintln!("pledge: setup: {}", crate::outside::bounded(why, 300));
}

/// Runs the setup. `gone` says that whoever asked is no longer there: the question closes.
///
/// # Errors
///
/// A [`Code`]. Up to and including the person's no, nothing was made and no file changed.
pub fn run(shared: &Arc<Shared>, args: SetupArgs, gone: &(dyn Fn() -> bool + Sync)) -> Result<Value, Code> {
    let SetupArgs { bundle, code: typed } = args;
    let code = SetupCode::parse(&typed);
    wipe_string(typed);
    let code = code.map_err(|e| code_of(&e))?;
    let file = STANDARD.decode(bundle).map_err(|_| Code::BadArguments)?;
    let bundle = SiteBundle::open(&file, &code).map_err(|e| code_of(&e))?;
    let content = bundle.content();
    check(shared, content)?;
    if content.vpn.is_some() {
        return Err(Code::NotBuilt);
    }
    let plan = LinkPlan::new(&content.broker).map_err(|e| {
        say(&format!("the bundle's broker cannot be used: {e}"));
        Code::BadBundle
    })?;
    ask(shared, content, gone)?;
    // No key is made beside this from here on, and what was true before the question is looked at again.
    let _making = shared.making.lock().map_err(|_| Code::Unavailable)?;
    let members = check(shared, content)?;
    let path = shared.config_file();
    let prepared = Prepared::write(&path, &merged(members, content, &path)?)?;
    let keys = make_keys(shared)?;
    let request = request(shared, &bundle, &code, &keys)
        .map_err(|e| unfinished(shared, &format!("the enrolment request could not be made: {e}")))?;
    // No record, no setup: the entry is there before the configuration names the broker and before the request goes
    // out.
    shared
        .append(entry(&bundle, &keys))
        .map_err(|e| unfinished(shared, &format!("the setup could not be recorded: {e}")))?;
    prepared.commit().map_err(|e| unfinished(shared, &format!("config.json could not be written: {e}")))?;
    shared.approvals.adopt(&content.person, &content.broker);
    // A certificate kept for a key of before is not the new key's.
    if let Err(e) = shared.reverify_certificates() {
        say(&format!("the broker's state could not be written: {e}"));
    }
    if shared.link().is_none() {
        start_link(shared, content.person.clone(), plan);
    }
    Ok(json!({"enrolment": STANDARD.encode(request)}))
}

fn request(
    shared: &Shared,
    bundle: &SiteBundle,
    code: &SetupCode,
    keys: &[KeyInfo; 4],
) -> Result<Vec<u8>, FormatError> {
    let public = |key: &KeyInfo| PublicKey::parse(&key.public_line());
    let [confirmed, automatic, delegation, connection] = keys;
    let keys = Keys {
        confirmed: public(confirmed)?,
        automatic: public(automatic)?,
        delegation: public(delegation)?,
        connection: public(connection)?,
    };
    Enrolment::write(bundle, code, &keys, shared.now(), &Connection { shared, key: connection })
}

/// Everything of this pledge that a setup is refused for; the members of `config.json` as it lies there.
fn check(shared: &Shared, content: &Content) -> Result<Map<String, Value>, Code> {
    // "From this time on the bundle is void."
    if shared.now() >= content.expires {
        return Err(Code::Expired);
    }
    // The configuration pledge runs with and the one that lies there now: neither is another person's or site's.
    differs(&shared.approvals.config(), content).map_or(Ok(()), Err)?;
    let (members, on_disk) = read_config(&shared.config_file())?;
    differs(&on_disk, content).map_or(Ok(()), Err)?;
    if PURPOSES.into_iter().any(|purpose| shared.key_with_purpose(purpose).is_some()) {
        return Err(Code::AlreadyExists);
    }
    Ok(members)
}

/// Why `config` is not the one of this bundle's person and site, if it names any.
fn differs(config: &Config, content: &Content) -> Option<Code> {
    if config.person.as_deref().is_some_and(|person| person != content.person) {
        return Some(Code::OtherPerson);
    }
    let held = config.broker.as_ref()?;
    let new = &content.broker;
    if held.site.is_some() && held.site != new.site {
        return Some(Code::OtherSite);
    }
    if held.address != new.address || held.name() != new.name() {
        return Some(Code::OtherBroker);
    }
    let key = |line: &str| PublicKey::parse(line).ok();
    let same = certificates(&held.tls_root) == certificates(&new.tls_root)
        && key(&held.site_ca) == key(&new.site_ca)
        && (held.ssh_ca.is_none() || held.ssh_ca.as_deref().and_then(key) == new.ssh_ca.as_deref().and_then(key));
    (!same).then_some(Code::OtherAnchor)
}

fn certificates(pem: &str) -> Vec<Vec<u8>> {
    CertificateDer::pem_slice_iter(pem.as_bytes()).filter_map(|der| der.ok().map(|der| der.to_vec())).collect()
}

/// A certificate's fingerprint as `openssl x509 -fingerprint -sha256` prints it.
fn certificate_fingerprint(pem: &str) -> String {
    let der = certificates(pem).into_iter().next().unwrap_or_default();
    digest(&SHA256, &der).as_ref().iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// A key line's fingerprint as `ssh-keygen -l` prints it.
fn key_fingerprint(line: &str) -> String {
    let blob = line.split_whitespace().nth(1).and_then(|b64| STANDARD.decode(b64).ok()).unwrap_or_default();
    crate::agent::host_key::fingerprint(&blob)
}

/// The three anchors, each with its fingerprint.
fn anchors(broker: &BrokerEntry) -> [(&'static str, String); 3] {
    [
        ("TLS root", certificate_fingerprint(&broker.tls_root)),
        ("approvals CA", key_fingerprint(&broker.site_ca)),
        ("SSH CA", broker.ssh_ca.as_deref().map(key_fingerprint).unwrap_or_default()),
    ]
}

/// What the presence check names: the person, the site and the four purposes. A holder that asks takes it whole
/// (`MAX_WORDS_CHARS`), whatever the two names.
pub(crate) fn words(person: &str, site: &str) -> String {
    let [a, b, c, d] = PURPOSES;
    format!("set up pledge for {person} at the site {site}: make the keys {a}, {b}, {c} and {d}")
}

/// The one presence check of a setup (`adr/presence-for-acts-without-a-signature.md`). Keys in files: the question on
/// the terminal is the check. A holder that asks: the question first, then the check with the words handed in.
fn ask(shared: &Shared, content: &Content, gone: &(dyn Fn() -> bool + Sync)) -> Result<(), Code> {
    let words = words(&content.person, &content.site);
    let mut fields = vec![
        ("site", content.site.clone()),
        ("person", content.person.clone()),
        ("broker", format!("{} (TLS name {})", content.broker.address, content.broker.name())),
    ];
    fields.extend(anchors(&content.broker));
    let question = Description { title: words.clone(), fields }.render();
    let question = question.trim();
    let wait = Wait { timeout: crate::control::PRESENCE_TIMEOUT, cancelled: gone };
    let asks = shared.holder.lock().map_err(|_| Code::Unavailable)?.asks();
    if asks {
        match shared.dialogs.confirm(question, &wait) {
            Outcome::Answer(true) => {}
            Outcome::Answer(false) | Outcome::Timeout => return Err(Code::PresenceDenied),
            Outcome::Unavailable | Outcome::Cancelled => return Err(Code::Unavailable),
        }
        presence_within(shared, &words, &wait)?;
    } else {
        presence_within(shared, question, &wait)?;
    }
    // Gone with the answer on its way: nobody would get the request.
    if gone() { Err(Code::Unavailable) } else { Ok(()) }
}

fn make_keys(shared: &Shared) -> Result<[KeyInfo; 4], Code> {
    let mut made = Vec::new();
    for purpose in PURPOSES {
        let key = shared
            .create_key(KeyType::Ed25519, KeyMeta::of_purpose(purpose))
            .map_err(|e| unfinished(shared, &format!("the {purpose} key could not be made: {e}")))?;
        shared.event("key-created", json!({"purpose": purpose, "key_fingerprint": key.fingerprint}));
        made.push(key);
    }
    made.try_into().map_err(|_| Code::Unavailable)
}

/// A setup that ended after it began to make keys: said on pledge's own terminal and in the record.
fn unfinished(shared: &Shared, why: &str) -> Code {
    say(why);
    shared.event("setup-unfinished", json!({"why": crate::outside::bounded(why, 200)}));
    Code::Unfinished
}

fn entry(bundle: &SiteBundle, keys: &[KeyInfo; 4]) -> Value {
    let content = bundle.content();
    let anchors = anchors(&content.broker).map(|(_, fingerprint)| fingerprint);
    let keys: Map<String, Value> =
        PURPOSES.iter().zip(keys).map(|(p, key)| ((*p).to_owned(), key.fingerprint.clone().into())).collect();
    crate::shared::event_entry(
        "setup",
        json!({
            "site": content.site, "person": content.person, "invite": content.invite, "bundle": bundle.hash().to_string(),
            "broker": content.broker.address, "server_name": content.broker.name(),
            "tls_root": anchors[0], "approvals_ca": anchors[1], "ssh_ca": anchors[2], "keys": keys,
        }),
    )
}

/// The connection key, signing the request.
struct Connection<'a> {
    shared: &'a Shared,
    key: &'a KeyInfo,
}

impl SshsigSigner for Connection<'_> {
    fn sign(&self, namespace: Namespace, message: &[u8]) -> Result<String, SignError> {
        crate::seam::sign(self.shared, &self.key.blob, &self.key.blob, namespace, message, "sign the enrolment request")
            .ok_or_else(|| SignError::Holder("the key holder did not sign".into()))
    }
}

/// `config.json` as it lies there: its members, and what pledge reads of them. A missing file is the empty one.
fn read_config(path: &Path) -> Result<(Map<String, Value>, Config), Code> {
    let refused = |why: &str| {
        say(&format!("config.json cannot be used: {why}"));
        Code::BadConfig
    };
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Map::new(), Config::default())),
        Err(e) => return Err(refused(&e.to_string())),
        // It is written by a rename, which would put a file in the link's place.
        Ok(meta) if meta.file_type().is_symlink() => return Err(refused("it is a symlink")),
        Ok(_) => {}
    }
    let bytes =
        p_act::settings::read_checked(path, p_act::settings::DEFAULT_MAX_BYTES).map_err(|e| refused(&e.to_string()))?;
    let config = Config::parse(&bytes, path).map_err(|e| refused(&e.to_string()))?;
    match p_ermit::json::parse_slice(&bytes) {
        Ok(Value::Object(members)) => Ok((members, config)),
        _ => Err(refused("it is not one JSON object")),
    }
}

/// The configuration after this setup: what lies there (`members`), with the bundle's person and broker.
fn merged(mut members: Map<String, Value>, content: &Content, path: &Path) -> Result<Vec<u8>, Code> {
    let broker = serde_json::to_value(&content.broker).map_err(|_| Code::Unavailable)?;
    members.insert("person".into(), content.person.clone().into());
    members.insert("broker".into(), broker);
    let mut bytes = serde_json::to_vec_pretty(&members).map_err(|_| Code::Unavailable)?;
    bytes.push(b'\n');
    // What pledge would not start on is not written.
    Config::parse(&bytes, path).map_err(|e| {
        say(&format!("the configuration would not be read back: {e}"));
        Code::BadConfig
    })?;
    Ok(bytes)
}

/// The new configuration, on disk beside the old one until [`commit`](Self::commit) puts it in its place; removed if
/// it never is.
struct Prepared {
    path: PathBuf,
    temp: PathBuf,
}

impl Prepared {
    fn write(path: &Path, bytes: &[u8]) -> Result<Self, Code> {
        let prepared = Self { path: path.to_owned(), temp: path.with_extension("json.new") };
        prepared.fill(bytes).map_err(|e| {
            say(&format!("config.json could not be prepared: {e}"));
            Code::Unavailable
        })?;
        Ok(prepared)
    }

    fn fill(&self, bytes: &[u8]) -> std::io::Result<()> {
        match fs::remove_file(&self.temp) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&self.temp)?;
        // Exactly 0600, whatever the umask.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    fn commit(self) -> std::io::Result<()> {
        fs::rename(&self.temp, &self.path)?;
        self.path.parent().map_or(Ok(()), |dir| fs::File::open(dir)?.sync_all())
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        // Not there any more once it was renamed.
        let _ = fs::remove_file(&self.temp);
    }
}
