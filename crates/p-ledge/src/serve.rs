//! `pledge serve`: the reader process, with its sockets.
//!
//! Starts the key holders as children, or connects to the Mac holder's services, opens the record, binds
//! `agent.sock` and `control.sock` in a directory only the person can enter, and serves them.
//! `service.sock` is step 3.
//!
//! Which key holder and which dialogs it uses is what `config.json` says ([`choose`]), as it was read at the start:
//! never a request, an argument of a client or the environment.

use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::agent::known_hosts::KnownHosts;
use crate::code_identity::Direct;
use crate::config::Config as Settings;
use crate::control_rules::Rules;
use crate::dialog::Dialogs;
use crate::dialog_process::ProcessDialogs;
use crate::error::{Error, Result};
use crate::holder::ChildHolder;
use crate::holders::Holders;
use crate::paths::{Paths, ensure_private_dir, ensure_socket_dir};
use crate::record::Record;
use crate::shared::{Parts, Shared, system_clock};
use crate::{agent_conn, control};
pub use p_act::keygen::Owner;
use p_act::peer::{Peer, Policy, Throttle};

/// What `pledge serve` needs to start.
pub struct Config {
    /// Where state and sockets are.
    pub paths: Paths,
    /// The program that is started as the key holder in files (`pledge` itself).
    pub holder_program: PathBuf,
    /// The `known_hosts` files that name verified hosts.
    pub known_hosts: Vec<PathBuf>,
    /// The questions on pledge's own terminal: all of them, or with a dialog program all but a request's.
    pub dialogs: Arc<dyn Dialogs>,
    /// Who may own a program `config.json` names, and the directories above it: root. A test names itself.
    pub program_owner: Owner,
}

/// The key holders and the dialogs of one start.
pub struct Chosen {
    /// The key holders, started and agreed.
    pub holders: Holders,
    /// How the person is asked.
    pub dialogs: Arc<dyn Dialogs>,
    /// `files` (keys in files, which protect nothing) or `holder` (a key holder that asks).
    pub form: &'static str,
}

/// `path` with its links resolved, if only `owner` can change what is started there: a regular file that can be
/// run, it and every directory above it owned by `owner` and not writable by group or others. The rule is the one
/// for `ssh-keygen` (`p_act::keygen`).
///
/// # Errors
///
/// [`Error::Refused`], naming `member` and what is wrong.
pub fn trusted_program(member: &str, path: &Path, owner: Owner) -> Result<PathBuf> {
    trusted_program_named(&format!("{member} in config.json"), path, owner)
}

/// [`trusted_program`], with `what` as the words that say which program it is, in front of what is wrong with it.
fn trusted_program_named(what: &str, path: &Path, owner: Owner) -> Result<PathBuf> {
    let refused = |why: String| Error::Refused(format!("{what}: {}", crate::outside::bounded(&why, 200)));
    let real = fs::canonicalize(path).map_err(|e| refused(format!("the program cannot be found: {}", e.kind())))?;
    let look = |at: &Path| fs::metadata(at).map_err(|e| refused(format!("{}: {}", at.display(), e.kind())));
    let meta = look(&real)?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err(refused(format!("{} is not a program", real.display())));
    }
    if let Some(why) = p_act::keygen::problem(false, meta.uid(), meta.permissions().mode(), owner) {
        return Err(refused(format!("{}: {why}", real.display())));
    }
    for dir in real.ancestors().skip(1) {
        let meta = look(dir)?;
        if let Some(why) = p_act::keygen::problem(true, meta.uid(), meta.permissions().mode(), owner) {
            return Err(refused(format!("{}: {why}", dir.display())));
        }
    }
    Ok(real)
}

