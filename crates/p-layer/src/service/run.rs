//! The commands around the service: `player service serve`, `check` and `setup`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use p_act::service::{Actions as _, Approver, BrokerLink, Entrant, EntrySender, EntryState};

use super::settings::{DEFAULT_FILE, Settings};
use super::{PlayerActions, SERVICE_NAME, Service};

/// A message for a person: what came from files and arguments made visible and bounded.
#[must_use]
pub fn shown(message: &str) -> String {
    p_act::service::text_rule::visible(message, 600).0
}

/// The service never runs as root: whoever holds it would act with root's reach on what it reads and writes.
///
/// # Errors
/// The real or the effective uid is 0.
pub fn refuse_root(uid: u32, euid: u32) -> Result<(), String> {
    if uid == 0 || euid == 0 {
        return Err("refuses to run as root: run it as its own account (player-svc)".into());
    }
    Ok(())
}

fn ids() -> (u32, u32) {
    // SAFETY: neither call has preconditions or can fail.
    unsafe { (libc::getuid(), libc::geteuid()) }
}

fn path_or_default(config: Option<PathBuf>) -> PathBuf {
    config.unwrap_or_else(|| DEFAULT_FILE.into())
}

/// Builds the service the settings describe, logging to `log`.
///
/// # Errors
/// What is missing or wrong, in words.
pub fn build(settings: &Settings, log: Box<dyn Fn(&str) + Send + Sync>) -> Result<Service, String> {
    let shared = settings.shared()?;
    let actions = PlayerActions::new(settings.daemon_socket.clone());
    actions.check_catalogue()?;
    Service::open(&shared, actions, log)
}

/// What the service's entry in the broker's list is made of, if the settings name one.
///
/// # Errors
/// The settings break a rule.
pub fn entrant(settings: &Settings) -> Result<Option<Entrant>, String> {
    let Some(entry) = settings.entry_settings()? else { return Ok(None) };
    let actions = PlayerActions::new(settings.daemon_socket.clone());
    Ok(Some(Entrant::new(entry, &settings.shared()?, SERVICE_NAME, actions.catalogue())))
}

/// What enters the service in the broker's list, not yet started, if the settings name an entry.
///
/// # Errors
/// The settings break a rule.
pub fn entry_sender(
    settings: &Settings,
    log: Box<dyn Fn(&str) + Send>,
    link: impl FnOnce(&p_act::service::Broker) -> Result<BrokerLink, String>,
) -> Result<Option<EntrySender>, String> {
    let Some(entrant) = entrant(settings)? else { return Ok(None) };
    let shared = settings.shared()?;
    let Approver::Broker(broker) = shared.approver() else { return Ok(None) };
    Ok(Some(EntrySender::new(entrant, link(broker)?, shared.used_dir(), log)))
}

/// `player service serve`: until the process ends.
///
/// # Errors
/// Why it cannot start, or why the listener stopped.
pub fn serve(config: Option<PathBuf>) -> Result<(), String> {
    let (uid, euid) = ids();
    refuse_root(uid, euid)?;
    // Before the service's key is read: it holds the key in memory for as long as it runs.
    harden().iter().for_each(|w| eprintln!("player service: {w}"));
    let settings = Settings::load(&path_or_default(config))?;
    let listener = settings.http_settings()?;
    let service = build(&settings, Box::new(|line: &str| eprintln!("player service: {line}")))?;
    eprintln!(
        "player service: approvals from the broker at {}, views from {}",
        settings.broker.address,
        settings.daemon_socket.display()
    );
    let sender = entry_sender(&settings, Box::new(|line: &str| eprintln!("player service: {line}")), BrokerLink::new);
    p_act::service::http::serve(&listener, Arc::new(service), |bound| {
        eprintln!("player service: listening on {bound}");
        // Only now that agents can reach it, and whatever comes of it the service serves.
        let started = sender.and_then(|s| s.map_or(Ok(()), |s| s.start().map_err(|e| e.to_string())));
        if let Err(e) = started {
            eprintln!("player service: NOT entered in the broker's list of services: {e}");
        }
    })
}

