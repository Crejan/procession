//! Where a system's targets come from. On a Mac preserve has one target, `site` (the records
//! `on-a-mac-preserve-backs-up-only-to-the-sites-target` and `a-mac-gets-its-backup-target-from-the-site-bundle`):
//! its values are pledge's answer to `backup.target`, asked just before each use of the repository and kept
//! nowhere; nothing of it comes from a configuration. Elsewhere a target is a `[[target]]` of the configuration.
//!
//! preserve's own, at fixed places in its state directory (the home is the user database's, not `HOME`): the
//! repository password, made once ([`Site::make_password`]), and the `known_hosts` that holds the answer's host key,
//! written anew before each use for the `ssh` that reads it.
//!
//! The login's key is pledge's. preserve names no identity file: its `ssh` takes what the agent offers, which is
//! pledge's to decide. The agent of a release's preserve is a socket of its own for each `ssh`, relayed to pledge's
//! bound key service (`p_reserve_core::relay`; [`Login`]).
//!
//! Who answers (record `preserve-asks-pledge-for-its-target-over-xpc`): a preserve that a team signed asks only
//! pledge's Mach service [`SERVICE`], with that team's requirement on pledge set on the connection ([`TargetService`]);
//! no socket path, file or environment takes part. A build from the checkout that no team signed has no requirement
//! to set: it asks on pledge's `control.sock`, where nothing proves that pledge answers, and says so at each question.
//!
//! No result of a call gives a release's preserve that development form (record
//! `a-release-build-never-takes-the-development-form`): whether this is a release's is built in
//! ([`BUILT_AS_RELEASE`]), and where such a one's own signature does not read as a release's, or where the signature
//! of any build could not be read, nobody is asked and no socket of pledge's is named ([`Form::Stopped`]).

// A build for another system than a Mac constructs none of the site's side; the tests give it as a parameter.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p_ermit::xpc::{End, Event, Handler, OwnTeam};
use p_reserve_core::platform::server_reachable;
use p_reserve_core::relay::{self, Relay};
use p_reserve_core::{Cause, Outcome};
use serde_json::Value;

use crate::config::{Keeping, RetentionConfig, TargetConfig, read_secret};
use crate::health::{EXIT_FAILED, EXIT_USAGE};
use crate::repo::{Failure, plain};

/// The one target of a Mac.
pub(crate) const NAME: &str = "site";
const PASSWORD_FILE: &str = "repository-password";
const KNOWN_HOSTS: &str = "known_hosts";
/// The random bytes of a repository password.
const PASSWORD_BYTES: usize = 32;
/// The longest answer of pledge that is read.
const ANSWER_BYTES: u64 = 64 * 1024;
/// How long pledge may take.
const ANSWER_DEADLINE: Duration = Duration::from_secs(10);
/// pledge's Mach service for the backup target.
pub(crate) const SERVICE: &str = "de.c-it-work.procession.pledge.target";
/// The one question, as a line of `control.sock` holds it and as a message of [`SERVICE`] does.
const COMMAND: &str = r#"{"schema_version":1,"type":"command","ref":"1","name":"backup.target","args":{}}"#;

/// Whether `ci/package/package.sh` built this preserve as a Mac release's (`build.rs`: `PRESERVE_PACKAGE_RELEASE`). A
/// build from the checkout is none.
const BUILT_AS_RELEASE: bool = !env!("PACKAGE_RELEASE").is_empty();

/// What preserve uses of pledge's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) user: String,
    /// The repository's path in the account.
    pub(crate) path: String,
    /// The server's host key, one key line.
    pub(crate) host_key: String,
    /// The site's limits for the last backup; `None` where the answer's two numbers are not usable. Opening the
    /// repository does not depend on them.
    pub(crate) limits: Option<Limits>,
    /// What the site keeps, where the answer has it.
    pub(crate) retention: SiteRetention,
}

/// What the answer says of the site's retention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SiteRetention {
    /// The site sets none: the file's, or a Mac's default, applies.
    Absent,
    /// The site sets it, and it binds.
    Binds(RetentionConfig),
    /// The answer has a retention that cannot be used. It is not read as an absent one: the site set something.
    Unusable,
}

impl SiteRetention {
    fn of(data: &Value) -> SiteRetention {
        let Some(member) = data.get("retention") else { return SiteRetention::Absent };
        let usable = serde_json::from_value::<RetentionConfig>(member.clone()).ok().filter(RetentionConfig::sound);
        usable.map_or(SiteRetention::Unusable, SiteRetention::Binds)
    }
}

/// The site's two limits for the age of the last backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(crate) fresh_within: Duration,
    pub(crate) stale_after: Duration,
}

/// The most hours a limit may be, as pledge bounds it: a year.
const MAX_HOURS: u64 = 8760;

impl Limits {
    pub(crate) fn of_hours(fresh_within: u64, stale_after: u64) -> Option<Limits> {
        let hours = |n: u64| Duration::from_secs(n * 3600);
        (1..=MAX_HOURS).contains(&fresh_within).then_some(())?;
        (fresh_within < stale_after && stale_after <= MAX_HOURS)
            .then(|| Limits { fresh_within: hours(fresh_within), stale_after: hours(stale_after) })
    }
}

impl Answer {
    /// Whether each value can only be what it is called: none is an option of `ssh`, none adds a word, a pattern or a
    /// line to the `known_hosts`.
    fn usable(&self) -> bool {
        let word = |text: &str, also: &[u8]| {
            (1..=253).contains(&text.len())
                && !text.starts_with(['-', '.'])
                && text.bytes().all(|b| b.is_ascii_alphanumeric() || also.contains(&b))
        };
        let key = self.host_key.split_once(' ').is_some_and(|(kind, blob)| {
            matches!(kind, "ssh-ed25519" | "ecdsa-sha2-nistp256")
                && !blob.is_empty()
                && blob.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
        });
        let path = self.path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
            && !self.path.chars().any(char::is_control);
        word(&self.host, b".-") && self.port != 0 && word(&self.user, b"._-") && path && key
    }

    /// The line that pins the host key, as `ssh` looks it up.
    fn known_hosts(&self) -> String {
        if self.port == 22 {
            format!("{} {}\n", self.host, self.host_key)
        } else {
            format!("[{}]:{} {}\n", self.host, self.port, self.host_key)
        }
    }
}

