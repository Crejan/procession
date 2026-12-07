//! Who may say what on `control.sock`: the rule per command and peer (ADR `mac-apps-from-atticus-behind-the-sockets`).
//!
//! A release's pledge (the one signed under its own identifier with a Developer ID) admits on `control.sock` only
//! programs of its own team: pledge's command line and pledge's app for every command, preserve's app for exactly
//! `keys.list`, `keys.create` of a bound key for preserve's engine, `status` and `backup.target`, and preserve's engine
//! (its daemon and command line) for `backup.target` only. A program is the connecting process
//! by its own code signature, never one that started it ([`crate::code_identity::Direct`]); a process that is not
//! signed so, or not held valid, is dropped like one whose credentials cannot be read. Any other pledge (the
//! development form, a build from the checkout, anything not a release) keeps the rule it had: every program of the
//! person's own user may say everything, and the development form says it protects nothing.
//!
//! A rule is no approval. What widens something still has a check of its own on the command: a key a program
//! asks for is made only after the person's yes in pledge's own dialog or the holder's check, whoever asked.

use serde_json::Value;

use crate::code_identity::Direct;
use crate::control::Code;

/// The identifier of pledge's command line, fixed for every release (`doc/mvp-install.md`, "The identifiers").
pub const PLEDGE: &str = "de.c-it-work.procession.pledge";
/// The identifier of pledge's app.
pub const PLEDGE_APP: &str = "de.c-it-work.procession.pledge.app";
/// The identifier of preserve's engine, the program a bound key made by preserve's app is for, and of its daemon.
pub const PRESERVE: &str = "de.c-it-work.procession.preserve";
/// The identifier of preserve's app.
pub const PRESERVE_APP: &str = "de.c-it-work.procession.preserve.app";

/// Which of preserve's programs may call a command; pledge's own may call every one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preserve {
    /// Neither.
    No,
    /// The app (the arguments of `keys.create` are checked as well: [`Access::check`]).
    App,
    /// The app and the engine.
    AppAndEngine,
}

/// Every command of `control.sock`, and which of preserve's programs may call it.
pub const COMMANDS: &[(&str, Preserve)] = &[
    ("status", Preserve::App),
    ("services.list", Preserve::No),
    ("setup", Preserve::No),
    ("vpn.certificate", Preserve::No),
    ("vpn.profile", Preserve::No),
    ("vpn.retire", Preserve::No),
    ("keys.list", Preserve::App),
    ("keys.create", Preserve::App),
    ("keys.retire", Preserve::No),
    ("backup.target", Preserve::AppAndEngine),
    ("programs.list", Preserve::No),
    ("programs.admit", Preserve::No),
    ("programs.block", Preserve::No),
    ("programs.forget", Preserve::No),
    ("agents.start", Preserve::No),
    ("agents.delivered", Preserve::No),
    ("agents.failed", Preserve::No),
    ("agents.list", Preserve::No),
    ("agents.withdraw", Preserve::No),
    ("record", Preserve::No),
    ("events.subscribe", Preserve::No),
    ("jobs.list", Preserve::No),
    ("jobs.cancel", Preserve::No),
];

/// What a connecting program is to `control.sock`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// The person's own: pledge's command line and app, or any program of the user where the rule is open.
    Person,
    /// Preserve's app.
    PreserveApp,
    /// Preserve's engine: its daemon and its command line.
    PreserveEngine,
}

impl Class {
    fn may(self, who: Preserve) -> bool {
        match self {
            Class::Person => true,
            Class::PreserveApp => who != Preserve::No,
            Class::PreserveEngine => who == Preserve::AppAndEngine,
        }
    }
}

/// What one connection may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    class: Class,
    /// The team of a release's pledge: a program is named by its signature, so a bound key may be made only for a
    /// name that is one. `None` where the rule is open.
    team: Option<String>,
}

impl Access {
    /// Every command, as before the rule per peer: the development form and every test that is not about it.
    #[must_use]
    pub fn open() -> Self {
        Self { class: Class::Person, team: None }
    }

    /// The class of the peer.
    #[must_use]
    pub fn class(&self) -> Class {
        self.class
    }