/// Starts what `settings` names: without `key_holder` and `key_holder_service` the holder in files and every
/// question on the terminal, as before. With `key_holder` the program is started twice, once for the keys that ask
/// and once for the others (`adr/mac-process-split.md`); with `key_holder_service`, on a Mac, pledge connects to
/// that holder's two services instead. With `dialog` a request is shown by that program. What is named and cannot
/// be used is an error: pledge then does not start, and never falls back to keys in files.
///
/// # Errors
///
/// [`Error::Refused`] for a program that is not trusted, or a service where there is none to be had (not a Mac, a
/// pledge no team signed); [`Error::Io`] or [`Error::Holder`] for a holder that cannot be started or reached or
/// does not agree.
pub fn choose(settings: &Settings, config: &Config) -> Result<Chosen> {
    let (holders, dialogs) = if let Some(identifier) = &settings.key_holder_service {
        let dialogs = dialogs_of_a_holder(settings, config)?;
        (service_holders(identifier)?, dialogs)
    } else if let Some(named) = &settings.key_holder {
        let program = trusted_program("key_holder", named, config.program_owner)?;
        let dialogs = dialogs_of_a_holder(settings, config)?;
        let asking = ChildHolder::start(&program, &config.paths.sockets)?;
        let quiet = ChildHolder::start(&program, &config.paths.sockets)?;
        (Holders::two(Box::new(asking), Box::new(quiet)), dialogs)
    } else {
        let holder = ChildHolder::spawn(&config.holder_program, &config.paths.keys(), &config.paths.sockets)?;
        return Ok(Chosen {
            holders: Holders::one(Box::new(holder)),
            dialogs: Arc::clone(&config.dialogs),
            form: "files",
        });
    };
    Ok(Chosen { holders, dialogs, form: "holder" })
}

/// How the person is asked beside a key holder that asks. A dialog program is looked at before a holder is started
/// or reached: one that could never be shown is found now, not at a request.
fn dialogs_of_a_holder(settings: &Settings, config: &Config) -> Result<Arc<dyn Dialogs>> {
    let Some(named) = &settings.dialog else { return Ok(Arc::clone(&config.dialogs)) };
    let program = if settings.fixed_by_package {
        trusted_program_named("the dialog program built into this pledge", named, config.program_owner)?
    } else {
        trusted_program("dialog", named, config.program_owner)?
    };
    Ok(Arc::new(ProcessDialogs::beside(program, Arc::clone(&config.dialogs))))
}

/// The two holders behind the services of the Mac holder `identifier`.
#[cfg(target_os = "macos")]
fn service_holders(identifier: &str) -> Result<Holders> {
    crate::holder_service::start(&crate::holder_xpc::Mac, identifier, crate::holder_service::START_WAIT)
}

/// There is no such service but on a Mac.
#[cfg(not(target_os = "macos"))]
fn service_holders(_: &str) -> Result<Holders> {
    Err(Error::Refused(
        "key_holder_service in config.json: the key holder service is a Mac's; there is none here".into(),
    ))
}

/// Seconds of wall clock between two trims of the record while `pledge serve` runs; start counts as one.
pub const TRIM_SECONDS: i64 = 24 * 3600;

/// How often the wall clock is looked at for that: time a machine slept counts, unlike a sleep of a day.
const TRIM_CHECK: Duration = Duration::from_secs(3600);

/// The warning printed at start: this form protects nothing.
pub const WARNING: &str = "pledge: development form: the keys are in files under the state directory and a program is \
identified by the path of its process. This protects nothing against anything that runs as your user, \
and a presence check is a question on this terminal.";

/// What is printed at start by a release's pledge: its key holder is built in.
pub const PACKAGE_NOTICE: &str = "pledge: the keys are held by the key holder built into this release, and a presence \
check is its prompt. A program is still identified by the path of its process, and what is asked on this terminal \
can be answered by whoever types here.";

/// What is printed at start with a key holder that asks, from `config.json`.
pub const HOLDER_NOTICE: &str = "pledge: the keys are held by the key holder that config.json names, and a presence \
check is its prompt. A program is still identified by the path of its process, and what is asked on this terminal \
can be answered by whoever types here.";

/// Binds `path` as a Unix socket, mode 0600, replacing a stale one. A socket
/// that something still listens on is an error.
///
/// # Errors
///
/// [`Error::Io`], or [`Error::Locked`] if another pledge serve answers there.
pub fn bind_socket(path: &Path) -> Result<UnixListener> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            return Err(Error::Unsafe { path: path.to_owned(), problem: "exists and is not a socket" });
        }
        if UnixStream::connect(path).is_ok() {
            return Err(Error::Locked(path.to_owned()));
        }
        fs::remove_file(path).map_err(Error::io(format!("removing the stale {}", path.display())))?;
    }
    let listener = UnixListener::bind(path).map_err(Error::io(format!("binding {}", path.display())))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(Error::io(format!("protecting {}", path.display())))?;
    Ok(listener)
}

