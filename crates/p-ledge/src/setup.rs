//! `pledge setup`, the side of `pledge serve`: from a site bundle and its one-time code to the four keys, `config.json`
//! and the enrolment request (`SPEC.md`, section 7, "Setting pledge up"; the formats are
//! `doc/approval-formats.md`, sections 10 to 12).
//!
//! Everything that can be refused is refused before anything is made. From the first key on nothing is undone: a
//! setup that fails there leaves keys, and a second one says so ([`Code::AlreadyExists`]). It never replaces a key.
//!
//! A pledge that is set up as the bundle says answers it with the keys there are ([`Case::Again`]).
//!
//! A bundle with `vpn` also gets a signing request over the VPN key (`vpn_key.rs`), which pledge makes where it holds
//! none. It lies in `vpn/key.pk8` under every form of keys: the key holder is never asked to make, keep or hand out
//! the VPN key.
//!
//! A bundle with `backup` also gets preserve's bound key for that login, in the request as `backup_key` (ADR
//! `a-macs-backup-key-travels-in-the-enrolment-request`). pledge makes it in the key holder where it holds none for
//! that program and login: with the VPN key, the only keys a setup again makes. Only a release's pledge with a key
//! holder takes such a bundle.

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
use crate::control_rules::PRESERVE;
use crate::dialog::{Description, Outcome, Wait};
use crate::enrolment::{Enrolment, Keys};
use crate::serve::{LinkPlan, start_link};
use crate::setup_code::{SetupCode, wipe_string};
use crate::shared::{KeyInfo, KeyMeta, Shared};
use crate::site_bundle::{Content, SiteBundle};
use crate::strict::FormatError;
use crate::vpn_key::VpnKey;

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
    /// Not bound to the connection: the reply is the job's identifier at once (`jobs.list` says how it ends).
    #[serde(default)]
    job: bool,
}

impl SetupArgs {
    /// Whether the setup is asked for as a job that goes on without the connection.
    #[must_use]
    pub fn detached(&self) -> bool {
        self.job
    }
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

/// What a setup comes to.
#[derive(PartialEq, Eq)]
enum Case {
    /// No purpose has a key: they are made.
    First,
    /// pledge is set up as the bundle says. The key of each purpose, in the order of [`PURPOSES`].
    Again(Box<[KeyInfo; 4]>),
}

/// What a setup does about the VPN key.
enum ForVpn {
    /// The bundle has no `vpn`.
    No,
    /// The request is over the key pledge holds.
    Held(Box<VpnKey>),
    /// pledge holds no VPN key: the setup makes it.
    Make,
}

impl ForVpn {
    /// Whether the two come to the same: what the person was asked about is what there is.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::No, Self::No) | (Self::Make, Self::Make) => true,
            (Self::Held(a), Self::Held(b)) => a.point() == b.point(),
            _ => false,
        }
    }
}

/// What a setup does about preserve's bound key for the bundle's `backup`.
#[derive(PartialEq, Eq)]
enum ForBackup {
    /// The bundle has no `backup`.
    No,
    /// The request names the bound key pledge holds for preserve and this login.
    Held(Box<KeyInfo>),
    /// pledge holds none: the setup makes it, as described.
    Make(Box<KeyMeta>),
}

