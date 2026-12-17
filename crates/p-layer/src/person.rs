//! Who a login is, for a change made on their behalf: [`resolve`], and whether they are an administrator:
//! [`resolve_admin`]. Everything is read from the account database at
//! every call; nothing is cached. The checks are these and no others: a well-formed login, an account by that name,
//! its uid naming the same login back, and membership of `user_group` (an administrator: of `admin_group`, or uid 0).
//!
//! Membership is what `getgrouplist` says ([`p_ermit::peer::account_groups`]): the group of the account's own primary
//! gid, and every group whose member list holds the login. A member list holds names, not uids, so a group that lists
//! the login entitles whichever account the login resolves to.

use p_ermit::peer::{self, Account};

use crate::authz::Refusal;
use crate::config::Config;

/// A resolved person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    /// The login, as asked.
    pub login: String,
    /// The account's uid.
    pub uid: u32,
    /// The account's primary gid.
    pub gid: u32,
}

/// The account database did not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unanswered;

/// The lookups [`resolve`] makes; [`System`] asks the host.
pub trait Accounts {
    /// The account called `login`; `None` when there is none.
    ///
    /// # Errors
    /// The database did not answer.
    fn account(&self, login: &str) -> Result<Option<Account>, Unanswered>;

    /// The name of the account with `uid`; `None` when there is none.
    ///
    /// # Errors
    /// The database did not answer.
    fn login_of(&self, uid: u32) -> Result<Option<String>, Unanswered>;

    /// The names of the groups of `login` whose primary gid is `gid`, that group included.
    ///
    /// # Errors
    /// The database did not answer.
    fn groups(&self, login: &str, gid: u32) -> Result<Vec<String>, Unanswered>;
}

/// The host's account database, through p-ermit. Every lookup can block on a site with a directory service.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Accounts for System {
    fn account(&self, login: &str) -> Result<Option<Account>, Unanswered> {
        peer::account(login).map_err(|_| Unanswered)
    }

    fn login_of(&self, uid: u32) -> Result<Option<String>, Unanswered> {
        peer::account_name(uid).map_err(|_| Unanswered)
    }

    fn groups(&self, login: &str, gid: u32) -> Result<Vec<String>, Unanswered> {
        peer::account_groups(login, gid).map_err(|_| Unanswered)
    }
}

/// The account `login` names: well-formed, an account by that name, and its uid naming the same login back.
fn named(login: &str, accounts: &impl Accounts) -> Result<Person, Refusal> {
    let unavailable = |Unanswered| Refusal::AccountDatabaseUnavailable;
    if !p_ermit::text::is_login(login) {
        return Err(Refusal::PersonUnknown);
    }
    let account = accounts.account(login).map_err(unavailable)?.ok_or(Refusal::PersonUnknown)?;
    if accounts.login_of(account.uid).map_err(unavailable)?.as_deref() != Some(login) {
        return Err(Refusal::PersonUidShared);
    }
    Ok(Person { login: login.to_owned(), uid: account.uid, gid: account.gid })
}

/// The person `login` names, if `config` entitles them to have their own threads changed.
///
/// # Errors
/// `person_unknown`, `person_uid_shared`, `person_not_entitled`, or `account_database_unavailable` when a lookup
/// did not answer; the first that applies, in that order of the lookups.
pub fn resolve(login: &str, config: &Config, accounts: &impl Accounts) -> Result<Person, Refusal> {
    let person = named(login, accounts)?;
    let group = config.user_group().ok_or(Refusal::PersonNotEntitled)?;
    let groups = accounts.groups(login, person.gid).map_err(|Unanswered| Refusal::AccountDatabaseUnavailable)?;
    if !groups.iter().any(|g| g == group) {
        return Err(Refusal::PersonNotEntitled);
    }
    Ok(person)
}

