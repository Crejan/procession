//! The helper's end on a Mac: `p_ermit::xpc::serve` with the helper's logic behind it. Nothing here decides anything
//! the logic does not: it reads the team from the helper's own signature, puts preserve's requirement on every
//! connection, numbers the connections, and ends the process when the last served one ends.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use p_ermit::xpc::{self, Event};

use super::helper::{Helper, Paths};
use super::protocol::{HELPER_IDENTIFIER, PRESERVE_IDENTIFIER, RUN_DIR, STATE_DIR};
use super::tools::Tools;

/// Serves until the last connection ends, then ends the process with status 0; ends it with status 2 and a line on
/// standard error where it cannot start.
pub fn run() -> ! {
    let team = match xpc::own_team() {
        xpc::OwnTeam::Team(team) => team,
        xpc::OwnTeam::NoTeam => stop("this helper is signed by no team"),
        xpc::OwnTeam::NotRead(why) => stop(&format!("its own signature could not be read: {why}")),
    };
    let Some(requirement) = xpc::developer_id_requirement(&team, PRESERVE_IDENTIFIER) else {
        stop("the team in its own signature is not a team identifier")
    };
    let paths = Paths { run: RUN_DIR.into(), state: STATE_DIR.into(), owner: 0 };
    let helper = match Helper::start(Tools::system(), paths) {
        Ok(helper) => Arc::new(helper),
        Err(why) => stop(&why),
    };
    let numbers = AtomicU64::new(1);
    xpc::serve(
        HELPER_IDENTIFIER,
        &requirement,
        Box::new(move |peer| {
            let connection = numbers.fetch_add(1, Ordering::Relaxed);
            let helper = Arc::clone(&helper);
            Box::new(move |event| match event {
                Event::Data(bytes) => {
                    let answer = helper.answer(connection, peer.user(), bytes);
                    peer.send(&answer.reply);
                    answer.cancel
                }
                Event::End(_) => {
                    if helper.ended(connection) {
                        std::process::exit(0);
                    }
                    true
                }
            })
        }),
    )
}

fn stop(why: &str) -> ! {
    eprintln!("preserve-helper: cannot start: {why}");
    std::process::exit(2)
}