/// The longest path a Unix socket can be bound at here: `sun_path` holds it and its end.
fn socket_path_max() -> usize {
    // SAFETY: plain data for which all-zero is valid.
    let address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_path.len() - 1
}

/// Refuses a socket directory whose path leaves no room for the longest socket pledge binds in it: the private SSH agent
/// socket of an issuing, which is bound only when a certificate is issued.
fn check_socket_dir_fits(sockets: &Path) -> Result<()> {
    let (longest, max) = (crate::issue::socket_path_len(sockets), socket_path_max());
    if longest > max {
        return Err(Error::Refused(format!(
            "the socket directory is too long: a socket's path has at most {max} bytes here, and the longest pledge \
             binds in it would have {longest}; give a shorter one with --socket-dir, not {}",
            sockets.display()
        )));
    }
    Ok(())
}

/// Runs until killed.
///
/// # Errors
///
/// Whatever stops it from starting: a socket directory with too long a path, a
/// directory that is not private, a record another pledge serve holds, a key
/// that cannot be loaded.
pub fn run(config: Config) -> Result<()> {
    let own = crate::code_identity::connecting_is(Some(std::process::id().cast_signed()), None);
    run_as(config, crate::package_form::built(), own.as_ref())
}

/// [`run`] for a pledge that has `fixed` built into it, a release's, or nothing, and whose own signature reads as `own`.
fn run_as(config: Config, fixed: Option<crate::package_form::Fixed>, own: Option<&Direct>) -> Result<()> {
    // Before anything is made or served: a release's pledge that its signature does not close does not start.
    let rules = Rules::of_this_pledge(fixed.is_some(), own).map_err(|why| Error::Refused(why.to_owned()))?;
    // Every signature is checked, and every delegation issued, by one ssh-keygen: the system's, at its fixed path.
    p_act::keygen::Keygen::system().map_err(|e| Error::Refused(e.to_string()))?;
    check_socket_dir_fits(&config.paths.sockets)?;
    ensure_private_dir(&config.paths.state)?;
    let settings = Settings::load(&config.paths.state.join("config.json"))?;
    let settings = match fixed {
        Some(fixed) => crate::package_form::apply(settings, &fixed)?,
        None => settings,
    };
    let asks = settings.key_holder.is_some() || settings.key_holder_service.is_some();
    eprintln!(
        "{}",
        if settings.fixed_by_package {
            PACKAGE_NOTICE
        } else if asks {
            HOLDER_NOTICE
        } else {
            WARNING
        }
    );
    ensure_socket_dir(&config.paths.sockets, settings.service_group.is_some())?;
    let (record, _) = Record::open(&config.paths.record(), system_clock())?;
    let agent_socket =
        std::path::absolute(config.paths.agent_socket()).map_err(Error::io("finding the SSH agent socket"))?;
    let Chosen { holders, dialogs, form } = choose(&settings, &config)?;
    let shared = Arc::new(Shared::new(Parts {
        holders,
        record,
        dialogs,
        programs_file: config.paths.programs(),
        known_hosts: config.known_hosts,
        state_dir: config.paths.state.clone(),
        work_dir: config.paths.sockets.clone(),
        agent_socket,
        form,
    })?);
    // Set before anything is served: the SSH agent socket of a release's pledge keeps some bound keys back.
    if let Some(team) = rules.team() {
        let _ = shared.release_team.set(team.to_owned());
    }
    let unlinked = match settings.broker.as_ref() {
        Some(broker) => !start_broker_link(&shared, broker)?,
        None => false,
    };
    shared.settle_lost();
    shared.event("started", json!({"form": form, "version": env!("CARGO_PKG_VERSION")}));
    if unlinked {
        shared.event("broker-link-not-started", json!({"why": "no connection key counts"}));
        eprintln!("{NO_CONNECTION_KEY}");
    }
    let for_renewal = Arc::clone(&shared);
    thread::spawn(move || crate::vpn_renew::run(&for_renewal));
    let for_trim = Arc::clone(&shared);
    thread::spawn(move || {
        let mut last = for_trim.now().unix();
        loop {
            thread::sleep(TRIM_CHECK);
            let now = for_trim.now().unix();
            // A clock set back trims too, so that it cannot hold the trim off.
            if now < last || now - last >= TRIM_SECONDS {
                for_trim.trim_record();
                last = now;
            }
        }
    });
    let agent = bind_socket(&config.paths.agent_socket())?;
    let control_listener = bind_socket(&config.paths.control_socket())?;
    let service = bind_service_socket(&config.paths, settings.service_group.as_deref())?;
    let for_service = Arc::clone(&shared);
    thread::spawn(move || accept_service(&for_service, &service));
    eprintln!(
        "pledge: serving. SSH agent socket: {path}\npledge: use it with: export SSH_AUTH_SOCK={path}",
        path = config.paths.agent_socket().display()
    );
    let for_control = Arc::clone(&shared);
    say_control_rule(&rules);
    serve_bound_keys(&shared, &rules);
    thread::spawn(move || accept_control(&for_control, &control_listener, &rules));
    accept_agent(&shared, &agent);
    Ok(())
}