/// Why there is no answer to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Without {
    /// pledge keeps no target from the site.
    NoBackup,
    /// pledge cannot give what it keeps, or gave what cannot be used.
    Unavailable,
    /// pledge said no to the command.
    Refused,
    /// pledge closed the connection without an answer: it does not admit this program.
    NotAdmitted,
    /// What answered under pledge's name is not pledge.
    NotPledge,
    /// Nothing answered as pledge does.
    Unreachable,
    /// Nobody was asked: preserve's own signature does not give it a form.
    OwnSignature,
}

impl Without {
    pub(crate) fn cause(self) -> Cause {
        match self {
            Without::NoBackup => Cause::NoBackup,
            Without::Unavailable => Cause::Unavailable,
            Without::Refused | Without::NotAdmitted => Cause::Refused,
            Without::NotPledge | Without::Unreachable => Cause::PledgeUnreachable,
            Without::OwnSignature => Cause::OwnSignature,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Without::NoBackup => "pledge keeps no backup target from the site",
            Without::Unavailable => "pledge gave no target that can be used; its own terminal or log says why",
            Without::Refused => "pledge does not give its backup target to this program",
            Without::NotAdmitted => "pledge closed the connection: it does not admit this program",
            Without::NotPledge => "what answered as pledge does not satisfy preserve's requirement on pledge",
            Without::Unreachable => {
                "pledge does not answer: it is not running, or it is no release's pledge that its launch agent started"
            }
            Without::OwnSignature => {
                "preserve's own code signature does not read as a release's or could not be read, so pledge is not asked"
            }
        }
    }

    /// The end of a verb that needed the answer: `failed`, with pledge's code as the cause.
    fn failure(self) -> Failure {
        let cause = self.cause();
        Failure { outcome: Outcome::Failed, detail: format!("{}: {}", cause.name(), self.words()), cause: Some(cause) }
    }
}

/// Whoever answers `backup.target`.
pub(crate) trait Pledge: Send + Sync {
    fn backup_target(&self) -> Result<Answer, Without>;
}

/// pledge's `control.sock`: one command, one line of reply.
pub(crate) struct ControlSocket(pub(crate) PathBuf);

impl Pledge for ControlSocket {
    fn backup_target(&self) -> Result<Answer, Without> {
        self.ask(ANSWER_DEADLINE)
    }
}

impl ControlSocket {
    /// The question, with `patience` for each write and read.
    fn ask(&self, patience: Duration) -> Result<Answer, Without> {
        let mut stream = UnixStream::connect(&self.0).map_err(|_| Without::Unreachable)?;
        let gone = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset => Without::NotAdmitted,
            _ => Without::Unreachable,
        };
        stream.set_read_timeout(Some(patience)).map_err(gone)?;
        stream.set_write_timeout(Some(patience)).map_err(gone)?;
        stream.write_all(format!("{COMMAND}\n").as_bytes()).map_err(gone)?;
        let mut line = Vec::new();
        BufReader::new(stream.take(ANSWER_BYTES)).read_until(b'\n', &mut line).map_err(gone)?;
        if line.is_empty() {
            return Err(Without::NotAdmitted);
        }
        if line.pop() != Some(b'\n') {
            return Err(Without::Unreachable);
        }
        read_reply(&line)
    }
}

/// pledge's Mach service for the target: one connection for one question, with the requirement on pledge set before
/// anything is sent, so that XPC delivers no answer of another program.
struct TargetService {
    /// `None` for a team that is none: then nobody is asked.
    requirement: Option<String>,
    system: Arc<dyn relay::System>,
}

impl Pledge for TargetService {
    fn backup_target(&self) -> Result<Answer, Without> {
        let requirement = self.requirement.as_deref().ok_or(Without::Unreachable)?;
        let (events, event) = mpsc::channel::<Result<Vec<u8>, End>>();
        let handler: Handler = Box::new(move |event| {
            let _ = events.send(match event {
                Event::Data(bytes) => Ok(bytes.to_vec()),
                Event::End(end) => Err(end),
            });
            // The first event is the answer: nothing more is wanted.
            true
        });
        let pledge = self.system.connect(SERVICE, requirement, handler).map_err(|why| {
            self.system.log(&format!("preserve: no connection to pledge's target service: {why}"));
            Without::Unreachable
        })?;
        pledge.send(COMMAND.as_bytes());
        let first = event.recv_timeout(ANSWER_DEADLINE);
        pledge.cancel();
        match first {
            Ok(Ok(reply)) if reply.len() as u64 <= ANSWER_BYTES => read_reply(&reply),
            Ok(Err(End::Requirement)) => Err(Without::NotPledge),
            Ok(Err(End::Interrupted)) => Err(Without::NotAdmitted),
            _ => Err(Without::Unreachable),
        }
    }
}

/// `control.sock` for a preserve that no team signed, which says at each question what that is worth.
struct Unsigned {
    socket: ControlSocket,
    system: Arc<dyn relay::System>,
}

impl Pledge for Unsigned {
    fn backup_target(&self) -> Result<Answer, Without> {
        self.system.log(
            "preserve: no team signed this preserve: it asks for the backup target on pledge's control.sock, where \
             nothing proves that pledge answers",
        );
        self.socket.backup_target()
    }
}

/// How a Mac's preserve reaches pledge, by its build and what its own signature reads as.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Form {
    /// A team signed it: pledge's Mach services, with that team's requirement on pledge.
    Team(String),
    /// A build from the checkout that no team signed: pledge's two sockets.
    Development,
    /// Neither: nobody is asked. The words say why.
    Stopped(String),
}

/// The form of a preserve that was built as a release's (`release`) or not, and whose signature reads as `own`. Only a
/// build from the checkout whose signature was read and names no team takes the development form.
fn form(release: bool, own: OwnTeam) -> Form {
    match own {
        OwnTeam::Team(team) if p_ermit::xpc::is_team(&team) => Form::Team(team),
        OwnTeam::Team(_) => Form::Stopped("the team its own signature names is no team identifier".to_owned()),
        OwnTeam::NoTeam if !release => Form::Development,
        OwnTeam::NoTeam => {
            Form::Stopped("it was built as a release's preserve and its own signature names no team".to_owned())
        }
        OwnTeam::NotRead(why) => Form::Stopped(format!("its own signature could not be read: {why}")),
    }
}

/// Nobody: a preserve without a form asks nothing, and says why at each question.
struct Nobody {
    why: String,
    system: Arc<dyn relay::System>,
}

impl Pledge for Nobody {
    fn backup_target(&self) -> Result<Answer, Without> {
        self.system.log(&format!("preserve: pledge is not asked for the backup target: {}", self.why));
        Err(Without::OwnSignature)
    }
}