/// Makes this process hard to read from outside, as `pact` does for the agent's key (`p_act::pact::rt::harden`, which
/// this build does not have: the service does not carry `pact`): not dumpable, no core files. Best effort; what could not
/// be done, for the log.
fn harden() -> Vec<&'static str> {
    let mut failed = Vec::new();
    let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `setrlimit` and `prctl` are called with valid, fully initialised arguments and do not touch memory.
    unsafe {
        if libc::setrlimit(libc::RLIMIT_CORE, &none) != 0 {
            failed.push("could not disable core files");
        }
        #[cfg(target_os = "linux")]
        if libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 {
            failed.push("could not make the process not dumpable");
        }
    }
    failed
}

/// What a successful `player service check` did not look at.
const NOT_CHECKED: &str = "player service check: not checked: binding `listen`, reaching the broker, the daemon's \
                           socket, the account it runs as, and whether that account owns the used-identifier directory";

/// The used-identifier directory must be there: `serve` runs as its account and can make it only where that account may
/// write the parent, and sets its mode to 0700, which only its owner may.
///
/// # Errors
/// It is missing or not a directory.
pub fn check_used_dir(dir: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_dir() => Ok(()),
        Ok(_) => Err(format!("used_dir: {} is not a directory", dir.display())),
        Err(e) => Err(format!(
            "used_dir: {}: {}; make it for the service's account, mode 0700 (serve does not run as root)",
            dir.display(),
            e.kind()
        )),
    }
}

/// `player service check`: reads and checks what `serve` would read, makes and binds nothing. The lines to print.
///
/// # Errors
/// What `serve` would refuse.
pub fn check(config: Option<PathBuf>) -> Result<Vec<String>, String> {
    let path = path_or_default(config);
    let settings = Settings::load(&path)?;
    settings.shared()?;
    check_used_dir(&settings.used_dir)?;
    let listener = settings.http_settings()?;
    if let Some(files) = listener.tls() {
        p_act::service::http_tls::TlsServer::load(files).map_err(|e| e.to_string())?;
    }
    p_act::sign::Signer::certified(&settings.service_key)
        .map_err(|e| format!("{}: {e}", settings.service_key.display()))?;
    let mut lines = vec![format!("player service check: `player service serve` would start with {}", path.display())];
    lines.push(match entrant(&settings)? {
        Some(entrant) => {
            let now = p_act::Timestamp::now().ok_or("the clock cannot be read")?;
            entrant.check(now).map_err(|e| format!("the service's entry in the broker's list: {e}"))?;
            "player service check: the service's entry in the broker's list can be made".into()
        }
        None => "player service check: no entry in the broker's list (url and host_cert are not set)".into(),
    });
    lines.push(NOT_CHECKED.into());
    Ok(lines)
}

/// `player service status`: whether the service on this host is ready, from outside the process (it has no control
/// socket), and how entering it in the broker's list ended the last time. The lines to print.
///
/// # Errors
/// Not ready, and the first reason.
pub fn status(config: Option<PathBuf>) -> Result<Vec<String>, String> {
    let settings = Settings::load(&path_or_default(config))?;
    let ready = readiness(&settings, &|address| {
        std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(2)).is_ok()
    })?;
    Ok([Some(ready), entry_line(&settings)].into_iter().flatten().collect())
}

/// What `status` says of the service's entry: nothing without one in the settings. It changes nothing of the readiness.
#[must_use]
pub fn entry_line(settings: &Settings) -> Option<String> {
    settings.entry_settings().ok().flatten()?;
    let state = EntryState::read(&settings.used_dir).map_or_else(
        || "it is not known whether it is in the broker's list of services (no state in used_dir)".to_owned(),
        |state| state.to_string(),
    );
    Some(shown(&format!("player service status: {state}")))
}