/// The person `login` names, if they are an administrator: root (uid 0), or a member of `config`'s `admin_group`.
/// `user_group` does not enter: an administrator is not bound by it.
///
/// # Errors
/// As [`resolve`], with `not_admin` in place of `person_not_entitled`.
pub fn resolve_admin(login: &str, config: &Config, accounts: &impl Accounts) -> Result<Person, Refusal> {
    let person = named(login, accounts)?;
    if person.uid == 0 {
        return Ok(person);
    }
    let group = config.admin_group.as_str();
    let groups = accounts.groups(login, person.gid).map_err(|Unanswered| Refusal::AccountDatabaseUnavailable)?;
    if group.is_empty() || !groups.iter().any(|g| g == group) {
        return Err(Refusal::NotAdmin);
    }
    Ok(person)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entitling(group: Option<&str>) -> Config {
        Config { user_group: group.map(str::to_owned), ..Config::default() }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Step {
        Account,
        LoginOf,
        Groups,
    }

    /// A user and a group database answered as `getpwnam`, `getpwuid` (the first entry wins) and `getgrouplist`.
    #[derive(Default)]
    struct Fake {
        passwd: Vec<(&'static str, u32, u32)>,
        group: Vec<(&'static str, u32, Vec<&'static str>)>,
        down: Option<Step>,
    }

    impl Fake {
        fn up(&self, step: Step) -> Result<(), Unanswered> {
            if self.down == Some(step) { Err(Unanswered) } else { Ok(()) }
        }
    }

    impl Accounts for Fake {
        fn account(&self, login: &str) -> Result<Option<Account>, Unanswered> {
            self.up(Step::Account)?;
            Ok(self.passwd.iter().find(|p| p.0 == login).map(|&(_, uid, gid)| Account { uid, gid }))
        }

        fn login_of(&self, uid: u32) -> Result<Option<String>, Unanswered> {
            self.up(Step::LoginOf)?;
            Ok(self.passwd.iter().find(|p| p.1 == uid).map(|p| p.0.to_owned()))
        }

        fn groups(&self, login: &str, gid: u32) -> Result<Vec<String>, Unanswered> {
            self.up(Step::Groups)?;
            let of = self.group.iter().filter(|g| g.1 == gid || g.2.contains(&login));
            Ok(of.map(|g| g.0.to_owned()).collect())
        }
    }

    fn rt() -> Config {
        entitling(Some("rt"))
    }

    #[test]
    fn a_uid_with_two_names_is_refused_for_the_name_it_does_not_give_back() {
        let db = Fake {
            passwd: vec![("alice", 1000, 1000), ("mallory", 1000, 1000)],
            group: vec![("rt", 1000, vec![])],
            down: None,
        };
        assert_eq!(resolve("mallory", &rt(), &db), Err(Refusal::PersonUidShared));
        assert_eq!(resolve("alice", &rt(), &db), Ok(Person { login: "alice".into(), uid: 1000, gid: 1000 }));
    }

    #[test]
    fn a_database_that_does_not_answer_never_passes() {
        for step in [Step::Account, Step::LoginOf, Step::Groups] {
            let db = Fake {
                passwd: vec![("alice", 1000, 1000)],
                group: vec![("rt", 1000, vec!["alice"])],
                down: Some(step),
            };
            assert_eq!(resolve("alice", &rt(), &db), Err(Refusal::AccountDatabaseUnavailable));
        }
    }

    #[test]
    fn the_primary_group_alone_or_a_supplementary_group_alone_entitles() {
        let primary = Fake { passwd: vec![("alice", 1000, 50)], group: vec![("rt", 50, vec![])], down: None };
        assert!(resolve("alice", &rt(), &primary).is_ok());
        let listed = Fake {
            passwd: vec![("alice", 1000, 1000)],
            group: vec![("alice", 1000, vec![]), ("rt", 50, vec!["alice"])],
            down: None,
        };
        assert!(resolve("alice", &rt(), &listed).is_ok());
    }

    // The account database of the host running the tests.

    fn own_login() -> String {
        peer::account_of(peer::own_uid()).expect("the account running the tests has a name in the user database")
    }

    #[test]
    fn the_running_account_resolves_when_user_group_names_one_of_its_groups() {
        let login = own_login();
        let own = System.account(&login).unwrap().unwrap();
        let groups = System.groups(&login, own.gid).unwrap();
        for group in [groups.first().map(String::as_str), groups.last().map(String::as_str)] {
            let person = resolve(&login, &entitling(group), &System).unwrap();
            assert_eq!(person, Person { login: login.clone(), uid: peer::own_uid(), gid: own.gid });
        }
        assert_eq!(resolve(&login, &entitling(None), &System), Err(Refusal::PersonNotEntitled));
        assert_eq!(resolve(&login, &entitling(Some("")), &System), Err(Refusal::PersonNotEntitled));
        assert_eq!(
            resolve(&login, &entitling(Some("no-such-group-p-layer")), &System),
            Err(Refusal::PersonNotEntitled)
        );
    }

    #[test]
    fn a_group_the_running_account_is_not_in_does_not_entitle_though_its_gid_would() {
        let login = own_login();
        let own = System.account(&login).unwrap().unwrap();
        let groups = System.groups(&login, own.gid).unwrap();
        let candidates = ["nogroup", "nobody", "daemon", "kmem", "sys", "tty", "mail", "bin", "news", "operator"];
        let (name, gid) = candidates
            .iter()
            .filter(|&&n| !groups.iter().any(|g| g == n))
            .find_map(|&n| Some((n, peer::group_id(n).ok()??)))
            .expect("a system group the running account is not in");
        assert_eq!(resolve(&login, &entitling(Some(name)), &System), Err(Refusal::PersonNotEntitled));
        // `getgrouplist` takes the primary gid on trust, whoever the login is: only the account's own gid may be passed.
        assert!(System.groups("no-such-login-p-layer", gid).unwrap().iter().any(|g| g == name));
    }

    #[test]
    fn a_login_that_is_malformed_or_not_in_the_database_is_unknown() {
        for login in ["no-such-login-p-layer", "", "Root", "a b", "-x", &"a".repeat(33)] {
            assert_eq!(resolve(login, &entitling(Some("x")), &System), Err(Refusal::PersonUnknown), "{login:?}");
        }
    }
}