/// Runs the setup. `gone` says that whoever asked is no longer there: the question closes.
///
/// # Errors
///
/// A [`Code`]. Up to and including the person's no, nothing was made and no file changed.
pub fn run(
    shared: &Arc<Shared>,
    args: SetupArgs,
    job: &crate::jobs::Job,
    gone: &(dyn Fn() -> bool + Sync),
) -> Result<Value, Code> {
    let SetupArgs { bundle, code: typed, job: _ } = args;
    job.step(shared, "checking");
    let code = SetupCode::parse(&typed);
    wipe_string(typed);
    let code = code.map_err(|e| code_of(&e))?;
    let file = STANDARD.decode(bundle).map_err(|_| Code::BadArguments)?;
    let bundle = SiteBundle::open(&file, &code).map_err(|e| code_of(&e))?;
    let content = bundle.content();
    let (asked, _) = check(shared, content)?;
    if content.backup.is_some() {
        crate::backup::can_keep(shared.state_dir())
            .map_err(|e| unavailable(&format!("the backup target could not be kept: {e}")))?;
    }
    let asked_vpn = for_vpn(shared, content, &asked)?;
    let asked_backup = for_backup(shared, content, &asked)?;
    let plan = LinkPlan::new(&content.broker).map_err(|e| {
        say(&format!("the bundle's broker cannot be used: {e}"));
        Code::BadBundle
    })?;
    job.step(shared, "asking");
    ask(shared, content, &asked, &asked_vpn, &asked_backup, gone)?;
    job.step(shared, "making");
    // No key is made or retired beside this from here on, and what was true before the question is looked at again,
    // with the keys as the holder has them now.
    let _making = shared.lock_making().map_err(|_| Code::Unavailable)?;
    // Gone with the answer on its way: nobody would get the request.
    if gone() {
        return Err(Code::Unavailable);
    }
    shared.reload_keys().map_err(|e| unavailable(&format!("the keys could not be listed: {e}")))?;
    let (case, members) = check(shared, content)?;
    let vpn = for_vpn(shared, content, &case)?;
    let backup = for_backup(shared, content, &case)?;
    if case != asked || !vpn.same(&asked_vpn) || backup != asked_backup {
        return Err(Code::Changed);
    }
    match case {
        Case::First => first(shared, &bundle, &code, (vpn, backup), members, plan),
        Case::Again(keys) => again(shared, &bundle, &code, (vpn, backup), &keys),
    }
}

/// What the bundle's `backup` comes to; a refusal where this pledge cannot make the key the request would have to
/// name. Nothing is made here.
fn for_backup(shared: &Shared, content: &Content, case: &Case) -> Result<ForBackup, Code> {
    let Some(backup) = &content.backup else { return Ok(ForBackup::No) };
    // preserve is named by the team that signed this pledge: only a release's has one.
    let team = shared.release_team.get().ok_or_else(|| {
        unavailable("the bundle has a backup, and this pledge is no release's: it cannot name preserve by its team")
    })?;
    if !shared.holders.asks() {
        return Err(unavailable("the bundle has a backup, and preserve's bound key is not made in files"));
    }
    let host_key = backup.fingerprint().ok_or(Code::BadBundle)?;
    let wanted = KeyMeta::bound(&format!("signed:{team}:{PRESERVE}"), &backup.user, &host_key);
    // A first setup makes its own; one that was left over is not taken.
    if matches!(case, Case::First) {
        return Ok(ForBackup::Make(Box::new(wanted)));
    }
    let keys = shared.keys.read().map_err(|_| Code::Unavailable)?;
    // Of several for the same login the last made: the one a setup made after any that was left over.
    let held = keys
        .iter()
        .filter(|key| key.usable())
        .filter_map(|key| Some((key.meta.as_ref()?, key)))
        .filter(|(meta, _)| {
            (&meta.purpose, &meta.program, &meta.use_) == (&wanted.purpose, &wanted.program, &wanted.use_)
        })
        .max_by(|(a, _), (b, _)| a.created.cmp(&b.created))
        .map(|(_, key)| key.clone());
    Ok(held.map_or_else(|| ForBackup::Make(Box::new(wanted)), |key| ForBackup::Held(Box::new(key))))
}

/// What the bundle's `vpn` comes to, under every form of keys; a refusal where pledge cannot make or use the VPN key.
/// Nothing is made here.
fn for_vpn(shared: &Shared, content: &Content, case: &Case) -> Result<ForVpn, Code> {
    if content.vpn.is_none() {
        return Ok(ForVpn::No);
    }
    if matches!(case, Case::Again(_)) {
        other_client_ca(shared, content)?;
    }
    let refused = |why: &str| {
        say(&format!("the VPN key cannot be used: {why}"));
        Code::BadVpnKey
    };
    let Some(key) = VpnKey::held(shared.state_dir()).map_err(|e| refused(&e.to_string()))? else {
        return Ok(ForVpn::Make);
    };
    if let Case::Again(four) = case
        && four.iter().any(|approval| is_the_key(approval, key.point()))
    {
        return Err(refused("vpn/key.pk8 holds one of the four approval keys"));
    }
    Ok(ForVpn::Held(Box::new(key)))
}