    /// The commands this peer may call, in the order of [`COMMANDS`].
    #[must_use]
    pub fn commands(&self) -> Vec<&'static str> {
        COMMANDS.iter().filter(|(_, who)| self.class.may(*who)).map(|(name, _)| *name).collect()
    }

    /// Whether this peer may subscribe to events.
    #[must_use]
    pub fn events(&self) -> bool {
        self.class == Class::Person
    }

    /// Whether this peer may call `name` with `args`. A name that is no command is not decided here.
    ///
    /// # Errors
    ///
    /// [`Code::Refused`].
    pub fn check(&self, name: &str, args: &Value) -> Result<(), Code> {
        let Some((_, who)) = COMMANDS.iter().find(|(known, _)| *known == name) else { return Ok(()) };
        if self.class == Class::Person {
            return Ok(());
        }
        if !self.class.may(*who) {
            return Err(Code::Refused);
        }
        // The one thing preserve's app makes: the bound key of its engine, for its one setup flow.
        if name == "keys.create" {
            let engine = self.team.as_ref().map(|team| format!("signed:{team}:{PRESERVE}"));
            let own = args.get("purpose").and_then(Value::as_str) == Some("bound")
                && engine.is_some()
                && args.get("program").and_then(Value::as_str) == engine.as_deref();
            if !own {
                return Err(Code::Refused);
            }
        }
        Ok(())
    }

    /// Whether `program` may be the program of a bound key: where programs are named by their signature, only a name
    /// that is one (`signed:` or `adhoc:`), so that a key is not bound to a path that anything can stand on.
    #[must_use]
    pub fn names_a_program(&self, program: &str) -> bool {
        self.team.is_none() || program.starts_with("signed:") || program.starts_with("adhoc:")
    }
}

/// The rule of one pledge.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    team: Option<String>,
}

impl Rules {
    /// Every program of the person's user: the development form.
    #[must_use]
    pub fn open() -> Self {
        Self::default()
    }

    /// The rule of the pledge whose own signature is `own`: closed if it is a release's, that is signed with a
    /// Developer ID under [`PLEDGE`] and held valid; open otherwise.
    #[must_use]
    pub fn for_release(own: Option<&Direct>) -> Self {
        let team = own
            .filter(|own| own.worth.is_ok())
            .and_then(|own| own.name.strip_prefix("signed:"))
            .and_then(|rest| rest.split_once(':'))
            .filter(|(_, identifier)| *identifier == PLEDGE)
            .map(|(team, _)| team.to_owned());
        Self { team }
    }

    /// Whether programs are admitted by their signature.
    #[must_use]
    pub fn closed(&self) -> bool {
        self.team.is_some()
    }

    /// The team of a release's pledge.
    #[must_use]
    pub fn team(&self) -> Option<&str> {
        self.team.as_deref()
    }

    /// What `peer` may do, or why it is not admitted at all (for one line on the standard error, never for the peer).
    ///
    /// # Errors
    ///
    /// The reason.
    pub fn admit(&self, peer: Option<&Direct>) -> Result<Access, &'static str> {
        let Some(team) = &self.team else { return Ok(Access::open()) };
        let peer = peer.ok_or("its code signature could not be read")?;
        if peer.worth.is_err() {
            return Err("it is not code that holds a Developer ID signature, valid and with the hardened runtime");
        }
        let (own_team, identifier) = peer
            .name
            .strip_prefix("signed:")
            .and_then(|rest| rest.split_once(':'))
            .ok_or("it is not code signed with a Developer ID")?;
        if own_team != team {
            return Err("it is not of this pledge's team");
        }
        let class = match identifier {
            PLEDGE | PLEDGE_APP => Class::Person,
            PRESERVE_APP => Class::PreserveApp,
            PRESERVE => Class::PreserveEngine,
            _ => return Err("it is no program that may use this socket"),
        };
        Ok(Access { class, team: Some(team.clone()) })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::code_identity::Why;

    const TEAM: &str = "TEAMTEAM01";

    fn signed(team: &str, identifier: &str) -> Direct {
        Direct { name: format!("signed:{team}:{identifier}"), worth: Ok(()) }
    }

    fn release() -> Rules {
        Rules::for_release(Some(&signed(TEAM, PLEDGE)))
    }

    #[test]
    fn a_pledge_that_is_not_a_releases_admits_every_program_of_the_user_as_before() {
        for own in [
            None,
            Some(Direct { name: "/usr/local/bin/pledge".into(), worth: Err(Why::NotSigned) }),
            Some(signed(TEAM, "de.example.pledge-built-by-hand")),
            Some(Direct { name: format!("signed:{TEAM}:{PLEDGE}"), worth: Err(Why::NotValid) }),
        ] {
            let rules = Rules::for_release(own.as_ref());
            assert!(!rules.closed(), "{own:?}");
            let access =
                rules.admit(Some(&Direct { name: "/bin/sh".into(), worth: Err(Why::NotSigned) })).expect("any");
            assert_eq!(access, Access::open());
            assert_eq!(rules.admit(None), Ok(Access::open()));
        }
    }

    #[test]
    fn a_releases_pledge_admits_only_programs_of_its_team_by_identifier() {
        let rules = release();
        assert_eq!(rules.team(), Some(TEAM));
        let class = |peer: &Direct| rules.admit(Some(peer)).map(|access| access.class());
        assert_eq!(class(&signed(TEAM, PLEDGE)), Ok(Class::Person));
        assert_eq!(class(&signed(TEAM, PLEDGE_APP)), Ok(Class::Person));
        assert_eq!(class(&signed(TEAM, PRESERVE_APP)), Ok(Class::PreserveApp));
        assert_eq!(class(&signed(TEAM, PRESERVE)), Ok(Class::PreserveEngine));
        assert!(class(&signed(TEAM, "de.example.other")).is_err());
        // The same identifier under another team is another program.
        assert!(class(&signed("OTHERTEAM1", PRESERVE_APP)).is_err());
        assert!(class(&signed("OTHERTEAM1", PRESERVE)).is_err());
        assert!(class(&signed("OTHERTEAM1", PLEDGE)).is_err());
    }

