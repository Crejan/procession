//! pledge's XPC service for the backup target, on a Mac (ADR `preserve-asks-pledge-for-its-target-over-xpc` in
//! `doc/adr/`, point 1).
//!
//! One Mach service, [`SERVICE`], which the property list of pledge's launch agent names. preserve asks here, and not
//! on `control.sock`, so that it can set the requirement on pledge on its connection: whatever else holds a socket's
//! path or this name gives it no answer. One message is one request, the command `backup.target` without arguments as
//! a line of `control.sock` holds it, and the answer is the one message that holds the reply `control.sock` gives.
//! Anything else ends the connection. Who is answered is checked as for the bound keys (`bound_service.rs`); the two
//! protocols stay apart.

use std::sync::Arc;

use crate::bound_service::{Kind, System, serve_preserve};
use crate::control::{target_reply, target_request};
use crate::control_rules::Rules;
use crate::shared::Shared;

/// The Mach service's name.
pub(crate) const SERVICE: &str = "de.c-it-work.procession.pledge.target";

/// The longest message that is read as a request.
const MAX_REQUEST: usize = 1024;

fn request(message: &[u8]) -> Option<String> {
    (message.len() <= MAX_REQUEST).then(|| target_request(message)).flatten()
}

/// Serves [`SERVICE`] for the release's pledge whose rule is `rules`, and returns.
///
/// # Errors
///
/// Why it is not served: a pledge that is not a release's, or no listener.
pub(crate) fn start(system: Arc<dyn System>, shared: &Arc<Shared>, rules: &Rules) -> Result<(), String> {
    let shared = Arc::clone(shared);
    let kind = Kind {
        name: SERVICE,
        what: "backup target service",
        one_request: |message| request(message).is_some(),
        not_one: "a message is not the one request backup.target",
        without: "preserve gets no backup target from this pledge",
    };
    serve_preserve(
        system,
        rules,
        kind,
        Arc::new(move |gate, peer, requests| {
            for message in requests {
                if let Err(why) = gate.judge(peer.process()) {
                    gate.dropped(why);
                    peer.cancel();
                    return;
                }
                let Some(reference) = request(&message) else { return };
                match serde_json::to_vec(&target_reply(&shared, &reference)) {
                    Ok(reply) => peer.send(&reply),
                    Err(_) => peer.cancel(),
                }
            }
        }),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::bound_service::tests::{Came, Client, PRESERVES, Program, TEAM, World};
    use crate::code_identity::Direct;
    use crate::control_rules::{PLEDGE, PRESERVE_APP};
    use crate::testing::Rig;

    const NAME: &str = "de.c-it-work.procession.pledge.target";
    /// What preserve sends, byte for byte.
    const QUESTION: &str = r#"{"schema_version":1,"type":"command","ref":"1","name":"backup.target","args":{}}"#;

    fn served(rig: &Rig) -> Arc<World> {
        let world = Arc::new(World::default());
        let own = Direct { name: format!("signed:{TEAM}:{PLEDGE}"), worth: Ok(()) };
        start(Arc::clone(&world) as Arc<dyn System>, &rig.shared, &Rules::for_release(Some(&own))).expect("served");
        world
    }

    #[test]
    fn target_service_serves_only_preserve() {
        let rig = Rig::new([]);
        let world = served(&rig);
        let ask = |program: Program, message: &str| Client::connect_to(&world, NAME, program).send(message.as_bytes());

        // preserve gets what `control.sock` replies: this pledge keeps no target.
        let Came::Message(reply) = ask(PRESERVES, QUESTION) else { panic!("preserve was not answered") };
        assert_eq!(
            serde_json::from_slice::<Value>(&reply).expect("json"),
            json!({"schema_version": 1, "type": "reply", "ref": "1", "result": "error", "error": "no-backup"})
        );

        for (what, program) in [
            ("another program of the team", Program { identifier: PLEDGE, ..PRESERVES }),
            ("preserve's app", Program { identifier: PRESERVE_APP, ..PRESERVES }),
            ("preserve's identifier under another team", Program { team: "ZZZZZ99999", ..PRESERVES }),
            ("preserve that code can be let into", Program { lets_code_in: true, ..PRESERVES }),
            ("preserve without the hardened runtime", Program { hardened: false, ..PRESERVES }),
            ("preserve of another user", Program { user_is_pledges: false, ..PRESERVES }),
        ] {
            assert_eq!(ask(program, QUESTION), Came::Cancelled, "{what}");
        }

        // Anything but the one request ends preserve's own connection.
        let long = QUESTION.replace("\"1\",", &format!("\"1\",{}", " ".repeat(MAX_REQUEST)));
        for other in [
            QUESTION.replace("backup.target", "keys.list"),
            QUESTION.replace("{}", r#"{"all":true}"#),
            QUESTION.replace("\"schema_version\":1", "\"schema_version\":2"),
            format!("{QUESTION}\n{QUESTION}"),
            long,
        ] {
            assert_eq!(ask(PRESERVES, &other), Came::Cancelled, "{other}");
        }

        // A pledge that is not a release's serves no such service.
        let unserved = Arc::new(World::default());
        assert!(start(Arc::clone(&unserved) as Arc<dyn System>, &rig.shared, &Rules::open()).is_err());
        assert!(unserved.listeners.lock().expect("lock").is_empty());
    }
}