/// A refusal where the bundle's `vpn.client_ca` is another certificate than the one `vpn/site.json` keeps: it is an
/// anchor like the three of the broker, and a setup again does not change one. Nothing is compared where no
/// `vpn/site.json` is kept, or where it cannot be read (the setup then writes it anew, as it always did).
fn other_client_ca(shared: &Shared, content: &Content) -> Result<(), Code> {
    let Some(vpn) = &content.vpn else { return Ok(()) };
    let Ok(Some(kept)) = crate::vpn_state::site_of(shared.state_dir()) else { return Ok(()) };
    if certificates(&kept.vpn.client_ca) == certificates(&vpn.client_ca) {
        return Ok(());
    }
    say(
        "the bundle's VPN client CA is not the one pledge keeps for this person's VPN: retire the VPN key with `pledge keys retire vpn`, then set up again",
    );
    Err(Code::OtherAnchor)
}

/// Whether the key at `point` is `key`: the last part of a P-256 key's blob is its point.
fn is_the_key(key: &KeyInfo, point: &[u8]) -> bool {
    key.blob.ends_with(point)
}

/// The VPN key this setup's request is over, if the bundle has `vpn`: the one pledge holds, or one made now, which is
/// none of the four and not written yet.
fn vpn_key(vpn: ForVpn, keys: &[KeyInfo; 4]) -> crate::error::Result<Option<Box<VpnKey>>> {
    Ok(match vpn {
        ForVpn::No => None,
        ForVpn::Held(key) => Some(key),
        ForVpn::Make => Some(Box::new(VpnKey::make(|point| keys.iter().any(|key| is_the_key(key, point)))?)),
    })
}

/// Keeps the bundle's backup target; a bundle without one leaves what is kept. After the entry of the setup, and before
/// the VPN key, so that what fails here leaves no key more.
fn keep_backup(shared: &Shared, content: &Content) -> crate::error::Result<()> {
    content
        .backup
        .as_ref()
        .map_or(Ok(()), |backup| crate::backup::keep(shared.state_dir(), &content.site, &content.person, backup))
}

/// The bound key this setup's request names, if the bundle has `backup`: the one pledge holds, or one made now. With
/// it, whether it was made.
fn bound_key(shared: &Shared, backup: ForBackup) -> crate::error::Result<(Option<KeyInfo>, bool)> {
    Ok(match backup {
        ForBackup::No => (None, false),
        ForBackup::Held(key) => (Some(*key), false),
        ForBackup::Make(meta) => {
            let key = shared.create_key(shared.default_key_type(), *meta)?;
            shared.event("key-created", json!({"purpose": "bound", "key_fingerprint": key.fingerprint}));
            (Some(key), true)
        }
    })
}

/// Writes a VPN key that was made, and says so in the record; whether there was one. The request over it goes out only
/// after this.
fn keep(shared: &Shared, key: Option<&mut VpnKey>, content: &Content) -> crate::error::Result<bool> {
    let Some(key) = key else { return Ok(false) };
    let made = key.write(shared.state_dir())?;
    if made {
        shared.event("vpn-key-created", json!({}));
    }
    // What the checks of the certificate that comes back need of the bundle.
    if let Some(vpn) = &content.vpn {
        crate::vpn_state::keep_site(shared.state_dir(), &content.site, &content.person, vpn)?;
        shared.vpn_changed();
    }
    Ok(made)
}

/// Makes the keys, the configuration and the request.
fn first(
    shared: &Arc<Shared>,
    bundle: &SiteBundle,
    code: &SetupCode,
    (vpn, backup): (ForVpn, ForBackup),
    members: Map<String, Value>,
    plan: LinkPlan,
) -> Result<Value, Code> {
    let content = bundle.content();
    let path = shared.config_file();
    let prepared = Prepared::write(&path, &merged(members, content, &path)?)?;
    let keys = make_keys(shared)?;
    let mut vpn =
        vpn_key(vpn, &keys).map_err(|e| unfinished(shared, &format!("the VPN key could not be made: {e}")))?;
    let (bound, _) = bound_key(shared, backup)
        .map_err(|e| unfinished(shared, &format!("preserve's bound key could not be made: {e}")))?;
    let request = request(shared, bundle, code, &keys, vpn.as_deref(), bound.as_ref())
        .map_err(|e| unfinished(shared, &format!("the enrolment request could not be made: {e}")))?;
    // No record, no setup: the entry is there before the configuration names the broker and before the request goes
    // out.
    shared
        .append(entry("setup", bundle, &keys, bound.as_ref()))
        .map_err(|e| unfinished(shared, &format!("the setup could not be recorded: {e}")))?;
    keep_backup(shared, content)
        .map_err(|e| unfinished(shared, &format!("the backup target could not be kept: {e}")))?;
    keep(shared, vpn.as_deref_mut(), content)
        .map_err(|e| unfinished(shared, &format!("the VPN key could not be kept: {e}")))?;
    prepared.commit().map_err(|e| unfinished(shared, &format!("config.json could not be written: {e}")))?;
    shared.approvals.adopt(&content.person, &content.broker);
    // A certificate kept for a key of before is not the new key's.
    if let Err(e) = shared.reverify_certificates() {
        say(&format!("the broker's state could not be written: {e}"));
    }
    if shared.link().is_none() {
        start_link(shared, content.person.clone(), plan);
    }
    Ok(json!({"enrolment": STANDARD.encode(request), "again": false}))
}

