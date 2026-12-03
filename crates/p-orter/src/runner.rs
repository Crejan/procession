//! `porter run <catalogue> <verb> [parameter...]`: what the one sudo rule of a catalogue lets the service's account
//! run, under the catalogue's account. Every word after the verb is a parameter, never an option. The runner checks the
//! parameters itself, reads its site values from the settings file and builds the environment of what it starts.
//!
//! stdout is the answer, one JSON record per line, and only of a run that ended with 0. stderr is for the service's
//! log.

use std::io::Write;

use crate::settings::Settings;
use crate::{Catalogue, accepted, action};

/// The command did what the verb says.
pub const RC_DONE: u8 = 0;
/// Certainly nothing was changed: the command could not be started, or what comes before it failed.
pub const RC_UNAVAILABLE: u8 = 3;
/// A rule of the runner refuses the call. Nothing was changed.
pub const RC_REFUSED: u8 = 64;
/// The verb's command was started and there is no good result.
pub const RC_FAILED: u8 = 70;

/// How a verb ended. The words are causes for a log: no value of a call and no text of a command's output, except a
/// command's stderr made visible and bounded.
#[derive(Debug, PartialEq, Eq)]
pub enum Ran {
    Done(Vec<u8>),
    Unavailable(String),
    Refused(String),
    Failed(String),
}

/// Finds the verb in the catalogues that are on, checks the account and the parameters, and runs it.
#[must_use]
pub fn dispatch(catalogues: &[Box<dyn Catalogue>], euid: u32, words: &[String]) -> Ran {
    let [name, verb, params @ ..] = words else {
        return Ran::Refused("usage: run <catalogue> <verb> [parameter...]".into());
    };
    let Some(catalogue) = catalogues.iter().find(|c| c.name() == name.as_str()) else {
        return Ran::Refused("no such catalogue is on".into());
    };
    match p_ermit::peer::account_id(catalogue.account()) {
        Ok(Some(uid)) if uid == euid && uid != 0 => {}
        Ok(_) => return Ran::Refused("not running as the catalogue's account, which is not root".into()),
        Err(_) => return Ran::Unavailable("the accounts cannot be read".into()),
    }
    let wanted = action(name, verb);
    let tools = catalogue.tools();
    // The verb is held to its own spelling: `mark-read`, not `mark read`.
    let Some(tool) = tools.iter().find(|t| t.action == wanted && !verb.contains(' ')) else {
        return Ran::Refused("no such verb".into());
    };
    if !accepted(tool, params) {
        return Ran::Refused("parameters not accepted".into());
    }
    catalogue.run(verb, params)
}

/// The runner as the binary runs it: the settings, the catalogues that are on, the verb. Returns the exit code.
pub fn main(settings: &std::path::Path, words: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let ran = match Settings::load(settings) {
        // SAFETY: `geteuid` has no preconditions.
        Ok(settings) => dispatch(&settings.catalogues(), unsafe { libc::geteuid() }, words),
        Err(why) => Ran::Unavailable(why),
    };
    let (rc, cause) = match ran {
        Ran::Done(answer) => {
            return if out.write_all(&answer).and_then(|()| out.flush()).is_ok() { RC_DONE } else { RC_FAILED };
        }
        Ran::Unavailable(why) => (RC_UNAVAILABLE, why),
        Ran::Refused(why) => (RC_REFUSED, why),
        Ran::Failed(why) => (RC_FAILED, why),
    };
    let _ = writeln!(err, "{}", p_act::service::text_rule::visible(&cause, 600).0);
    rc
}
