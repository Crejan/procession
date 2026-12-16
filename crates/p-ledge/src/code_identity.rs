//! Who a program is, from its code signature (`SPEC.md`, section 3, "Who a program is").
//!
//! On a Mac the connecting process of the SSH agent socket is named by the code signing identity of a link of its
//! chain of parents, and what the person may answer about it follows from what that signature is worth (ADR
//! `admit-generally-only-identified-code`). Everything that is a rule is here and runs anywhere: reading a chain,
//! choosing the link that names the program, naming it, and saying whether "admit generally" may be offered.
//! What only a Mac can do, reading one process's signature and parent, is the [`System`] seam; `code_signature_mac.rs`
//! is its Mac side, and the tests of this file run against a model of it, as `holder_service.rs` does for libxpc.
//!
//! Information about another process is never what makes pledge sign: a process id can be reused, and the chain has
//! holes (`exec` and re-parenting drop links, a program with its own SSH implementation ends the chain at itself).
//! So a name that is not worth a standing decision says so, and the program is then asked about each time.

use std::collections::BTreeSet;

/// The most links read: a chain longer than this is no chain pledge vouches for.
pub const MAX_LINKS: usize = 32;

/// The process id of `launchd`: the root of every chain on a Mac.
pub const LAUNCHD: i32 = 1;

/// Entitlements that let code of another program into a signed one, so that the hardened runtime protects nothing.
/// The same three the key holder refuses in pledge (`mac/src/PeerRequirement.swift`).
pub const LETTING_CODE_IN: [&str; 3] = [
    "com.apple.security.get-task-allow",
    "com.apple.security.cs.disable-library-validation",
    "com.apple.security.cs.allow-dyld-environment-variables",
];

/// What the code of a process is signed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signing {
    /// A Developer ID Application certificate, of this team.
    DeveloperId { team: String },
    /// Apple's own: a tool of the system or an application Apple signs.
    Apple,
    /// Ad-hoc: a hash and no certificate. Names one exact build.
    AdHoc,
    /// Any other signature: a development certificate, the App Store, a certificate made by the person, or one that
    /// the system does not hold valid.
    Other,
    /// No signature.
    Unsigned,
}

/// One process of a chain, as the system says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The process.
    pub pid: i32,
    /// The program's path, when it could be read.
    pub path: Option<String>,
    /// What the code is signed with.
    pub signing: Signing,
    /// The code signing identifier, when there is a signature.
    pub identifier: Option<String>,
    /// The hash of the code directory (`cdhash`) as lower-case hex, when there is a signature.
    pub hash: Option<String>,
    /// The signature says the hardened runtime.
    pub hardened_runtime: bool,
    /// The system holds the running code valid (its dynamic status).
    pub valid: bool,
    /// The process runs under a debugger.
    pub debugged: bool,
    /// The entitlements of [`LETTING_CODE_IN`] it carries.
    pub letting_in: Vec<String>,
}

/// What a Mac says of a process. The Mac side is `code_signature_mac.rs`; the tests have a model.
pub trait System {
    /// The parent of `pid`, when it can be read.
    fn parent(&self, pid: i32) -> Option<i32>;
    /// `pid`'s link, when its signature and path can be read. `None` is a link that cannot be read, not an
    /// unsigned one.
    fn link(&self, pid: i32) -> Option<Link>;
}

/// One step of a chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hop {
    /// The process.
    pub pid: i32,
    /// What was read of it; `None`: not readable.
    pub link: Option<Link>,
}

/// The connecting process and its parents, nearest first, up to but not including `launchd`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    /// The processes, the connecting one first.
    pub hops: Vec<Hop>,
    /// The walk by parent ended at `launchd`: no parent was unreadable, none was missing, and the chain was not too
    /// long and did not loop. A process whose parent died is also a child of `launchd`: that hole stays.
    pub reaches_launchd: bool,
    /// Where and why the walk ended, in words, for a test or a hand check to print.
    pub ended: String,
}