/// Answers the bundle with the keys there are. No record, no request; nothing else is written, but the backup target
/// and preserve's bound key where the bundle has `backup` and pledge holds none for its login, and a VPN key where it
/// has `vpn` and pledge holds none. The VPN key is written last, so that what fails before it leaves none. A bound key
/// is made before the request that names it: where something fails after that, it stays and the next setup names it.
fn again(
    shared: &Shared,
    bundle: &SiteBundle,
    code: &SetupCode,
    (vpn, backup): (ForVpn, ForBackup),
    keys: &[KeyInfo; 4],
) -> Result<Value, Code> {
    let mut vpn = vpn_key(vpn, keys).map_err(|e| unavailable(&format!("the VPN key could not be made: {e}")))?;
    let (bound, bound_made) =
        bound_key(shared, backup).map_err(|e| unavailable(&format!("preserve's bound key could not be made: {e}")))?;
    let request = request(shared, bundle, code, keys, vpn.as_deref(), bound.as_ref())
        .map_err(|e| unavailable(&format!("the enrolment request could not be made: {e}")))?;
    shared
        .append(entry("setup-again", bundle, keys, bound.as_ref()))
        .map_err(|e| unavailable(&format!("the enrolment request could not be recorded: {e}")))?;
    keep_backup(shared, bundle.content())
        .map_err(|e| unavailable(&format!("the backup target could not be kept: {e}")))?;
    let made = keep(shared, vpn.as_deref_mut(), bundle.content())
        .map_err(|e| unavailable(&format!("the VPN key could not be kept: {e}")))?;
    let Content { person, site, .. } = bundle.content();
    let what = match (made, bound_made) {
        (false, false) => "Nothing was made",
        (true, false) => "A VPN key was made, no other key",
        (false, true) => "A key for preserve's backup was made, no other key",
        (true, true) => "A VPN key and a key for preserve's backup were made, no other key",
    };
    let beside = if bound.is_some() { " and the key of preserve's backup" } else { "" };
    shared.dialogs.tell(&format!(
        "an enrolment request names the four keys of {person}{beside} to the site {site} again. {what}; the administrator enrols them again"
    ));
    Ok(json!({
        "enrolment": STANDARD.encode(request), "again": true, "vpn_key_made": made, "backup_key_made": bound_made,
    }))
}

fn request(
    shared: &Shared,
    bundle: &SiteBundle,
    code: &SetupCode,
    keys: &[KeyInfo; 4],
    vpn: Option<&VpnKey>,
    bound: Option<&KeyInfo>,
) -> Result<Vec<u8>, FormatError> {
    let public = |key: &KeyInfo| PublicKey::parse(&key.public_line());
    let [confirmed, automatic, delegation, connection] = keys;
    let keys = Keys {
        confirmed: public(confirmed)?,
        automatic: public(automatic)?,
        delegation: public(delegation)?,
        connection: public(connection)?,
    };
    let vpn = vpn.map(|key| key.request(&bundle.content().person)).transpose()?;
    let bound = bound.map(public).transpose()?;
    let connection = Connection { shared, key: connection };
    Enrolment::write(bundle, code, &keys, vpn.as_ref(), bound.as_ref(), shared.now(), &connection)
}

