//! The commands around the service: `player service serve`, `check` and `setup`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use p_act::service::Actions as _;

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

/// `player service serve`: until the process ends.
///
/// # Errors
/// Why it cannot start, or why the listener stopped.
pub fn serve(config: Option<PathBuf>) -> Result<(), String> {
    let (uid, euid) = ids();
    refuse_root(uid, euid)?;
    let settings = Settings::load(&path_or_default(config))?;
    let listener = settings.http_settings()?;
    let service = build(&settings, Box::new(|line: &str| eprintln!("player service: {line}")))?;
    eprintln!(
        "player service: approvals from the broker at {}, views from {}",
        settings.broker.address,
        settings.daemon_socket.display()
    );
    p_act::service::http::serve(&listener, Arc::new(service), |bound| {
        eprintln!("player service: listening on {bound}");
    })
}

/// What a successful `player service check` did not look at.
const NOT_CHECKED: &str = "player service check: not checked: binding `listen`, reaching the broker, the used-identifier \
                           directory (`serve` makes it), the daemon's socket, and the account it runs as";

/// `player service check`: reads and checks what `serve` would read, makes and binds nothing. The lines to print.
///
/// # Errors
/// What `serve` would refuse.
pub fn check(config: Option<PathBuf>) -> Result<Vec<String>, String> {
    let path = path_or_default(config);
    let settings = Settings::load(&path)?;
    settings.shared()?;
    let listener = settings.http_settings()?;
    if let Some(files) = listener.tls() {
        p_act::service::http_tls::TlsServer::load(files).map_err(|e| e.to_string())?;
    }
    p_act::sign::Signer::certified(&settings.service_key)
        .map_err(|e| format!("{}: {e}", settings.service_key.display()))?;
    Ok(vec![
        format!("player service check: `player service serve` would start with {}", path.display()),
        NOT_CHECKED.into(),
    ])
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
}
