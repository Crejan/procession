//! `probe setup`: the service's key and its certificate, made with `ssh-keygen`. The work is `p_act::service::setup`'s, the
//! same for every service; what is probe's is its name (the principal is `probe@<host>`) and the command it prints.

use std::path::Path;

use crate::service::SERVICE_NAME;

pub use p_act::service::setup::{
    Done, Due, Found, IfDue, RENEW_WHEN_DAYS_LEFT, Reason, VALIDITY, decide, inspect, system_keygen,
};

/// How probe's setup is run, in the notes it prints.
const COMMAND: &str = "probe setup";

/// Makes the service's key and certificate, or renews the certificate (`p_act::service::setup::run`).
///
/// # Errors
/// What `ssh-keygen` said, or why a file could not be prepared.
pub fn run(host_key: &Path, host: &str, out: &Path) -> Result<Done, String> {
    p_act::service::setup::run(host_key, host, out, SERVICE_NAME)
}

/// `run`, but only when the certificate is due (`p_act::service::setup::run_if_due`).
///
/// # Errors
/// As [`run`].
pub fn run_if_due(host_key: &Path, host: &str, out: &Path, now: i64) -> Result<IfDue, String> {
    p_act::service::setup::run_if_due(host_key, host, out, now, SERVICE_NAME)
}

/// What to tell the person who ran it.
#[must_use]
pub fn note(done: Done) -> String {
    p_act::service::setup::note(done, COMMAND)
}