/// Whom a Mac's preserve asks for its target.
fn answerer(form: &Form, sockets: &Path, system: Arc<dyn relay::System>) -> Box<dyn Pledge> {
    match form {
        Form::Team(team) => Box::new(TargetService { requirement: relay::requirement_on_pledge(team), system }),
        Form::Development => Box::new(Unsigned { socket: ControlSocket(sockets.join("control.sock")), system }),
        Form::Stopped(why) => Box::new(Nobody { why: why.clone(), system }),
    }
}

fn read_reply(line: &[u8]) -> Result<Answer, Without> {
    let reply = p_ermit::json::parse_slice(line).map_err(|_| Without::Unreachable)?;
    if reply["schema_version"] != 1 || reply["type"] != "reply" || reply["ref"] != "1" {
        return Err(Without::Unreachable);
    }
    match reply["result"].as_str() {
        Some("ok") => {}
        Some("error") => {
            return Err(match reply["error"].as_str() {
                Some("no-backup") => Without::NoBackup,
                Some("unavailable") => Without::Unavailable,
                // a pledge that does not know the command gives its target to nobody
                Some("refused" | "unknown-command") => Without::Refused,
                _ => Without::Unreachable,
            });
        }
        _ => return Err(Without::Unreachable),
    }
    let data = &reply["data"];
    let text = |name: &str| data[name].as_str().map(str::to_owned).ok_or(Without::Unavailable);
    Ok(Answer {
        host: text("host")?,
        port: data["port"].as_u64().and_then(|port: u64| u16::try_from(port).ok()).ok_or(Without::Unavailable)?,
        user: text("user")?,
        path: text("path")?,
        host_key: data.get("host_key").and_then(Value::as_str).ok_or(Without::Unavailable)?.to_owned(),
        limits: data["fresh_within_hours"]
            .as_u64()
            .zip(data["stale_after_hours"].as_u64())
            .and_then(|(fresh, stale)| Limits::of_hours(fresh, stale)),
        retention: SiteRetention::of(data),
    })
}

/// A Mac's side: who answers, and preserve's own places.
pub(crate) struct Site {
    pub(crate) pledge: Box<dyn Pledge>,
    /// preserve's state directory; `None` where the user database names no home.
    pub(crate) state: Option<PathBuf>,
    /// The home of the running user by the user database; `None` where it names none. It is where the source `home`
    /// is and where pledge's default state directory lies.
    pub(crate) home: Option<PathBuf>,
    /// How `ssh` reaches the login's key; `None` where this preserve has no way to it, and then no link is made.
    pub(crate) login: Option<Login>,
}

/// How `ssh` reaches the login's key, which is pledge's.
#[derive(Debug, Clone)]
#[cfg_attr(not(feature = "engine-rustic"), allow(dead_code))]
pub(crate) enum Login {
    /// An SSH agent's socket: pledge's `agent.sock`.
    Agent(PathBuf),
    /// For each `ssh` a socket of preserve's own, relayed to pledge's bound key service.
    Relay(Arc<Relay>),
}

/// How a Mac's preserve logs in. One that a team signed sets that team's requirement on pledge and goes through its
/// relay, never `agent.sock`, where a release's pledge does not offer the bound key. A build from the checkout that no
/// team signed has no requirement to set, and takes `agent.sock`, where a pledge that is no release's offers it. One
/// that has no form logs in nowhere.
fn login(form: &Form, temporary: &Path, sockets: &Path, system: Arc<dyn relay::System>) -> Option<Login> {
    match form {
        Form::Team(team) => Relay::new(team, temporary, system).map(|relay| Login::Relay(Arc::new(relay))),
        Form::Development => Some(Login::Agent(sockets.join("agent.sock"))),
        Form::Stopped(_) => None,
    }
}

/// preserve's side of pledge for a build (`release`) whose signature reads as `own`, with the user's temporary
/// directory `temporary` and its state in `state`.
fn site_of(
    release: bool,
    own: OwnTeam,
    temporary: Option<PathBuf>,
    state: Option<PathBuf>,
    home: Option<PathBuf>,
    system: Arc<dyn relay::System>,
) -> Site {
    // Without a temporary directory nothing is found there and no socket can be made: both are said where they are used.
    let sockets = temporary.as_ref().map_or_else(PathBuf::new, |dir| dir.join("pledge"));
    let form = form(release, own);
    Site {
        login: login(&form, &temporary.unwrap_or_default(), &sockets, Arc::clone(&system)),
        pledge: answerer(&form, &sockets, system),
        state,
        home,
    }
}

/// The site's target for one use of its repository: where it is and how to log in.
#[derive(Debug, Clone)]
#[cfg_attr(not(feature = "engine-rustic"), allow(dead_code))]
pub(crate) struct Link {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) user: String,
    pub(crate) path: String,
    pub(crate) known_hosts: PathBuf,
    pub(crate) login: Login,
}

/// A target as it can be opened. Only [`Targets::locate`] makes one, so that no repository is opened without it.
#[cfg_attr(not(feature = "engine-rustic"), allow(dead_code))]
pub(crate) enum Located<'a> {
    Configured(&'a TargetConfig),
    Site(Link),
}

/// Why `target.from-site` did not end.
#[derive(Debug)]
pub(crate) enum NotTaken {
    Without(Without),
    /// preserve could not keep its password; the words are for a log.
    Own(String),
}

static TEMPORARY: AtomicU64 = AtomicU64::new(0);

/// Where pledge's state lies in a home, as its default is.
const PLEDGE_STATE: &str = "Library/Application Support/pledge";

impl Site {
    /// What no backup of a Mac stores, whatever any file says: preserve's state directory, which holds the repository
    /// password (the person alone holds it, and a copy in every snapshot would be one), and pledge's default state
    /// directory, which holds the VPN key in the clear (a copy would outlive its revocation and restores to no use).
    /// Both are named by the user database's home, as the state directory is, never by `HOME`.
    pub(crate) fn always_left_out(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = self.state.iter().cloned().collect();
        if let Some(home) = &self.home {
            paths.push(home.join(PLEDGE_STATE));
            paths.push(home.join("Library/Application Support/p-reserve"));
        }
        paths
    }

    /// The person's own list of what a backup leaves out, `~/.backup_excludes` by the user database's home: one list for
    /// every source of the Mac. `None` where the user database names no home.
    pub(crate) fn excludes_file(&self) -> Option<PathBuf> {
        self.home.as_ref().map(|home| home.join(p_reserve_core::leave_out::FILE_NAME))
    }