/// What is printed at start with a broker configured and no connection key that counts.
const NO_CONNECTION_KEY: &str = "pledge: a broker is configured and no connection key counts: pledge runs without \
the link to the broker, and starts no agent. Run `pledge keys create connection`, give its public part to an \
administrator and start pledge serve again. Where none of the four purposes has a key, `pledge setup` makes them and \
connects without a new start";

/// Starts the connection to the broker, in stage 2 (a `broker` member in `config.json`). `false`: no connection key
/// counts and none is started. pledge runs all the same, since every command that makes or retires a key, and setup,
/// need it running.
fn start_broker_link(shared: &Arc<Shared>, broker: &crate::config::BrokerEntry) -> Result<bool> {
    let person =
        shared.approvals.config().person.clone().ok_or_else(|| {
            Error::Refused("a broker is configured but no person is: set `person` in config.json".into())
        })?;
    // A block that cannot be used is a fault of the configuration, with a key or without one.
    let plan = LinkPlan::new(broker)?;
    if shared.key_with_purpose("connection").is_none() {
        return Ok(false);
    }
    start_link(shared, person, plan);
    Ok(true)
}

/// What the connection to a broker needs, read: whatever a `broker` block can be refused for is refused here, before
/// anything is started.
pub(crate) struct LinkPlan {
    address: String,
    name: String,
    tls: Arc<rustls::ClientConfig>,
    /// The TLS root, for the connection that also checks the broker's certificate against the revocation list held.
    tls_root: String,
    site_ca: p_act::sign::PublicKey,
}

impl LinkPlan {
    pub(crate) fn new(broker: &crate::config::BrokerEntry) -> Result<Self> {
        let site_ca = p_act::sign::PublicKey::parse(&broker.site_ca).map_err(|e| Error::Refused(e.to_string()))?;
        let tls = crate::broker_link::client_config(&broker.tls_root).map_err(Error::Refused)?;
        let name = broker.name().to_owned();
        // A name a certificate cannot have is refused now, not at every attempt to connect.
        rustls::pki_types::ServerName::try_from(name.clone())
            .map_err(|e| Error::Refused(format!("broker.server_name: {e}")))?;
        Ok(Self { address: broker.address.clone(), name, tls, tls_root: broker.tls_root.clone(), site_ca })
    }
}