/// Ready when the daemon answers `GET /api/host` with 200 on `daemon_socket`, the broker settings load as `serve` loads
/// them, and something accepts on `listen` (on the loopback address of its family for an unspecified one). `serve` binds
/// only after it has loaded its settings and built its broker link, so a listener means those were done; whether the
/// broker can be reached is known to nobody before a call (the link connects per call).
///
/// # Errors
/// Not ready, and the first reason.
pub fn readiness(settings: &Settings, accepts: &dyn Fn(std::net::SocketAddr) -> bool) -> Result<String, String> {
    let socket = settings.daemon_socket.display();
    match crate::client::get(&settings.daemon_socket, "/api/host", std::time::Duration::from_secs(5)) {
        Ok(reply) if reply.status == 200 => {}
        Ok(reply) => return Err(format!("not ready: the daemon at {socket} answers /api/host with {}", reply.status)),
        Err(why) => return Err(format!("not ready: the daemon at {socket}: {why}")),
    }
    settings.shared().map_err(|why| format!("not ready: the broker settings: {why}"))?;
    let mut address = settings.http_settings().map_err(|why| format!("not ready: {why}"))?.listen();
    if address.ip().is_unspecified() {
        address.set_ip(if address.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        });
    }
    if !accepts(address) {
        return Err(format!("not ready: nothing accepts on {address}"));
    }
    Ok(format!(
        "player service status: ready: the daemon answers on {socket}, the broker settings load, {address} accepts"
    ))
}

/// The key, the host and the directory of the service's key for `settings`.
///
/// # Errors
/// The service's key is not named `service-key`: setup keeps the key and its certificate beside each other.
pub fn setup_paths(settings: &Settings) -> Result<(PathBuf, String, PathBuf), String> {
    let key = &settings.service_key;
    if key.file_name().and_then(|n| n.to_str()) != Some("service-key") {
        return Err(
            "service_key must be named service-key: setup keeps the key and the certificate beside each other".into()
        );
    }
    let out = key.parent().map_or_else(|| PathBuf::from("/"), Path::to_path_buf);
    Ok((settings.host_key.clone(), settings.host.clone(), out))
}

/// `player service setup [--if-due]`: the service's key and its certificate as `player@<host>`, made or renewed from the
/// host key by `ssh-keygen` (`p_act::service::setup`). The line to print.
///
/// # Errors
/// What went wrong.
pub fn setup(config: Option<PathBuf>, if_due: bool) -> Result<String, String> {
    const COMMAND: &str = "player service setup";
    let settings = Settings::load(&path_or_default(config))?;
    let (host_key, host, out) = setup_paths(&settings)?;
    if if_due {
        let now = p_act::Timestamp::now().map_or(0, p_act::Timestamp::unix);
        return match p_act::service::setup::run_if_due(&host_key, &host, &out, now, SERVICE_NAME)? {
            p_act::service::setup::IfDue::NotDue(days) => Ok(format!(
                "Not due: {days} days left of the service's certificate (renewed when {} or fewer remain).",
                p_act::service::setup::RENEW_WHEN_DAYS_LEFT
            )),
            p_act::service::setup::IfDue::Did(done, reason) => {
                Ok(format!("Due ({reason:?}). {}", p_act::service::setup::note(done, COMMAND)))
            }
        };
    }
    p_act::service::setup::run(&host_key, &host, &out, SERVICE_NAME)
        .map(|done| p_act::service::setup::note(done, COMMAND))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_refuses_to_start_as_root() {
        assert!(refuse_root(0, 0).is_err());
        assert!(refuse_root(1000, 0).is_err(), "an effective root is root");
        assert!(refuse_root(0, 1000).is_err(), "a real root can become root again");
        assert!(refuse_root(998, 998).is_ok());
    }

    #[test]
    fn check_reports_a_missing_used_directory_as_a_fault() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_used_dir(dir.path()).is_ok());
        let missing = check_used_dir(&dir.path().join("used")).unwrap_err();
        assert!(missing.starts_with("used_dir: "), "{missing}");
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(check_used_dir(&file).is_err());
    }
}