    pub(crate) fn password_file(&self) -> PathBuf {
        self.state.as_ref().map_or_else(PathBuf::new, |state| state.join(PASSWORD_FILE))
    }

    pub(crate) fn answer(&self) -> Result<Answer, Without> {
        let answer = self.pledge.backup_target()?;
        if answer.usable() { Ok(answer) } else { Err(Without::Unavailable) }
    }

    /// The state directory, made where it is not there: this user's and nobody else's.
    fn prepared(&self) -> Result<&Path, String> {
        let state = self.state.as_deref().ok_or("the user database names no home for this user")?;
        crate::serve::prepare_dir(state)?;
        Ok(state)
    }

    /// A new file of mode 0600 beside `name` in `state` that holds `bytes`, on the disk.
    fn temporary(state: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
        let number = TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let path = state.join(format!(".{name}.{}.{number}", std::process::id()));
        let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        let written = file
            .set_permissions(fs::Permissions::from_mode(0o600))
            .and_then(|()| file.write_all(bytes))
            .and_then(|()| file.sync_all());
        if let Err(e) = written {
            let _ = fs::remove_file(&path);
            return Err(e);
        }
        Ok(path)
    }

    /// Ask pledge now, and pin the answer's host key.
    pub(crate) fn link(&self) -> Result<Link, Failure> {
        let answer = self.answer().map_err(Without::failure)?;
        // Nothing is made on a machine that was not set up.
        if fs::symlink_metadata(self.password_file()).is_err() {
            return Err(plain(
                "the site's target has no repository password on this machine yet: `preserve target-from-site` makes it",
            ));
        }
        let state = self.prepared().map_err(plain)?;
        let known_hosts = state.join(KNOWN_HOSTS);
        Self::temporary(state, KNOWN_HOSTS, answer.known_hosts().as_bytes())
            .and_then(|new| fs::rename(new, &known_hosts))
            .map_err(|e| plain(format!("cannot write {}: {e}", known_hosts.display())))?;
        let Answer { host, port, user, path, .. } = answer;
        // A preserve without a way to the key has no link, whatever answered.
        let login = self.login.clone().ok_or_else(|| Without::OwnSignature.failure())?;
        if cfg!(target_os = "macos") && matches!(login, Login::Agent(_)) {
            eprintln!(
                "preserve: no team signed this preserve: it logs in through pledge's agent.sock, where a release's \
                 pledge does not offer preserve's key"
            );
        }
        Ok(Link { host, port, user, path, known_hosts, login })
    }

    /// `target.from-site`: where pledge keeps a target, make the repository password if there is none.
    /// `Some` is the password just made, to be shown this once; `None` that one was there already.
    pub(crate) fn take_from_site(&self) -> Result<Option<String>, NotTaken> {
        self.answer().map_err(NotTaken::Without)?;
        self.make_password().map_err(NotTaken::Own)
    }

    /// Setup step 6 of the backup target record. A password that is there is never replaced: what the repository was
    /// made with would be lost with it.
    fn make_password(&self) -> Result<Option<String>, String> {
        let state = self.prepared()?;
        let path = self.password_file();
        let cannot = |e: std::io::Error| format!("cannot keep the repository password in {}: {e}", path.display());
        let there = || read_secret(&path).map(|_| None).map_err(|e| e.to_string());
        if fs::symlink_metadata(&path).is_ok() {
            return there();
        }
        let mut random = [0_u8; PASSWORD_BYTES];
        fs::File::open("/dev/urandom").and_then(|mut source| source.read_exact(&mut random)).map_err(cannot)?;
        let password = URL_SAFE_NO_PAD.encode(random);
        let new = Self::temporary(state, PASSWORD_FILE, format!("{password}\n").as_bytes()).map_err(cannot)?;
        // A link, not a rename: it never takes the place of a password another program of this one made meanwhile.
        let linked = fs::hard_link(&new, &path);
        let _ = fs::remove_file(&new);
        match linked {
            Ok(()) => {
                fs::File::open(state).and_then(|dir| dir.sync_all()).map_err(cannot)?;
                Ok(Some(password))
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => there(),
            Err(e) => Err(cannot(e)),
        }
    }
}

/// Where this system's targets come from.
#[derive(Clone, Default)]
pub(crate) enum Targets {
    /// The `[[target]]` of the configuration.
    #[default]
    Configured,
    /// The site's one target, on a Mac.
    Site(Arc<Site>),
}

// For the configuration's comparisons: which of the two it is.
impl PartialEq for Targets {
    fn eq(&self, other: &Targets) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

impl Eq for Targets {}

impl std::fmt::Debug for Targets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Targets::Configured => "Configured",
            Targets::Site(_) => "Site",
        })
    }
}

impl Targets {
    pub(crate) fn of_this_system() -> Targets {
        #[cfg(target_os = "macos")]
        return Targets::Site(Arc::new(mac::site()));
        #[cfg(not(target_os = "macos"))]
        Targets::Configured
    }