impl Chain {
    /// The chain of `pid`.
    pub fn read(system: &dyn System, pid: i32) -> Self {
        let mut hops = Vec::new();
        let mut seen = BTreeSet::new();
        let mut at = pid;
        let (reaches_launchd, ended) = loop {
            if at <= 0 {
                break (false, format!("walk ended at pid {at}, which is not a process"));
            }
            if !seen.insert(at) {
                break (false, format!("walk looped: pid {at} seen twice"));
            }
            if hops.len() >= MAX_LINKS {
                break (false, format!("walk stopped at {MAX_LINKS} links, before pid {at}"));
            }
            if at == LAUNCHD {
                break if hops.is_empty() {
                    (false, "walk began at launchd itself".to_owned())
                } else {
                    (true, "walk reached launchd".to_owned())
                };
            }
            hops.push(Hop { pid: at, link: system.link(at) });
            match system.parent(at) {
                Some(parent) => at = parent,
                None => break (false, format!("parent of pid {at} not readable")),
            }
        };
        Self { hops, reaches_launchd, ended }
    }

    /// Who the program is, for the signing request: the link that names it, and what may be answered about it.
    ///
    /// The link is the connecting process, unless that is Apple's own: then the nearest link above that is not,
    /// since "Apple's own tools count only as a lower link of a chain whose upper link qualifies". A chain of
    /// Apple's own alone names the connecting process. Where a link cannot be read before one is found, the
    /// connecting process names the program, and only once. The person's own pick of another link needs the
    /// window, which is not built; this is the default it will start from.
    #[must_use]
    pub fn who(&self) -> Option<Who> {
        let first = self.hops.first()?.link.as_ref();
        let mut lower = Vec::new();
        let mut unreadable = false;
        let mut subject = None;
        for hop in &self.hops {
            match &hop.link {
                Some(link) if link.signing == Signing::Apple => lower.push(link.clone()),
                Some(link) => {
                    subject = Some(link);
                    break;
                }
                None => {
                    unreadable = true;
                    break;
                }
            }
        }
        let (link, lower) = match subject {
            Some(link) => (link, lower),
            // Apple's own alone, or a link that could not be read: the connecting process.
            None => (first?, Vec::new()),
        };
        let name = link.name()?;
        let reach = if unreadable {
            Reach::Once(Why::ChainNotRead)
        } else {
            match link.worth() {
                Err(why) => Reach::Once(why),
                Ok(()) if !self.reaches_launchd => Reach::Once(Why::ChainBroken),
                Ok(()) => Reach::Generally,
            }
        };
        Some(Who { name, reach, lower: lower.iter().filter_map(Link::name).collect() })
    }
}

/// The connecting process itself, and nothing above it: what a rule of `control.sock` rests on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Direct {
    /// The name (see [`Link::name`]).
    pub name: String,
    /// Whether its signature is worth being named by a rule ([`Link::worth`]); the chain of parents is not part
    /// of it, since nothing is decided by a process that started this one.
    pub worth: Result<(), Why>,
}

impl Chain {
    /// The connecting process by its own signature. `None` if it cannot be read or has nothing to name it by.
    #[must_use]
    pub fn connecting(&self) -> Option<Direct> {
        let link = self.hops.first()?.link.as_ref()?;
        Some(Direct { name: link.name()?, worth: link.worth() })
    }
}

impl Link {
    /// What a decision about this program is keyed to, and what is shown of it: for signed code its identity,
    /// for ad-hoc signed code its hash and path, and for what is signed by none that counts its path, as before.
    /// `None`: there is nothing to name it by.
    #[must_use]
    pub fn name(&self) -> Option<String> {
        match (&self.signing, self.identifier.as_deref()) {
            (Signing::DeveloperId { team }, Some(identifier)) => Some(format!("signed:{team}:{identifier}")),
            (Signing::Apple, Some(identifier)) => Some(format!("apple:{identifier}")),
            (Signing::AdHoc, _) => {
                let hash = self.hash.as_deref()?;
                Some(match &self.path {
                    Some(path) => format!("adhoc:{hash}:{path}"),
                    None => format!("adhoc:{hash}"),
                })
            }
            _ => self.path.clone(),
        }
    }