/// Everything of this pledge that a setup is refused for; else what it comes to, and the members of `config.json` as it
/// lies there.
fn check(shared: &Shared, content: &Content) -> Result<(Case, Map<String, Value>), Code> {
    // "From this time on the bundle is void."
    if shared.now() >= content.expires {
        return Err(Code::Expired);
    }
    // The configuration pledge runs with and the one that lies there now: neither is another person's or site's.
    let running = shared.approvals.config();
    differs(&running, content).map_or(Ok(()), Err)?;
    let (members, on_disk) = read_config(&shared.config_file())?;
    differs(&on_disk, content).map_or(Ok(()), Err)?;
    let keys = shared.keys.read().map_err(|_| Code::Unavailable)?.clone();
    // Only the keys pledge made count, and only they are named: what a holder merely lists is not there.
    let made_for = |key: &KeyInfo, purpose| key.own && key.meta.as_ref().is_some_and(|meta| meta.purpose == purpose);
    let keys = PURPOSES.map(|purpose| keys.iter().filter(|key| made_for(key, purpose)).collect::<Vec<_>>());
    if keys.iter().all(Vec::is_empty) {
        // A first setup takes no VPN key that is there, whether or not the bundle has `vpn`: it can be for another person
        // or site, and pledge deletes no key by itself.
        if crate::vpn_retire::is_held(shared.state_dir())
            .map_err(|e| unavailable(&format!("the VPN key cannot be examined: {e}")))?
        {
            say(
                "a first setup takes no VPN key, and vpn/key.pk8 is there: retire it with `pledge keys retire vpn`, then set up again",
            );
            return Err(Code::AlreadyExists);
        }
        return Ok((Case::First, members));
    }
    let [[confirmed], [automatic], [delegation], [connection]] = keys.each_ref().map(Vec::as_slice) else {
        return Err(Code::AlreadyExists);
    };
    complete(&running)?;
    complete(&on_disk)?;
    let four = [confirmed, automatic, delegation, connection].map(|key| KeyInfo::clone(key));
    if four.iter().any(|key| key.ended || shared.broker_state.is_key_blocked(&key.fingerprint)) {
        return Err(Code::KeyEnded);
    }
    Ok((Case::Again(Box::new(four)), members))
}