    /// `target` as it can be opened now; for the site's, pledge is asked.
    pub(crate) fn locate<'a>(&self, target: &'a TargetConfig) -> Result<Located<'a>, Failure> {
        match self {
            Targets::Configured => Ok(Located::Configured(target)),
            Targets::Site(site) => site.link().map(Located::Site),
        }
    }

    /// The site's limits as pledge states them now: `None` where limits are the configuration's, and `Some(None)`
    /// where the site states them and no answer gives them.
    pub(crate) fn limits(&self) -> Option<Option<Limits>> {
        match self {
            Targets::Configured => None,
            Targets::Site(site) => Some(site.answer().ok().and_then(|answer| answer.limits)),
        }
    }

    /// What a prune of `target` keeps: the site's, where pledge's answer sets one, which binds; else the target's own.
    /// `None` where neither has one.
    ///
    /// # Errors
    ///
    /// [`Failure`] where the site's target is asked and pledge gives no answer that can be used, or one whose retention
    /// cannot be: the site's word is not known, and the file's is not put in its place.
    pub(crate) fn retention_of(&self, target: &TargetConfig) -> Result<Option<Keeping>, Failure> {
        let own = || target.retention.map(|retention| Keeping { retention, by_site: false });
        match self {
            Targets::Configured => Ok(own()),
            Targets::Site(site) => match site.answer().map_err(Without::failure)?.retention {
                SiteRetention::Binds(retention) => Ok(Some(Keeping { retention, by_site: true })),
                SiteRetention::Absent => Ok(own()),
                SiteRetention::Unusable => Err(plain("the site's retention in pledge's answer cannot be used")),
            },
        }
    }

    /// Whether `target`'s server or directory answers; `None` where it cannot be told, which for the site's target is
    /// also where pledge gives no answer.
    pub(crate) fn reachable(&self, target: &TargetConfig) -> Option<bool> {
        match self {
            Targets::Configured => target.reachable(),
            Targets::Site(site) => {
                let answer = site.answer().ok()?;
                server_reachable(&answer.host, answer.port)
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::sync::Arc;

    use p_reserve_core::relay::LibXpc;

    use super::Site;

    /// The user's temporary directory as the system gives it, which is what `launchd` puts into `TMPDIR` and so where
    /// `pledge serve` makes its sockets.
    fn temporary_directory() -> Option<PathBuf> {
        let mut buffer = [0_u8; 1024];
        // SAFETY: `buffer` is writable for the length given.
        let length = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buffer.as_mut_ptr().cast(), buffer.len()) };
        if length == 0 || length > buffer.len() {
            return None;
        }
        let text = CStr::from_bytes_until_nul(&buffer).ok()?;
        Some(PathBuf::from(OsStr::from_bytes(text.to_bytes())))
    }

    pub(super) fn site() -> Site {
        let state = super::state_of_this_system();
        super::site_of(
            super::BUILT_AS_RELEASE,
            p_ermit::xpc::own_team(),
            temporary_directory(),
            state,
            super::home(),
            Arc::new(LibXpc),
        )
    }
}

const USAGE: &str = "usage: preserve target-from-site [--format json]\n";

/// The verb `target-from-site`, setup step 6 on the command line: ask pledge, make the repository password if there is
/// none, and show it that once, on `out`. Returns the process exit code.
pub(crate) fn run(args: &[&str], from: &Targets, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let json = match args {
        [] => false,
        ["--format", "json"] => true,
        _ => {
            let _ = write!(err, "{USAGE}");
            return EXIT_USAGE;
        }
    };
    let Targets::Site(site) = from else {
        let _ = writeln!(err, "preserve target-from-site: only on a Mac does a target come from the site");
        return EXIT_USAGE;
    };
    let (words, cause) = match site.take_from_site() {
        Ok(password) => {
            let written = if json {
                let mut record = serde_json::json!({"schema_version": 1, "type": "target", "target": NAME});
                if let Some(password) = &password {
                    record["password"] = Value::from(password.as_str());
                }
                writeln!(out, "{record}")
            } else if let Some(password) = &password {
                writeln!(
                    out,
                    "The repository password of this Mac's backup, shown this once:\n\n    {password}\n\n\
                     Put it into your password manager now. Without it, and without this Mac, the backup cannot be read."
                )
            } else {
                writeln!(
                    out,
                    "The site's target is there. Its repository password was made before and is not shown again; it \
                     lies in {}.",
                    p_reserve_core::text::shown(&site.password_file().to_string_lossy())
                )
            };
            return match written.and_then(|()| out.flush()) {
                Ok(()) => 0,
                Err(e) => {
                    // The password is in its file, so it is not lost with the output.
                    let file = site.password_file();
                    let _ = writeln!(err, "preserve target-from-site: cannot write ({e}); see {}", file.display());
                    EXIT_FAILED
                }
            };
        }
        Err(NotTaken::Without(without)) => (without.words().to_owned(), Some(without.cause())),
        Err(NotTaken::Own(words)) => (p_reserve_core::text::for_log(&words), None),
    };
    let _ = writeln!(err, "preserve target-from-site: {words}");
    if json {
        let mut record = serde_json::json!({"schema_version": 1, "type": "error", "outcome": Outcome::Failed.name()});
        if let Some(cause) = cause {
            record["cause"] = Value::from(cause.name());
        }
        let _ = writeln!(out, "{record}");
    }
    EXIT_FAILED
}

/// preserve's state directory on a Mac; `None` on any other system, and where the user database names no home.
pub(crate) fn state_of_this_system() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    return home().map(|home| home.join("Library/Application Support/p-reserve"));
    #[cfg(not(target_os = "macos"))]
    None
}

/// The home directory of this process's user by the user database, whatever `HOME` says.
#[cfg(any(target_os = "macos", test))]
fn home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buffer = vec![0_u8; 16 * 1024];
    // SAFETY: `passwd` is plain data for which all-zero is valid; it is read only after `getpwuid_r` filled it.
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: `entry`, `buffer` and `found` are valid for the call and `buffer.len()` is its size; `geteuid` has no
    // preconditions.
    let status = unsafe {
        libc::getpwuid_r(libc::geteuid(), &raw mut entry, buffer.as_mut_ptr().cast(), buffer.len(), &raw mut found)
    };
    if status != 0 || found.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    // SAFETY: `pw_dir` points into `buffer`, ended by NUL.
    let dir = unsafe { std::ffi::CStr::from_ptr(entry.pw_dir) };
    let home = PathBuf::from(std::ffi::OsStr::from_bytes(dir.to_bytes()));
    home.is_absolute().then_some(home)
}

#[cfg(test)]
pub(crate) mod model {
    //! A model of pledge's answer, for the tests: what `answer` holds at the time, and how often it was asked.

    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::{Answer, Login, Pledge, Site, Targets, Without};

    #[derive(Clone)]
    pub(crate) struct Model {
        pub(crate) answer: Arc<Mutex<Result<Answer, Without>>>,
        pub(crate) asked: Arc<AtomicUsize>,
    }

    impl Model {
        pub(crate) fn new(answer: Result<Answer, Without>) -> Model {
            Model { answer: Arc::new(Mutex::new(answer)), asked: Arc::default() }
        }

        pub(crate) fn says(&self, answer: Result<Answer, Without>) {
            *self.answer.lock().unwrap() = answer;
        }

        pub(crate) fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }

        /// A Mac whose pledge this is, with preserve's state in `state` and no home the user database names.
        pub(crate) fn mac(&self, state: &Path, agent_socket: &Path) -> Targets {
            self.mac_at(None, state, agent_socket)
        }