    /// Whether a decision that lasts may be made about this program (ADR `admit-generally-only-identified-code`):
    /// Developer ID code with the hardened runtime that nothing can load code into, or an ad-hoc signed build by its
    /// hash. The system must hold what runs valid. `Err`: why not.
    ///
    /// # Errors
    ///
    /// The [`Why`] of a signature that is not worth it.
    pub fn worth(&self) -> Result<(), Why> {
        match &self.signing {
            Signing::Unsigned => Err(Why::NotSigned),
            Signing::Other => Err(Why::OtherSigner),
            Signing::Apple => Err(Why::AppleTool),
            Signing::DeveloperId { .. } if !self.valid => Err(Why::NotValid),
            Signing::DeveloperId { .. } if !self.hardened_runtime => Err(Why::NoHardenedRuntime),
            Signing::DeveloperId { .. } if self.debugged || !self.letting_in.is_empty() => Err(Why::OpenToCode),
            Signing::DeveloperId { .. } => Ok(()),
            Signing::AdHoc if self.valid && self.hash.is_some() => Ok(()),
            Signing::AdHoc => Err(Why::NotValid),
        }
    }
}

/// Who a program is, for the policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    /// The name decisions about it are keyed to (see [`Link::name`]).
    pub name: String,
    /// What the person may answer.
    pub reach: Reach,
    /// The names of the links of Apple's own below it, nearest first: it was run through them.
    pub lower: Vec<String>,
}

/// What the person may answer about a program that is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// All four answers, "admit generally" among them.
    Generally,
    /// Only block, decline once and admit once.
    Once(Why),
}

/// Why a program may only be admitted once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// It has no signature: its path says nothing about what runs.
    NotSigned,
    /// Its signature is of a kind that names no program across builds (a development certificate, the App Store, a
    /// certificate of the person's own).
    OtherSigner,
    /// It is Apple's own tool, which names a tool and never who uses it.
    AppleTool,
    /// The system does not hold the running code valid.
    NotValid,
    /// Signed without the hardened runtime: another program of the person can load code into it.
    NoHardenedRuntime,
    /// A debugger or an entitlement lets code into it, so that the runtime protects nothing.
    OpenToCode,
    /// A link of the chain below the one that names it could not be read.
    ChainNotRead,
    /// The chain does not end at `launchd` unbroken.
    ChainBroken,
}

impl Why {
    /// For the person and the record.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::NotSigned => "it is not signed, so its path says nothing about what runs",
            Self::OtherSigner => "its signature is not a Developer ID's and not an ad-hoc one",
            Self::AppleTool => "it is a tool of Apple's and no program above it qualifies",
            Self::NotValid => "the system does not hold its signature valid",
            Self::NoHardenedRuntime => "it is signed without the hardened runtime",
            Self::OpenToCode => "a debugger or an entitlement lets other code into it",
            Self::ChainNotRead => "a link of its chain of parents could not be read",
            Self::ChainBroken => "its chain of parents is broken before the first process of the system",
        }
    }
}

/// The chain of process `pid` on this Mac, as pledge reads it. For the hand check of `mac/hand-test/identity-run.sh`.
#[cfg(target_os = "macos")]
#[must_use]
pub fn chain_of(pid: i32) -> Chain {
    Chain::read(&crate::code_signature_mac::Mac, pid)
}

/// The program of a peer when no signature is read: its path, which protects nothing (the development form; every
/// answer may be given). Also what a platform without code signatures does.
#[must_use]
pub fn by_path(path: Option<&str>) -> Option<Who> {
    path.map(|path| Who { name: path.to_owned(), reach: Reach::Generally, lower: Vec::new() })
}

/// Who the connecting process `pid` of a socket is, with `path` the program it runs, as the platform reads it: on
/// a Mac from its code signature and its chain of parents, elsewhere by path.
#[must_use]
pub fn who_is(pid: Option<i32>, path: Option<&str>) -> Option<Who> {
    #[cfg(target_os = "macos")]
    {
        let _ = path;
        let pid = pid.filter(|pid| *pid > 0)?;
        chain_of(pid).who()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        by_path(path)
    }
}