/// Whether `config`, which names nothing that is not the bundle's, names all of it.
fn complete(config: &Config) -> Result<(), Code> {
    match (&config.person, &config.broker) {
        (Some(_), Some(BrokerEntry { site: Some(_), ssh_ca: Some(_), .. })) => Ok(()),
        (Some(_), Some(_)) => Err(Code::IncompleteConfig),
        _ => Err(Code::AlreadyExists),
    }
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
pub(crate) fn certificate_fingerprint(pem: &str) -> String {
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

/// What the presence check names where the keys are made: the person, the site and the four purposes. A holder that
/// asks takes it whole (`MAX_WORDS_CHARS`), whatever the two names.
pub(crate) fn words(person: &str, site: &str) -> String {
    let [a, b, c, d] = PURPOSES;
    format!("set up pledge for {person} at the site {site}: make the keys {a}, {b}, {c} and {d}")
}

/// [`words`] where the keys there are are named again. The two differ from their first word on.
pub(crate) fn words_again(person: &str, site: &str) -> String {
    let [a, b, c, d] = PURPOSES;
    format!("name the four existing keys of {person} to the site {site} again: {a}, {b}, {c} and {d}; none is made")
}

/// The words of the question, which say of the VPN key and of preserve's backup key too whether they are made. The
/// login of the backup key is a line of its own: the title of a dialog is short. A holder that asks is handed
/// [`holder_words`] instead: its check is about the four keys.
fn title(content: &Content, case: &Case, vpn: &ForVpn, backup: &ForBackup) -> String {
    let Content { person, site, .. } = content;
    let [a, b, c, d] = PURPOSES;
    let there = match vpn {
        ForVpn::Held(_) => "; the VPN request is over the VPN key there is",
        ForVpn::No | ForVpn::Make => "",
    };
    let (vpn, backup) = (matches!(vpn, ForVpn::Make), matches!(backup, ForBackup::Make(_)));
    match case {
        Case::First => {
            let vpn = if vpn { ", and the VPN key" } else { "" };
            let backup = if backup { ", and preserve's backup key" } else { "" };
            format!("{}{vpn}{backup}{there}", words(person, site))
        }
        Case::Again(_) => {
            let made = match (vpn, backup) {
                (false, false) => return format!("{}{there}", words_again(person, site)),
                (true, false) => "only the VPN key is made",
                (false, true) => "only preserve's backup key is made",
                (true, true) => "only the VPN and backup keys are made",
            };
            format!(
                "name the four existing keys of {person} to the site {site} again: {a}, {b}, {c} and {d}; {made}{there}"
            )
        }
    }
}

/// What the holder's own check is handed: the four keys only, as the holder knows no VPN key.
fn holder_words(content: &Content, case: &Case) -> String {
    let Content { person, site, .. } = content;
    match case {
        Case::First => words(person, site),
        Case::Again(_) => words_again(person, site),
    }
}

/// The one presence check of a setup (`adr/presence-for-acts-without-a-signature.md`). Keys in files: the question on
/// the terminal is the check. A holder that asks: the question first, which names the VPN key and preserve's backup
/// key where the bundle has them, then the check with the words of [`holder_words`]; neither alone is enough.
fn ask(
    shared: &Shared,
    content: &Content,
    case: &Case,
    vpn: &ForVpn,
    backup: &ForBackup,
    gone: &(dyn Fn() -> bool + Sync),
) -> Result<(), Code> {
    let words = title(content, case, vpn, backup);
    let mut fields = vec![
        ("site", content.site.clone()),
        ("person", content.person.clone()),
        ("broker", format!("{} (TLS name {})", content.broker.address, content.broker.name())),
    ];
    fields.extend(anchors(&content.broker));
    if let Some(vpn) = &content.vpn {
        fields.push(("VPN client CA", certificate_fingerprint(&vpn.client_ca)));
    }
    if let Case::Again(keys) = case {
        let labels = ["confirmed key", "automatic key", "delegation key", "connection key"];
        fields.extend(labels.into_iter().zip(keys.iter().map(|key| key.fingerprint.clone())));
    }
    if let Some(target) = &content.backup {
        fields.push(("preserve's backup key logs in as", format!("{} on {}", target.user, target.host)));
        fields.push(("backup host key", target.fingerprint().unwrap_or_default()));
    }
    if let ForBackup::Held(key) = backup {
        fields.push(("backup key", key.fingerprint.clone()));
    }
    let what = Description { title: words.clone(), fields };
    let question = what.render();
    let question = question.trim();
    let wait = Wait { timeout: crate::control::PRESENCE_TIMEOUT, cancelled: gone };
    if shared.holders.asks() {
        // In a window this is the step before the touch; on the terminal it is the question.
        match shared.dialogs.go_on(question, &what, &wait) {
            Outcome::Answer(true) => {}
            Outcome::Answer(false) | Outcome::Timeout => return Err(Code::PresenceDenied),
            Outcome::Unavailable | Outcome::Cancelled => return Err(Code::Unavailable),
        }
        presence_within(shared, &holder_words(content, case), &wait)
    } else {
        presence_within(shared, question, &wait)
    }
}

/// The four keys, each the one its `create` returned: the enrolment names these and no other.
fn make_keys(shared: &Shared) -> Result<[KeyInfo; 4], Code> {
    let mut made = Vec::new();
    for purpose in PURPOSES {
        let key = shared
            .create_key(shared.default_key_type(), KeyMeta::of_purpose(purpose))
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

/// A request that was not made: said on pledge's own terminal.
fn unavailable(why: &str) -> Code {
    say(why);
    Code::Unavailable
}

fn entry(event: &str, bundle: &SiteBundle, keys: &[KeyInfo; 4], bound: Option<&KeyInfo>) -> Value {
    let content = bundle.content();
    let anchors = anchors(&content.broker).map(|(_, fingerprint)| fingerprint);
    let keys: Map<String, Value> =
        PURPOSES.iter().zip(keys).map(|(p, key)| ((*p).to_owned(), key.fingerprint.clone().into())).collect();
    let mut members = json!({
        "site": content.site, "person": content.person, "invite": content.invite, "bundle": bundle.hash().to_string(),
        "broker": content.broker.address, "server_name": content.broker.name(),
        "tls_root": anchors[0], "approvals_ca": anchors[1], "ssh_ca": anchors[2], "keys": keys,
        "backup": content.backup.is_some(),
    });
    if let Some(fingerprint) = content.backup.as_ref().and_then(crate::backup::Backup::fingerprint) {
        members["backup_host_key"] = fingerprint.into();
    }
    if let Some(key) = bound {
        members["backup_key"] = key.fingerprint.clone().into();
    }
    crate::shared::event_entry(event, members)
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