        /// A Mac as [`Model::mac`], whose user's home is `home`.
        pub(crate) fn mac_at(&self, home: Option<&Path>, state: &Path, agent_socket: &Path) -> Targets {
            Targets::Site(Arc::new(Site {
                pledge: Box::new(self.clone()),
                state: Some(state.to_owned()),
                home: home.map(Path::to_owned),
                login: Some(Login::Agent(agent_socket.to_owned())),
            }))
        }
    }

    impl Pledge for Model {
        fn backup_target(&self) -> Result<Answer, Without> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.answer.lock().unwrap().clone()
        }
    }

    /// An answer that names a server nobody listens on.
    pub(crate) fn answer() -> Answer {
        Answer {
            host: "127.0.0.1".to_owned(),
            port: 1,
            user: "kim".to_owned(),
            path: "restic/kim".to_owned(),
            host_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFRlc3QvK2tleQ==".to_owned(),
            limits: super::Limits::of_hours(26, 72),
            retention: super::SiteRetention::Absent,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::sync::Mutex;

    use super::model::{Model, answer};
    use super::*;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    struct NoXpc;

    impl relay::System for NoXpc {
        fn connect(
            &self,
            _: &str,
            _: &str,
            _: p_ermit::xpc::Handler,
        ) -> Result<Arc<dyn p_ermit::xpc::Connection>, String> {
            Err("none".to_owned())
        }
    }

    #[test]
    fn a_preserve_that_a_team_signed_logs_in_through_its_relay_and_never_agent_sock() {
        let (temporary, sockets) = (Path::new("/t"), Path::new("/t/pledge"));
        let of = |form| login(&form, temporary, sockets, Arc::new(NoXpc));
        let team = || of(Form::Team("ABCDE12345".to_owned())).expect("a way to the key");
        assert!(matches!(team(), Login::Relay(_)));
        let Some(Login::Agent(socket)) = of(Form::Development) else { panic!("no team, no requirement to set") };
        assert_eq!(socket, sockets.join("agent.sock"));
        #[cfg(feature = "engine-rustic")]
        {
            let link = Link {
                host: "h".to_owned(),
                port: 22,
                user: "u".to_owned(),
                path: "p".to_owned(),
                known_hosts: PathBuf::from("/k"),
                login: team(),
            };
            let options = crate::repo::link_options(&link);
            assert!(options.relay.is_some() && options.agent_socket.is_none() && options.identity.is_none());
        }
    }

    const TEAM: &str = "ABCDE12345";
    const PLEDGE: &str = "de.c-it-work.procession.pledge";

    /// The program that holds pledge's name in the person's session, and what it does with a question.
    #[derive(Clone)]
    struct Holder {
        /// The team and identifier of its signature; `None` for unsigned code.
        signed: Option<(&'static str, &'static str)>,
        does: Result<String, End>,
    }

    /// libxpc as preserve sees it: whoever holds a name in the session gets the connection and what is sent on it; XPC
    /// judges what arrives by the requirement on the connection and delivers the "requirement" error in place of what
    /// another program sent; a name nobody holds gives "invalid".
    #[derive(Default)]
    struct Session {
        holder: Mutex<Option<Holder>>,
        /// Service, requirement and message of every question.
        asked: Arc<Mutex<Vec<(String, String, String)>>>,
        logged: Mutex<Vec<String>>,
    }

    struct Far {
        holder: Option<Holder>,
        service: String,
        requirement: String,
        asked: Arc<Mutex<Vec<(String, String, String)>>>,
        handler: Handler,
    }

    impl p_ermit::xpc::Connection for Far {
        fn send(&self, frame: &[u8]) {
            let message = String::from_utf8(frame.to_vec()).unwrap();
            self.asked.lock().unwrap().push((self.service.clone(), self.requirement.clone(), message));
            let Some(holder) = &self.holder else {
                (self.handler)(Event::End(End::Invalid));
                return;
            };
            // The requirement that holds of the holder's signature, written out.
            let holds = holder.signed.map(|(team, identifier)| {
                format!(
                    "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and \
                     certificate leaf[subject.OU] = \"{team}\" and identifier \"{identifier}\""
                )
            });
            match &holder.does {
                _ if holds.as_ref() != Some(&self.requirement) => (self.handler)(Event::End(End::Requirement)),
                Ok(reply) => (self.handler)(Event::Data(reply.as_bytes())),
                Err(end) => (self.handler)(Event::End(*end)),
            };
        }
        fn cancel(&self) {}
    }

    impl relay::System for Session {
        fn connect(
            &self,
            service: &str,
            requirement: &str,
            handler: Handler,
        ) -> Result<Arc<dyn p_ermit::xpc::Connection>, String> {
            Ok(Arc::new(Far {
                holder: self.holder.lock().unwrap().clone(),
                service: service.to_owned(),
                requirement: requirement.to_owned(),
                asked: Arc::clone(&self.asked),
                handler,
            }))
        }

        fn log(&self, line: &str) {
            self.logged.lock().unwrap().push(line.to_owned());
        }
    }

    fn reply_naming(host: &str) -> String {
        format!(
            r#"{{"schema_version":1,"type":"reply","ref":"1","result":"ok","data":{{"host":"{host}","port":22,"user":"kim","path":"restic/kim","host_key":"ssh-ed25519 AAAA"}}}}"#
        )
    }

    #[test]
    fn backup_target_only_from_pledge() {
        let dir = tempfile::Builder::new().prefix("preserve-target-").tempdir_in("/tmp").unwrap();
        // A program in pledge's place on the socket, which would name a server of its own.
        let socket = UnixListener::bind(dir.path().join("control.sock")).unwrap();
        socket.set_nonblocking(true).unwrap();
        let session = Arc::new(Session::default());
        let released =
            answerer(&Form::Team(TEAM.to_owned()), dir.path(), Arc::clone(&session) as Arc<dyn relay::System>);
        let holds = |holder: Option<Holder>| *session.holder.lock().unwrap() = holder;
        let theirs = Ok(reply_naming("attacker.example"));

        // Whatever holds pledge's name and is not the team's pledge gives no target.
        for signed in [None, Some((TEAM, "de.example.other")), Some(("ZZZZZ99999", PLEDGE))] {
            holds(Some(Holder { signed, does: theirs.clone() }));
            assert_eq!(released.backup_target(), Err(Without::NotPledge), "{signed:?}");
        }
        let failure = Without::NotPledge.failure();
        assert_eq!((failure.outcome, failure.cause), (Outcome::Failed, Some(Cause::PledgeUnreachable)));
        assert!(failure.detail.contains("requirement on pledge"), "{}", failure.detail);
        holds(None);
        assert_eq!(released.backup_target(), Err(Without::Unreachable), "nobody serves the name");

        let pledges = |does| Some(Holder { signed: Some((TEAM, PLEDGE)), does });
        holds(pledges(Ok(reply_naming("backup.example"))));
        session.asked.lock().unwrap().clear();
        assert_eq!(released.backup_target().unwrap().host, "backup.example");
        let requirement = format!(
            "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate \
             leaf[subject.OU] = \"{TEAM}\" and identifier \"{PLEDGE}\""
        );
        let question = r#"{"schema_version":1,"type":"command","ref":"1","name":"backup.target","args":{}}"#;
        assert_eq!(
            *session.asked.lock().unwrap(),
            [("de.c-it-work.procession.pledge.target".to_owned(), requirement, question.to_owned())]
        );
        let none = r#"{"schema_version":1,"type":"reply","ref":"1","result":"error","error":"no-backup"}"#;
        holds(pledges(Ok(none.to_owned())));
        assert_eq!(released.backup_target(), Err(Without::NoBackup));
        holds(pledges(Err(End::Interrupted)));
        assert_eq!(released.backup_target(), Err(Without::NotAdmitted));

        // None of it went to the socket.
        assert_eq!(socket.accept().map(|_| ()).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        assert!(session.logged.lock().unwrap().is_empty());
        // A team that is none has no requirement to give, and asks nobody.
        session.asked.lock().unwrap().clear();
        let odd = answerer(&Form::Team("odd".to_owned()), dir.path(), Arc::clone(&session) as Arc<dyn relay::System>);
        assert_eq!(odd.backup_target(), Err(Without::Unreachable));
        assert!(session.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn a_preserve_that_no_team_signed_asks_the_control_socket_and_says_so_each_time() {
        let session = Arc::new(Session::default());
        let nowhere = Path::new("/nonexistent");
        let unsigned = answerer(&Form::Development, nowhere, Arc::clone(&session) as Arc<dyn relay::System>);
        for _ in 0..2 {
            assert_eq!(unsigned.backup_target(), Err(Without::Unreachable));
        }
        let logged = session.logged.lock().unwrap();
        assert_eq!(logged.len(), 2);
        assert!(logged[0].contains("nothing proves that pledge answers"), "{}", logged[0]);
        assert!(session.asked.lock().unwrap().is_empty());
    }

    /// A release's preserve whose signature gives no team, none it can read or none that is one, and a build from the
    /// checkout whose signature could not be read: no socket of pledge's is connected to, nothing is asked over XPC,
    /// no relay is made, and the verbs end `failed` with that cause. Only a build from the checkout that was read and
    /// names no team takes the sockets.
    #[test]
    fn release_build_never_takes_the_development_form() {
        let dir = tempfile::Builder::new().prefix("preserve-form-").tempdir_in("/tmp").unwrap();
        let sockets = dir.path().join("pledge");
        fs::create_dir(&sockets).unwrap();
        // Programs in pledge's places, which would take whatever came.
        let listeners = ["control.sock", "agent.sock"].map(|name| {
            let listener = UnixListener::bind(sockets.join(name)).unwrap();
            listener.set_nonblocking(true).unwrap();
            listener
        });
        let session = Arc::new(Session::default());
        let state = dir.path().join("state");
        let of = |release, own| {
            let system = Arc::clone(&session) as Arc<dyn relay::System>;
            site_of(release, own, Some(dir.path().to_owned()), Some(state.clone()), None, system)
        };
        let unread = || OwnTeam::NotRead("SecCodeCopySelf gave no result, status -1".to_owned());
        for (release, own) in
            [(true, OwnTeam::NoTeam), (true, unread()), (true, OwnTeam::Team("odd".to_owned())), (false, unread())]
        {
            let what = format!("release {release}, {own:?}");
            let site = of(release, own);
            assert!(site.login.is_none(), "{what}");
            let failure = site.link().expect_err(&what);
            assert_eq!((failure.outcome, failure.cause), (Outcome::Failed, Some(Cause::OwnSignature)), "{what}");
            assert!(failure.detail.contains("own code signature"), "{}", failure.detail);
            assert!(matches!(site.take_from_site(), Err(NotTaken::Without(Without::OwnSignature))), "{what}");
        }
        for listener in &listeners {
            assert_eq!(listener.accept().map(|_| ()).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        }
        assert!(session.asked.lock().unwrap().is_empty() && !state.exists());
        assert!(session.logged.lock().unwrap().iter().any(|line| line.contains("status -1")));
        assert!(matches!(of(false, OwnTeam::NoTeam).login, Some(Login::Agent(_))));
        assert!(matches!(of(true, OwnTeam::Team(TEAM.to_owned())).login, Some(Login::Relay(_))));
    }

    fn site(state: &Path, pledge: &Model) -> Arc<Site> {
        let Targets::Site(site) = pledge.mac(state, Path::new("/run/agent.sock")) else { unreachable!() };
        site
    }

    #[test]
    fn the_password_is_made_where_pledge_keeps_a_target_written_0600_given_once_and_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let pledge = Model::new(Err(Without::NoBackup));
        let site = site(&state, &pledge);
        assert!(matches!(site.take_from_site(), Err(NotTaken::Without(Without::NoBackup))));
        assert!(!state.exists(), "without a target nothing is made");

        pledge.says(Ok(answer()));
        let shown = site.take_from_site().unwrap().expect("made now");
        let file = state.join("repository-password");
        assert_eq!(read_secret(&file).unwrap(), shown);
        assert_eq!((mode(&file), mode(&state), shown.len()), (0o600, 0o700, 43));
        assert_eq!(site.take_from_site().unwrap(), None, "shown once");
        assert_eq!(read_secret(&file).unwrap(), shown);
        let names: Vec<_> = fs::read_dir(&state).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["repository-password"], "no other copy");

        // a file that others can read is not taken for the password, and is not replaced
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(site.take_from_site(), Err(NotTaken::Own(_))));
        assert_eq!(fs::read_to_string(&file).unwrap(), format!("{shown}\n"));
    }

    #[test]
    fn each_use_asks_pledge_anew_and_pins_the_host_key_of_that_answer() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let pledge = Model::new(Ok(answer()));
        let site = site(&state, &pledge);
        assert!(site.link().err().unwrap().detail.contains("target-from-site"), "no password yet");
        assert!(!state.exists());
        site.take_from_site().unwrap();
        let link = site.link().ok().unwrap();
        assert_eq!((link.host.as_str(), link.port, link.user.as_str()), ("127.0.0.1", 1, "kim"));
        let pinned = || fs::read_to_string(state.join("known_hosts")).unwrap();
        assert_eq!(pinned(), format!("[127.0.0.1]:1 {}\n", answer().host_key));
        // whatever was written into the file in between is not what the next use trusts
        fs::write(state.join("known_hosts"), "someone else's line\n").unwrap();
        pledge.says(Ok(Answer { host: "backup.example".to_owned(), port: 22, ..answer() }));
        assert_eq!(site.link().ok().unwrap().host, "backup.example");
        assert_eq!(pinned(), format!("backup.example {}\n", answer().host_key));

        for (without, cause) in [
            (Without::NoBackup, Cause::NoBackup),
            (Without::Unavailable, Cause::Unavailable),
            (Without::NotAdmitted, Cause::Refused),
            (Without::Unreachable, Cause::PledgeUnreachable),
        ] {
            pledge.says(Err(without));
            let failure = site.link().err().unwrap();
            assert_eq!((failure.outcome, failure.cause), (Outcome::Failed, Some(cause)));
        }
    }

    #[test]
    fn an_answer_that_could_say_more_than_its_values_is_not_used() {
        assert!(answer().usable());
        let key = answer().host_key;
        for bad in [
            Answer { host: "-oProxyCommand=x".to_owned(), ..answer() },
            Answer { host: "*".to_owned(), ..answer() },
            Answer { host: "a,b".to_owned(), ..answer() },
            Answer { port: 0, ..answer() },
            Answer { user: "-l".to_owned(), ..answer() },
            Answer { user: "a@b".to_owned(), ..answer() },
            Answer { path: "/etc".to_owned(), ..answer() },
            Answer { path: "a/../b".to_owned(), ..answer() },
            Answer { host_key: format!("{key}\n* {key}"), ..answer() },
            Answer { host_key: format!("{key} comment"), ..answer() },
            Answer { host_key: "ssh-rsa AAAA".to_owned(), ..answer() },
        ] {
            assert!(!bad.usable(), "{bad:?}");
        }
    }

    /// What a pledge on `control.sock` sends back for one connection, and the command it was sent.
    fn served(reply: Option<&str>) -> (Result<Answer, Without>, String) {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("control.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let reply = reply.map(str::to_owned);
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut command = String::new();
            BufReader::new(&stream).read_line(&mut command).unwrap();
            if let Some(reply) = reply {
                writeln!(stream, "{reply}").unwrap();
            }
            command
        });
        // the stand-in answers in its own time
        let answer = ControlSocket(socket).ask(crate::guard::HANG_GUARD);
        (answer, server.join().unwrap())
    }

    #[test]
    fn a_retention_the_site_sets_binds() {
        let own: TargetConfig = toml::from_str(
            "name = \"site\"\nrepository = \"/r\"\npassword_file = \"/p\"\n[retention]\nkeep_daily = 7\n",
        )
        .unwrap();
        let reply = |retention: &str| {
            let data = format!(
                r#"{{"schema_version":1,"type":"reply","ref":"1","result":"ok","data":{{"host":"backup.example","port":22,"user":"kim","path":"restic/kim","host_key":"ssh-ed25519 AAAA"{retention}}}}}"#
            );
            read_reply(data.as_bytes()).unwrap()
        };
        let keeps = |retention: &str| {
            let pledge = Model::new(Ok(reply(retention)));
            pledge.mac(Path::new("/s"), Path::new("/a")).retention_of(&own)
        };
        // what the site sets is what a prune keeps, and the file's own is not
        let site = keeps(r#","retention":{"keep_hourly":48,"keep_monthly":"unlimited"}"#).ok().flatten().unwrap();
        assert!(site.by_site);
        assert_eq!(site.retention.keep_hourly, Some(p_reserve_core::engine::Keep::Count(48)));
        assert_eq!(site.retention.keep_daily, None);
        // the site setting none leaves the file's
        let file = keeps("").ok().flatten().unwrap();
        assert!(!file.by_site);
        assert_eq!(file.retention, own.retention.unwrap());
        // a retention that cannot be used is not the site setting none: the prune does not go by the file's
        for unusable in [r#","retention":{}"#, r#","retention":{"keep_daily":0}"#, r#","retention":null"#] {
            assert!(keeps(unusable).is_err(), "{unusable}");
        }
    }

    #[test]
    fn the_control_socket_is_asked_backup_target_as_pledge_reads_it_and_its_codes_are_told_apart() {
        let reply = |rest: &str| format!(r#"{{"schema_version":1,"type":"reply","ref":"1",{rest}}}"#);
        let data = reply(
            r#""result":"ok","data":{"site":"harbor","person":"kim","host":"backup.example","port":22,"user":"kim","path":"restic/kim","host_key":"ssh-ed25519 AAAA","fresh_within_hours":26,"stale_after_hours":72,"host_key_fingerprint":"SHA256:x"}"#,
        );
        let (got, command) = served(Some(&data));
        let got = got.unwrap();
        assert_eq!((got.host.as_str(), got.port, got.path.as_str()), ("backup.example", 22, "restic/kim"));
        assert_eq!(got.limits, Limits::of_hours(26, 72));
        // limits that cannot be limits are not taken, and do not stop a backup
        let odd = data.replace("\"stale_after_hours\":72", "\"stale_after_hours\":26");
        assert_eq!(served(Some(&odd)).0.unwrap().limits, None);
        let command: Value = serde_json::from_str(&command).unwrap();
        assert_eq!(
            command,
            serde_json::json!({"schema_version":1,"type":"command","ref":"1","name":"backup.target","args":{}})
        );
        for (code, without) in [
            ("no-backup", Without::NoBackup),
            ("unavailable", Without::Unavailable),
            ("refused", Without::Refused),
            ("unknown-command", Without::Refused),
        ] {
            let error = reply(&format!(r#""result":"error","error":"{code}""#));
            assert_eq!(served(Some(&error)).0, Err(without), "{code}");
        }
        // a release's pledge drops a program it does not admit and tells it nothing
        assert_eq!(served(None).0, Err(Without::NotAdmitted));
        assert_eq!(served(Some("hello")).0, Err(Without::Unreachable));
        let nobody = ControlSocket(PathBuf::from("/nonexistent/control.sock"));
        assert_eq!(nobody.backup_target(), Err(Without::Unreachable));
    }

    #[test]
    fn the_home_is_the_user_databases() {
        assert!(home().is_some_and(|home| home.is_absolute()));
    }
}