/// Who the connecting process `pid` is by its own signature, never by a process above it. On a Mac read from the
/// signature; elsewhere its path, which is worth nothing (the development form protects nothing).
#[must_use]
pub fn connecting_is(pid: Option<i32>, path: Option<&str>) -> Option<Direct> {
    #[cfg(target_os = "macos")]
    {
        let _ = path;
        let pid = pid.filter(|pid| *pid > 0)?;
        chain_of(pid).connecting()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        path.map(|path| Direct { name: path.to_owned(), worth: Err(Why::NotSigned) })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const TEAM: &str = "TEAMTEAM01";

    /// A model of a Mac's processes: who the parent is and what each is signed with.
    #[derive(Default)]
    struct Model {
        parents: BTreeMap<i32, i32>,
        links: BTreeMap<i32, Link>,
    }

    impl Model {
        fn with(mut self, pid: i32, parent: i32, link: Option<Link>) -> Self {
            self.parents.insert(pid, parent);
            if let Some(link) = link {
                self.links.insert(pid, Link { pid, ..link });
            }
            self
        }
    }

    impl System for Model {
        fn parent(&self, pid: i32) -> Option<i32> {
            self.parents.get(&pid).copied()
        }
        fn link(&self, pid: i32) -> Option<Link> {
            self.links.get(&pid).cloned()
        }
    }

    fn link(signing: Signing, identifier: Option<&str>, path: &str) -> Link {
        Link {
            pid: 0,
            path: Some(path.into()),
            identifier: identifier.map(Into::into),
            hash: identifier.map(|_| "aa11".into()),
            hardened_runtime: matches!(signing, Signing::DeveloperId { .. }),
            valid: !matches!(signing, Signing::Unsigned),
            debugged: false,
            letting_in: Vec::new(),
            signing,
        }
    }

    fn developer(identifier: &str, path: &str) -> Link {
        link(Signing::DeveloperId { team: TEAM.into() }, Some(identifier), path)
    }

    fn apple(identifier: &str) -> Link {
        link(Signing::Apple, Some(identifier), &format!("/usr/bin/{identifier}"))
    }

    fn who_of(model: &Model, pid: i32) -> Who {
        Chain::read(model, pid).who().expect("a program is named")
    }

    #[test]
    fn a_developer_id_program_with_the_hardened_runtime_is_named_by_team_and_identifier_and_may_be_admitted_generally()
    {
        let model = Model::default().with(10, LAUNCHD, Some(developer("de.example.preserve", "/Applications/p")));
        assert_eq!(
            who_of(&model, 10),
            Who { name: format!("signed:{TEAM}:de.example.preserve"), reach: Reach::Generally, lower: vec![] }
        );
    }

    #[test]
    fn the_same_program_moved_or_updated_keeps_its_name_and_another_identifier_of_the_team_does_not() {
        let at = |path: &str, id: &str| who_of(&Model::default().with(10, LAUNCHD, Some(developer(id, path))), 10).name;
        assert_eq!(at("/a", "de.example.preserve"), at("/b/elsewhere", "de.example.preserve"));
        assert_ne!(at("/a", "de.example.preserve"), at("/a", "de.example.preserve.other"));
    }

    #[test]
    fn a_developer_id_program_that_code_can_enter_is_asked_about_each_time() {
        let mut cases = Vec::new();
        let mut plain = developer("de.example.p", "/p");
        plain.hardened_runtime = false;
        cases.push((plain, Why::NoHardenedRuntime));
        let mut debugged = developer("de.example.p", "/p");
        debugged.debugged = true;
        cases.push((debugged, Why::OpenToCode));
        for entitlement in LETTING_CODE_IN {
            let mut letting = developer("de.example.p", "/p");
            letting.letting_in = vec![entitlement.into()];
            cases.push((letting, Why::OpenToCode));
        }
        let mut invalid = developer("de.example.p", "/p");
        invalid.valid = false;
        cases.push((invalid, Why::NotValid));
        for (link, why) in cases {
            let model = Model::default().with(10, LAUNCHD, Some(link));
            assert_eq!(who_of(&model, 10).reach, Reach::Once(why), "{why:?}");
        }
    }

    #[test]
    fn an_ad_hoc_build_is_named_by_its_hash_and_path_and_is_admitted_generally_until_the_binary_changes() {
        let adhoc = link(Signing::AdHoc, Some("a.out"), "/Users/p/bin/tool");
        let model = Model::default().with(10, LAUNCHD, Some(adhoc.clone()));
        assert_eq!(
            who_of(&model, 10),
            Who { name: "adhoc:aa11:/Users/p/bin/tool".into(), reach: Reach::Generally, lower: vec![] }
        );
        let rebuilt = Link { hash: Some("bb22".into()), ..adhoc };
        let other = Model::default().with(10, LAUNCHD, Some(rebuilt));
        assert_ne!(who_of(&model, 10).name, who_of(&other, 10).name, "a changed binary is another program");
    }

    #[test]
    fn what_is_unsigned_or_signed_by_none_that_counts_is_named_by_path_and_admitted_once_only() {
        for (signing, why) in [(Signing::Unsigned, Why::NotSigned), (Signing::Other, Why::OtherSigner)] {
            let model = Model::default().with(10, LAUNCHD, Some(link(signing, None, "/opt/homebrew/bin/tool")));
            assert_eq!(
                who_of(&model, 10),
                Who { name: "/opt/homebrew/bin/tool".into(), reach: Reach::Once(why), lower: vec![] }
            );
        }
    }

    #[test]
    fn apples_tool_run_by_a_qualifying_program_is_named_for_that_program_and_the_tool_is_a_lower_link() {
        // ssh (Apple) started by preserve, started by launchd.
        let model = Model::default().with(30, 20, Some(apple("ssh"))).with(
            20,
            LAUNCHD,
            Some(developer("de.example.preserve", "/p")),
        );
        assert_eq!(
            who_of(&model, 30),
            Who {
                name: format!("signed:{TEAM}:de.example.preserve"),
                reach: Reach::Generally,
                lower: vec!["apple:ssh".into()],
            }
        );
    }

    #[test]
    fn apples_tool_under_a_program_that_does_not_qualify_is_asked_about_each_time_under_the_upper_one() {
        let model = Model::default().with(30, 20, Some(apple("ssh"))).with(
            20,
            LAUNCHD,
            Some(link(Signing::Unsigned, None, "/tmp/wrapper")),
        );
        let who = who_of(&model, 30);
        assert_eq!((who.name.as_str(), who.reach), ("/tmp/wrapper", Reach::Once(Why::NotSigned)));
    }

    #[test]
    fn a_chain_of_apples_own_alone_names_the_connecting_tool_and_admits_it_once_only() {
        let model = Model::default().with(40, 30, Some(apple("ssh"))).with(30, 20, Some(apple("zsh"))).with(
            20,
            LAUNCHD,
            Some(apple("Terminal")),
        );
        let who = who_of(&model, 40);
        assert_eq!((who.name.as_str(), who.reach), ("apple:ssh", Reach::Once(Why::AppleTool)));
    }

    #[test]
    fn a_chain_that_does_not_end_at_launchd_unbroken_allows_the_once_answers_only() {
        let up = developer("de.example.preserve", "/p");
        // The parent cannot be read.
        let cut = Model { parents: BTreeMap::new(), links: BTreeMap::from([(10, Link { pid: 10, ..up.clone() })]) };
        let chain = Chain::read(&cut, 10);
        assert!(!chain.reaches_launchd);
        assert_eq!(chain.who().map(|who| who.reach), Some(Reach::Once(Why::ChainBroken)));
        // A loop of parents.
        let looped = Model::default().with(10, 11, Some(up.clone())).with(11, 10, Some(up.clone()));
        assert!(!Chain::read(&looped, 10).reaches_launchd);
        // A chain too long.
        let mut long = Model::default();
        for pid in 100..100 + i32::try_from(MAX_LINKS).unwrap() + 2 {
            long = long.with(pid, pid + 1, Some(up.clone()));
        }
        let chain = Chain::read(&long, 100);
        assert_eq!((chain.hops.len(), chain.reaches_launchd), (MAX_LINKS, false));
        // A process without a parent id.
        assert!(!Chain::read(&Model::default().with(10, 0, Some(up)), 10).reaches_launchd);
    }

    #[test]
    fn a_link_below_the_one_that_names_the_program_that_cannot_be_read_allows_the_once_answers_only() {
        // The connecting process cannot be read, its parent could: the parent does not name what connected.
        let model = Model::default().with(30, 20, None).with(20, LAUNCHD, Some(developer("de.example.preserve", "/p")));
        assert_eq!(Chain::read(&model, 30).who(), None, "nothing to name the connecting process by");
        // The connecting one reads and is Apple's; the next cannot: the connecting tool names it, once.
        let model = Model::default().with(30, 20, Some(apple("ssh"))).with(20, LAUNCHD, None);
        let who = who_of(&model, 30);
        assert_eq!((who.name.as_str(), who.reach), ("apple:ssh", Reach::Once(Why::ChainNotRead)));
    }

    #[test]
    fn a_link_above_the_one_that_names_the_program_need_not_be_readable_but_must_be_in_the_walk() {
        // login, as root, may not read: it is above the program that qualifies and is no hole of the name.
        let model = Model::default()
            .with(30, 20, Some(developer("de.example.preserve", "/p")))
            .with(20, 10, None)
            .with(10, LAUNCHD, Some(apple("Terminal")));
        assert_eq!(who_of(&model, 30).reach, Reach::Generally);
    }

    #[test]
    fn launchd_itself_and_a_missing_process_are_no_chain() {
        let model = Model::default().with(LAUNCHD, 0, Some(apple("launchd")));
        assert_eq!(Chain::read(&model, LAUNCHD).who(), None);
        assert_eq!(Chain::read(&model, 77).who(), None);
        assert_eq!(Chain::read(&model, 0).who(), None);
        assert_eq!(Chain::read(&model, -1).who(), None);
    }

    #[test]
    fn a_name_is_what_a_decision_is_keyed_to_so_no_two_kinds_share_one() {
        let names = [
            developer("x", "/p").name(),
            apple("x").name(),
            link(Signing::AdHoc, Some("x"), "/p").name(),
            link(Signing::Unsigned, None, "/p").name(),
        ];
        let distinct: BTreeSet<_> = names.iter().collect();
        assert_eq!(distinct.len(), names.len(), "{names:?}");
        // An ad-hoc signature without a hash names nothing.
        let mut no_hash = link(Signing::AdHoc, Some("x"), "/p");
        no_hash.hash = None;
        assert_eq!(no_hash.name(), None);
        assert_eq!(no_hash.worth(), Err(Why::NotValid));
    }

    #[test]
    fn the_words_the_hand_script_looks_for_are_the_words_pledge_says() {
        // mac/hand-test/identity-run.sh compares the example's lines with these.
        assert_eq!(Why::NoHardenedRuntime.words(), "it is signed without the hardened runtime");
        assert_eq!(Why::OpenToCode.words(), "a debugger or an entitlement lets other code into it");
        assert!(Why::AppleTool.words().starts_with("it is a tool of Apple's"));
        assert_eq!(LETTING_CODE_IN[0], "com.apple.security.get-task-allow");
    }

    #[test]
    fn without_code_signatures_a_program_is_its_path_and_every_answer_is_open() {
        let who = by_path(Some("/usr/bin/git")).expect("named");
        assert_eq!((who.name.as_str(), who.reach), ("/usr/bin/git", Reach::Generally));
        assert_eq!(by_path(None), None);
    }

    #[test]
    fn a_rule_rests_on_the_connecting_process_alone_never_on_one_that_started_it() {
        // Preserve's app runs Apple's `nc`, which connects: the program is Apple's tool, though `who` names the app.
        let model = Model::default()
            .with(10, LAUNCHD, Some(developer("de.example.preserve.app", "/Applications/p")))
            .with(11, 10, Some(apple("nc")));
        let chain = Chain::read(&model, 11);
        assert_eq!(chain.who().expect("named").name, format!("signed:{TEAM}:de.example.preserve.app"));
        let direct = chain.connecting().expect("read");
        assert_eq!(direct.name, "apple:nc");
        assert_eq!(direct.worth, Err(Why::AppleTool));
        // A hardened Developer ID program connecting itself is worth a rule, whatever its chain.
        let own = Chain::read(&Model::default().with(10, 77, Some(developer("de.example.p", "/p"))), 10);
        assert!(!own.reaches_launchd);
        assert_eq!(own.connecting().expect("read").worth, Ok(()));
        // A process that cannot be read names nothing.
        assert_eq!(Chain::read(&Model::default().with(10, LAUNCHD, None), 10).connecting(), None);
    }
}
