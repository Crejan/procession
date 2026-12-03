//! `porter serve`, `porter check` and `porter setup`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use p_act::service::{Actions as _, Approver, BrokerLink, Entrant, EntrySender};

use crate::SERVICE_NAME;
use crate::service::{PorterActions, RUN_LIMIT, Service, Sudo};
use crate::settings::Settings;

/// A message for a person: what came from files and arguments made visible and bounded.
#[must_use]
pub fn shown(message: &str) -> String {
    p_act::service::text_rule::visible(message, 600).0
}

/// The service never runs as root: whoever holds it would not need the sudo rules that bound it.
fn refuse_root() -> Result<(), String> {
    // SAFETY: neither call has preconditions or can fail.
    let (uid, euid) = unsafe { (libc::getuid(), libc::geteuid()) };
    if uid == 0 || euid == 0 {
        return Err("refuses to run as root: run it as its own account (porter-svc)".into());
    }
    Ok(())
}

/// The actions the settings describe.
#[must_use]
pub fn actions(settings: &Settings) -> PorterActions {
    let sudo = Sudo { sudo: settings.sudo.clone(), runner: settings.runner.clone(), limit: RUN_LIMIT };
    PorterActions::new(settings.person.clone(), sudo, settings.catalogues())
}

/// Builds the service the settings describe, logging to `log`.
///
/// # Errors
/// What is missing or wrong, in words.
pub fn build(settings: &Settings, log: Box<dyn Fn(&str) + Send + Sync>) -> Result<Service, String> {
    Service::open(&settings.shared()?, actions(settings), log)
}

/// What the service's entry in the broker's list is made of, if the settings name one.
fn entrant(settings: &Settings) -> Result<Option<Entrant>, String> {
    let Some(entry) = settings.entry_settings()? else { return Ok(None) };
    let actions = actions(settings);
    actions.check_catalogue()?;
    Ok(Some(Entrant::new(entry, &settings.shared()?, SERVICE_NAME, actions.catalogue())))
}

fn entry_sender(settings: &Settings) -> Result<Option<EntrySender>, String> {
    let Some(entrant) = entrant(settings)? else { return Ok(None) };
    let shared = settings.shared()?;
    let Approver::Broker(broker) = shared.approver() else { return Ok(None) };
    let log = Box::new(|line: &str| eprintln!("porter: {line}"));
    Ok(Some(EntrySender::new(entrant, BrokerLink::new(broker)?, shared.used_dir(), log)))
}

/// `porter serve`: until the process ends.
///
/// # Errors
/// Why it cannot start, or why the listener stopped.
pub fn serve(config: &Path) -> Result<(), String> {
    refuse_root()?;
    let settings = Settings::load(config)?;
    let listener = settings.http_settings()?;
    let service = build(&settings, Box::new(|line: &str| eprintln!("porter: {line}")))?;
    eprintln!("porter: approvals from the broker at {}", shown(&settings.broker.address));
    let sender = entry_sender(&settings);
    p_act::service::http::serve(&listener, Arc::new(service), |bound| {
        eprintln!("porter: listening on {bound}");
        // Only now that agents can reach it, and whatever comes of it the service serves.
        let started = sender.and_then(|s| s.map_or(Ok(()), |s| s.start().map_err(|e| e.to_string())));
        if let Err(e) = started {
            eprintln!("porter: NOT entered in the broker's list of services: {}", shown(&e));
        }
    })
}

/// What a successful `porter check` did not look at.
const NOT_CHECKED: &str = "porter check: not checked: binding `listen`, reaching the broker, the account it runs as, \
                           whether that account owns the used-identifier directory, the sudo rules, and what the \
                           runner reaches under a catalogue's account";

/// `porter check`: reads and checks what `serve` would read, makes, binds and runs nothing. The lines to print.
///
/// # Errors
/// What `serve` would refuse, or a program it would start that is not there.
pub fn check(config: &Path) -> Result<Vec<String>, String> {
    let settings = Settings::load(config)?;
    settings.shared()?;
    actions(&settings).check_catalogue()?;
    match std::fs::symlink_metadata(&settings.used_dir) {
        Ok(meta) if meta.file_type().is_dir() => {}
        _ => return Err(format!("used_dir: {}: not a directory", settings.used_dir.display())),
    }
    for (member, path) in [("sudo", &settings.sudo), ("runner", &settings.runner)] {
        if !path.is_file() {
            return Err(format!("{member}: {}: not a file", path.display()));
        }
    }
    let listener = settings.http_settings()?;
    if let Some(files) = listener.tls() {
        p_act::service::http_tls::TlsServer::load(files).map_err(|e| e.to_string())?;
    }
    p_act::sign::Signer::certified(&settings.service_key)
        .map_err(|e| format!("{}: {e}", settings.service_key.display()))?;
    let mut lines = vec![format!("porter check: `porter serve` would start with {}", config.display())];
    lines.push(match entrant(&settings)? {
        Some(entrant) => {
            let now = p_act::Timestamp::now().ok_or("the clock cannot be read")?;
            entrant.check(now).map_err(|e| format!("the service's entry in the broker's list: {e}"))?;
            "porter check: the service's entry in the broker's list can be made".into()
        }
        None => "porter check: no entry in the broker's list (url and host_cert are not set)".into(),
    });
    lines.push(NOT_CHECKED.into());
    Ok(lines)
}

/// `porter setup [--if-due]`: the service's key and its certificate as `porter@<host>`, made or renewed from the host
/// key (`p_act::service::setup`). The line to print.
///
/// # Errors
/// What went wrong.
pub fn setup(config: &Path, if_due: bool) -> Result<String, String> {
    use p_act::service::setup;
    const COMMAND: &str = "porter setup";
    let settings = Settings::load(config)?;
    let key = &settings.service_key;
    if key.file_name().and_then(|n| n.to_str()) != Some("service-key") {
        return Err(
            "service_key must be named service-key: setup keeps the key and the certificate beside each other".into()
        );
    }
    let out: PathBuf = key.parent().map_or_else(|| "/".into(), Path::to_path_buf);
    if if_due {
        let now = p_act::Timestamp::now().map_or(0, p_act::Timestamp::unix);
        return match setup::run_if_due(&settings.host_key, &settings.host, &out, now, SERVICE_NAME)? {
            setup::IfDue::NotDue(days) => Ok(format!(
                "Not due: {days} days left of the service's certificate (renewed when {} or fewer remain).",
                setup::RENEW_WHEN_DAYS_LEFT
            )),
            setup::IfDue::Did(done, reason) => Ok(format!("Due ({reason:?}). {}", setup::note(done, COMMAND))),
        };
    }
    setup::run(&settings.host_key, &settings.host, &out, SERVICE_NAME).map(|done| setup::note(done, COMMAND))
}