    #[test]
    fn what_is_not_developer_id_code_held_valid_is_not_admitted_whatever_its_name() {
        let rules = release();
        for peer in [
            Direct { name: "/Applications/Preserve.app/Contents/MacOS/p".into(), worth: Err(Why::NotSigned) },
            Direct { name: "apple:com.apple.nc".into(), worth: Err(Why::AppleTool) },
            Direct { name: format!("adhoc:aa11:/tmp/{PRESERVE_APP}"), worth: Ok(()) },
            Direct { name: format!("signed:{TEAM}:{PRESERVE_APP}"), worth: Err(Why::NotValid) },
            Direct { name: format!("signed:{TEAM}:{PRESERVE_APP}"), worth: Err(Why::NoHardenedRuntime) },
            Direct { name: format!("signed:{TEAM}:{PRESERVE_APP}"), worth: Err(Why::OpenToCode) },
        ] {
            assert!(rules.admit(Some(&peer)).is_err(), "{peer:?}");
        }
        assert!(rules.admit(None).is_err(), "a signature that could not be read");
    }

    fn app() -> Access {
        release().admit(Some(&signed(TEAM, PRESERVE_APP))).expect("admitted")
    }

    #[test]
    fn preserves_app_may_call_exactly_status_backup_target_and_keys_list_and_its_engines_bound_key() {
        let access = app();
        assert_eq!(access.commands(), ["status", "keys.list", "keys.create", "backup.target"]);
        assert!(!access.events());
        for name in ["status", "keys.list", "backup.target"] {
            assert_eq!(access.check(name, &json!({})), Ok(()));
        }
        let bound =
            |program: &str| json!({"purpose": "bound", "program": program, "user": "u", "host_key": "SHA256:x"});
        assert_eq!(access.check("keys.create", &bound(&format!("signed:{TEAM}:{PRESERVE}"))), Ok(()));
        for refused in [
            bound(&format!("signed:{TEAM}:de.example.other")),
            bound(&format!("signed:OTHERTEAM1:{PRESERVE}")),
            bound("/usr/bin/ssh"),
            json!({"purpose": "shared"}),
            json!({"purpose": "confirmed"}),
            json!({}),
        ] {
            assert_eq!(access.check("keys.create", &refused), Err(Code::Refused), "{refused}");
        }
        for (name, _) in COMMANDS.iter().filter(|(_, who)| *who == Preserve::No) {
            assert_eq!(access.check(name, &json!({})), Err(Code::Refused), "{name}");
        }
    }

    #[test]
    fn preserves_engine_may_call_backup_target_and_nothing_else() {
        let access = release().admit(Some(&signed(TEAM, PRESERVE))).expect("admitted");
        assert_eq!(access.commands(), ["backup.target"]);
        assert!(!access.events());
        assert_eq!(access.check("backup.target", &json!({})), Ok(()));
        let own_key = json!({"purpose": "bound", "program": format!("signed:{TEAM}:{PRESERVE}")});
        for (name, _) in COMMANDS.iter().filter(|(name, _)| *name != "backup.target") {
            assert_eq!(access.check(name, &own_key), Err(Code::Refused), "{name}");
        }
    }

    #[test]
    fn the_person_may_call_every_command_and_a_name_that_is_no_command_is_for_the_dispatch_to_refuse() {
        let access = release().admit(Some(&signed(TEAM, PLEDGE_APP))).expect("admitted");
        assert_eq!(access.commands().len(), COMMANDS.len());
        assert!(access.events());
        assert_eq!(access.check("keys.create", &json!({"purpose": "shared"})), Ok(()));
        assert_eq!(app().check("no.such", &json!({})), Ok(()));
    }

    #[test]
    fn where_programs_are_named_by_signature_a_bound_key_is_for_a_name_that_is_one() {
        let closed = release().admit(Some(&signed(TEAM, PLEDGE))).expect("admitted");
        assert!(closed.names_a_program(&format!("signed:{TEAM}:{PRESERVE}")));
        assert!(closed.names_a_program("signed:OTHERTEAM1:de.example.tool"));
        assert!(closed.names_a_program("adhoc:aa11:/tmp/tool"));
        assert!(!closed.names_a_program("/usr/bin/ssh"));
        assert!(!closed.names_a_program("apple:com.apple.ssh"));
        assert!(Access::open().names_a_program("/usr/bin/ssh"), "the development form names programs by path");
    }
}