/// Starts the connection `plan` describes, for `person`.
pub(crate) fn start_link(shared: &Arc<Shared>, person: String, plan: LinkPlan) {
    use crate::broker_link::{self, SessionConfig, TlsLines};
    let LinkPlan { address, name, tls, tls_root, site_ca } = plan;
    let held = Arc::clone(shared);
    let connect = Box::new(move || -> std::io::Result<Box<dyn broker_link::DynTransport>> {
        // The broker's certificate is looked up on the revocation list that is held, if one is: a pledge whose list revokes it
        // cannot connect, which is right (the site issues another). A list past its time is used all the same.
        let tls = match held.broker_state.tls_crl(&tls_root) {
            Some(list) => {
                broker_link::client_config_with_crl(&tls_root, list.der()).unwrap_or_else(|_| Arc::clone(&tls))
            }
            None => Arc::clone(&tls),
        };
        use std::net::ToSocketAddrs as _;
        let mut last = std::io::Error::other("the broker's address has no address");
        for candidate in address.to_socket_addrs()? {
            match std::net::TcpStream::connect_timeout(&candidate, std::time::Duration::from_secs(10)) {
                Ok(stream) => {
                    stream.set_nodelay(true)?;
                    let transport =
                        TlsLines::connect(Arc::clone(&tls), &name, stream, std::time::Duration::from_secs(10))?;
                    return Ok(Box::new(transport));
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    });
    let link = broker_link::start(shared, SessionConfig { person, site_ca }, connect);
    let _ = shared.link.set(link);
}

/// Binds `service.sock`. Without a group: socket 0600 in a directory 0700.
/// With one: the directory 0710 and the socket 0660, both of that group.
fn bind_service_socket(paths: &Paths, group: Option<&str>) -> Result<UnixListener> {
    let listener = bind_socket(&paths.service_socket())?;
    let Some(group) = group else { return Ok(listener) };
    let name = std::ffi::CString::new(group).map_err(|_| Error::Refused("service_group is not a name".into()))?;
    // SAFETY: `name` is a valid C string; the result is read at once, at startup, on one thread.
    let gid = unsafe { libc::getgrnam(name.as_ptr()).as_ref().map(|entry| entry.gr_gid) }
        .ok_or_else(|| Error::Refused(format!("there is no group {group}")))?;
    for (path, mode) in [(paths.sockets.as_path(), 0o710), (paths.service_socket().as_path(), 0o660)] {
        let c_path =
            std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| Error::Refused("path".into()))?;
        // SAFETY: `c_path` is a valid C string; a uid of -1 (u32::MAX) leaves the owner as it is.
        if unsafe { libc::chown(c_path.as_ptr(), u32::MAX, gid) } != 0 {
            return Err(Error::io(format!("giving {} to the group {group}", path.display()))(
                std::io::Error::last_os_error(),
            ));
        }
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .map_err(Error::io(format!("protecting {}", path.display())))?;
    }
    Ok(listener)
}

/// At most one such line per ten seconds per socket.
pub const LOG_INTERVAL: Duration = p_act::peer::LOG_INTERVAL;

/// The throttle of one socket: lines for dropped connections start with `pledge: `. Not the record.
fn throttle() -> Throttle {
    Throttle::new("pledge", LOG_INTERVAL)
}

fn to_stderr(line: &str) {
    eprintln!("{line}");
}

/// The peer of `socket` if it may connect under `policy`; otherwise one (throttled) line on stderr and
/// `None`, and the peer is told nothing. This is not a record entry: it is not a request, and anything that
/// can connect could otherwise fill the record with them.
fn admitted<S: std::os::unix::io::AsRawFd>(
    socket: &S,
    policy: &Policy<'_>,
    which: &str,
    throttle: &mut Throttle,
) -> Option<Peer> {
    p_act::peer::accept(socket, policy, which, throttle, &mut to_stderr)
}

/// `service.sock`: who connects is the file mode's business (a service may run under another account),
/// but a connection whose peer credentials cannot be read is dropped, as on the other two sockets: no
/// request is handled for it and the peer is told nothing (the connection just ends).
fn accept_service(shared: &Arc<Shared>, listener: &UnixListener) {
    let mut throttle = throttle();
    for stream in listener.incoming().flatten() {
        let Some(peer) = admitted(&stream, &Policy::AnyReadable, "service socket", &mut throttle) else { continue };
        let shared = Arc::clone(shared);
        thread::spawn(move || crate::service_conn::serve(&shared, stream, Some(crate::peer::Seen::of(&peer))));
    }
}

fn accept_agent(shared: &Arc<Shared>, listener: &UnixListener) {
    let mut throttle = throttle();
    for stream in listener.incoming().flatten() {
        let Some(peer) = admitted(&stream, &Policy::OwnUser, "SSH agent socket", &mut throttle) else { continue };
        let shared = Arc::clone(shared);
        // Who the program is is read on the connection's own thread: a Mac is asked about a chain of processes.
        thread::spawn(move || {
            let who = crate::code_identity::who_is(peer.pid(), peer.program());
            match &who {
                Some(who) => agent_conn::serve_with(&shared, stream, Some(&who.name), who.reach),
                None => agent_conn::serve(&shared, stream, None),
            }
        });
    }
}

/// The rule per peer of `control.sock`: closed, by code signature, where this is a release's pledge; open, as it was
/// before, where it is not (`control_rules.rs`). Said once, at start.
fn say_control_rule(rules: &Rules) {
    match rules.team() {
        Some(team) => eprintln!(
            "pledge: control socket: only programs signed by team {team} may use it, by their own code signature"
        ),
        None => {
            eprintln!("pledge: control socket: every program of this user may use it (this is no release's pledge)")
        }
    }
}

/// What is said at start about the bound keys by a pledge that is not a release's.
const BOUND_KEYS_ON_THE_SOCKET: &str = "pledge: bound keys: the SSH agent socket offers every program's bound key \
to the connection named as that program (this is no release's pledge)";

/// A release's pledge serves its two XPC services for preserve, for its bound key (`bound_service.rs`) and for its
/// backup target (`target_service.rs`), both a Mac's; any other says that the SSH agent socket stays the way to every
/// bound key. Said once, at start.
fn serve_bound_keys(shared: &Arc<Shared>, rules: &Rules) {
    let Some(team) = rules.team() else {
        eprintln!("{BOUND_KEYS_ON_THE_SOCKET}");
        return;
    };
    eprintln!(
        "pledge: bound keys: those of programs signed by team {team} are not offered on the SSH agent socket; \
         preserve's is served over the XPC service de.c-it-work.procession.pledge.bound, and its backup target over \
         de.c-it-work.procession.pledge.target"
    );
    #[cfg(target_os = "macos")]
    {
        if let Err(why) = crate::bound_service::start(Arc::new(crate::holder_xpc::Mac), shared, rules) {
            eprintln!("pledge: the XPC service for bound keys cannot be served: {why}");
        }
        if let Err(why) = crate::target_service::start(Arc::new(crate::holder_xpc::Mac), shared, rules) {
            eprintln!("pledge: the XPC service for the backup target cannot be served: {why}");
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = shared;
}

fn accept_control(shared: &Arc<Shared>, listener: &UnixListener, rules: &Rules) {
    let mut throttle = throttle();
    for stream in listener.incoming().flatten() {
        let Some(peer) = admitted(&stream, &Policy::OwnUser, "control socket", &mut throttle) else { continue };
        // Who the program is is read on this thread, before anything is read from the connection: a peer that
        // is not admitted is dropped as one whose credentials cannot be read, and told nothing.
        let who = crate::code_identity::connecting_is(peer.pid(), peer.program());
        let access = match rules.admit(who.as_ref()) {
            Ok(access) => access,
            Err(why) => {
                throttle.report(&format!("control socket: a connection was dropped: {why}"), &mut to_stderr);
                continue;
            }
        };
        let shared = Arc::clone(shared);
        thread::spawn(move || control::serve_as(&shared, stream, &access));
    }
}

/// The `known_hosts` files of the person running pledge.
#[must_use]
pub fn default_known_hosts() -> Vec<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).map_or_else(Vec::new, |home| KnownHosts::default_paths(&home))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::ensure_socket_dir;
    use crate::testing::TestDir;
    use p_act::peer::own_uid;

    /// With the release's values built in, whatever the read of its own signature gives that is not a release's (not
    /// read at all, no team, signed otherwise) ends the start, and no directory and no socket of it is made.
    #[test]
    fn release_build_never_takes_the_development_form() {
        use crate::code_identity::Why;
        let fixed = || crate::package_form::Fixed {
            holder: "org.example.pledge.holder".into(),
            dialog: PathBuf::from("/usr/local/libexec/pledge/pledge-dialog"),
        };
        let unsigned = Direct { name: "/usr/local/bin/pledge".into(), worth: Err(Why::NotSigned) };
        let other = Direct { name: "signed:TEAMTEAM01:de.example.other".into(), worth: Ok(()) };
        for (own, why) in [
            (None, "could not be read"),
            (Some(unsigned), "does not read as a release's"),
            (Some(other), "does not read as a release's"),
        ] {
            let dir = TestDir::new("serve-release-form");
            let config = Config {
                paths: Paths { state: dir.path().join("state"), sockets: dir.path().join("run") },
                holder_program: PathBuf::from("/nonexistent/pledge"),
                known_hosts: Vec::new(),
                dialogs: Arc::new(crate::dialog::Scripted::new([])),
                program_owner: Owner::Root,
            };
            let said = run_as(config, Some(fixed()), own.as_ref()).expect_err("does not serve").to_string();
            assert!(said.contains("its own code signature") && said.contains(why), "{said}");
            assert!(!dir.path().join("run").exists() && !dir.path().join("state").exists());
        }
    }

    #[test]
    fn a_socket_is_bound_private_and_a_live_one_is_not_replaced() {
        let dir = TestDir::new("serve-bind");
        let path = dir.path().join("agent.sock");
        let listener = bind_socket(&path).expect("bound");
        assert_eq!(fs::metadata(&path).expect("meta").permissions().mode() & 0o777, 0o600);
        assert!(matches!(bind_socket(&path), Err(Error::Locked(_))));
        drop(listener);
        // A stale one is replaced. Not the listener just closed, which a program another test is starting may still
        // hold open.
        fs::remove_file(&path).expect("removed");
        p_ermit::testing::dead_socket(&path).expect("a dead socket");
        bind_socket(&path).expect("a stale socket is replaced");
    }

    fn own_group_name() -> String {
        // SAFETY: getgid has no preconditions; the name is copied at once, on one thread.
        let name = unsafe {
            libc::getgrgid(libc::getgid())
                .as_ref()
                .map(|entry| std::ffi::CStr::from_ptr(entry.gr_name).to_string_lossy().into_owned())
        };
        name.expect("the user's group has a name")
    }

    #[test]
    fn service_sock_is_0600_in_0700_without_a_group_and_0660_in_0710_with_one() {
        let dir = TestDir::new("serve-door");
        let paths = Paths { state: dir.path().join("state"), sockets: dir.path().join("run") };
        ensure_socket_dir(&paths.sockets, false).expect("dir");
        let _plain = bind_service_socket(&paths, None).expect("bound");
        let mode = |path: &Path| fs::metadata(path).expect("meta").permissions().mode() & 0o777;
        assert_eq!((mode(&paths.sockets), mode(&paths.service_socket())), (0o700, 0o600));
        drop(_plain);

        let grouped = Paths { state: dir.path().join("state"), sockets: dir.path().join("run2") };
        ensure_socket_dir(&grouped.sockets, true).expect("dir");
        let _listener = bind_service_socket(&grouped, Some(&own_group_name())).expect("bound with a group");
        assert_eq!((mode(&grouped.sockets), mode(&grouped.service_socket())), (0o710, 0o660));
        ensure_socket_dir(&grouped.sockets, true).expect("0710 is accepted when a group is set (a restart)");
        assert!(ensure_socket_dir(&grouped.sockets, false).is_err(), "and not when none is");
        assert!(matches!(
            bind_service_socket(&grouped, Some("no-such-group-here")),
            Err(Error::Locked(_) | Error::Refused(_))
        ));
    }

    #[test]
    fn service_sock_drops_a_connection_whose_peer_cannot_be_read_and_takes_any_other_user_that_can() {
        let dir = TestDir::new("serve-service-peer");
        let file = fs::File::create(dir.path().join("not-a-socket")).expect("file");
        let mut throttle = throttle();
        assert!(
            admitted(&file, &Policy::AnyReadable, "service socket", &mut throttle).is_none(),
            "no request is handled"
        );
        let (a, _b) = UnixStream::pair().expect("pair");
        let peer =
            admitted(&a, &Policy::AnyReadable, "service socket", &mut throttle).expect("a readable peer is taken");
        assert_eq!(
            peer.uid(),
            own_uid(),
            "a service under another account would be taken too: the door is the file mode"
        );
    }

    #[test]
    fn a_peer_that_cannot_be_read_is_reported_and_not_accepted() {
        // A regular file is not a socket: asking it for peer credentials fails.
        let dir = TestDir::new("serve-peer");
        let file = fs::File::create(dir.path().join("not-a-socket")).expect("file");
        let why = p_act::peer::admit(&file, &Policy::OwnUser).expect_err("not readable").message("SSH agent socket");
        assert!(why.starts_with("SSH agent socket: could not read the peer's credentials"), "{why}");
        assert!(why.ends_with("the connection was dropped"), "{why}");
        // A socket pair's peer is this very process: accepted.
        let (a, _b) = UnixStream::pair().expect("pair");
        assert!(p_act::peer::admit(&a, &Policy::OwnUser).is_ok());
    }

    #[test]
    fn a_file_that_is_not_a_socket_is_left_alone() {
        let dir = TestDir::new("serve-file");
        let path = dir.path().join("agent.sock");
        fs::write(&path, "x").expect("write");
        assert!(matches!(bind_socket(&path), Err(Error::Unsafe { .. })));
        assert!(path.exists());
    }
}
