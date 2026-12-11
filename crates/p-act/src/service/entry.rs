//! How a service enters itself in the broker's list of services (`doc/approval-formats.md`, section 13): the settings,
//! the entry made and checked from what is on disk, and a thread that sends it.
//!
//! The entry is sent at the start, and again whenever the service's certificate or its host's has changed. Both files are
//! looked at every [`LOOK_EVERY`], as the listener's TLS pair is. An attempt that did not reach the broker, or that the
//! broker told to come later, is made again after [`AGAIN_UNREACHED`]; one that was refused after [`AGAIN_REFUSED`], or
//! when a file has changed. **Only an entry that verifies here is sent**: the broker's answer to a bad one is one word.
//!
//! The thread is the service's own and nothing waits for it. A failure is a line in the log (a new one at once, the same
//! one at most every [`SAY_AGAIN`]) and stands in a file beside the used identifiers, for the service's `status`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::broker::{EntryAnswer, EntryMessage, NotKeptReason};
use crate::exchange::ErrorCode;
use crate::object::{Object, check_bytes};
use crate::service::broker_link::BrokerLink;
use crate::service::catalogue::{ToolSpec, narrowable};
use crate::service::settings::{Settings, SettingsError, certificate_path, refused};
use crate::service_entry::{EntryFault, HostTrust, ServiceEntry, is_service_url};
use crate::sign::{SignError, Signer};
use crate::{Narrowable, ServiceId, Timestamp};

/// The members of a service's file for its entry, both or neither: the URL agents reach the service at, and the path of
/// the host's SSH host certificate. A service whose file has them tests that it has these.
pub const ENTRY_MEMBERS: [&str; 2] = ["url", "host_cert"];

/// How often the two certificates are looked at.
pub const LOOK_EVERY: Duration = Duration::from_secs(60);
/// After an attempt that did not reach the broker, or that it told to come later.
pub const AGAIN_UNREACHED: i64 = 60;
/// After an attempt that was refused. The site's own state may change it (a host that is not in the site file yet).
pub const AGAIN_REFUSED: i64 = 600;
/// The same failure is said again after this long.
pub const SAY_AGAIN: i64 = 3600;

/// The file in `used_dir` that says how the last attempt ended.
const STATE_FILE: &str = "broker-entry.json";
const MAX_FILE_BYTES: u64 = 16 * 1024;

/// What a service is set up with for its entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntrySettings {
    url: String,
    host_cert: PathBuf,
}

impl EntrySettings {
    /// The settings for the service's members `url` and `host_cert`: `None` for a service that has neither and enters
    /// itself nowhere. The files are read when an entry is made, not here.
    ///
    /// # Errors
    /// One without the other, or the member that breaks a rule; never the value.
    pub fn configured(url: Option<&str>, host_cert: Option<&Path>) -> Result<Option<EntrySettings>, SettingsError> {
        match (url, host_cert) {
            (None, None) => Ok(None),
            (Some(_), None) => Err(refused("host_cert", "url is given and needs it: both or neither")),
            (None, Some(_)) => Err(refused("url", "host_cert is given and needs it: both or neither")),
            (Some(url), Some(_)) if !is_service_url(url) => Err(refused("url", "not an https URL of a DNS name")),
            (Some(_), Some(path)) if !path.is_absolute() => Err(refused("host_cert", "not an absolute path")),
            (Some(url), Some(path)) => Ok(Some(EntrySettings { url: url.to_owned(), host_cert: path.to_path_buf() })),
        }
    }
}

/// The two certificates an entry depends on, as they are on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Certificates {
    service: String,
    /// `<type> <base64>`.
    host: String,
}

/// A service that can enter itself: what its entry is made of.
#[derive(Debug, Clone)]
pub struct Entrant {
    settings: EntrySettings,
    service: ServiceId,
    service_key: PathBuf,
    narrowable: Narrowable,
}

impl Entrant {
    /// The service `name`, set up as `service` says, with the catalogue `tools` ([`crate::service::Actions::catalogue`],
    /// checked): the entry names the positions of it a delegation may narrow.
    #[must_use]
    pub fn new(settings: EntrySettings, service: &Settings, name: &str, tools: &[ToolSpec]) -> Entrant {
        Entrant {
            settings,
            service: ServiceId { host: service.host().to_owned(), name: name.to_owned() },
            service_key: service.service_key().to_path_buf(),
            narrowable: narrowable(tools),
        }
    }

    fn certificates(&self) -> Result<Certificates, String> {
        let path = certificate_path(&self.service_key);
        let service = std::fs::read_to_string(&path).map_err(|e| format!("{}: {}", path.display(), e.kind()))?;
        let bytes = p_ermit::settings::read_checked(&self.settings.host_cert, MAX_FILE_BYTES)
            .map_err(|e| format!("host_cert: cannot be read: {e}"))?;
        let text = String::from_utf8(bytes).map_err(|_| "host_cert: is not UTF-8 text")?;
        // The file may have a comment; the entry has none.
        match text.trim_end().lines().collect::<Vec<_>>()[..] {
            [line] => Ok(Certificates { service, host: line.split(' ').take(2).collect::<Vec<_>>().join(" ") }),
            _ => Err("host_cert: must hold exactly one certificate line".into()),
        }
    }

    /// The entry as of `now`, made of `certificates` and verified as the broker will, with the key the host's certificate
    /// certifies in place of the one the broker has.
    fn make(&self, certificates: &Certificates, now: Timestamp) -> Result<ServiceEntry, String> {
        let signer = Signer::certified(&self.service_key).map_err(|e| e.to_string())?;
        let (url, host_cert) = (&self.settings.url, &certificates.host);
        let entry = ServiceEntry::compose(&signer, &self.service, url, now, host_cert, &self.narrowable).map_err(
            |e| match e {
                SignError::NotHostCertificate | SignError::NotCertified | SignError::MalformedCertificateLine => {
                    format!("host_cert: {e}")
                }
                other => other.to_string(),
            },
        )?;
        match entry.verify(HostTrust::HostKey(&entry.host_key), None, now) {
            Ok(()) => Ok(entry),
            Err(fault @ EntryFault::Signature(_)) if !fault.is_the_verifiers() => Err(
                "the service's certificate is not one of this service by the key host_cert certifies, or not valid \
                     now"
                .into(),
            ),
            Err(fault) => Err(fault.to_string()),
        }
    }

    /// Whether an entry can be made and would be good, as far as that is known without the broker: for a service's
    /// `check`. Signs one, and sends nothing.
    ///
    /// # Errors
    /// Why not, in words.
    pub fn check(&self, now: Timestamp) -> Result<(), String> {
        self.make(&self.certificates()?, now).map(drop)
    }
}

/// How entering ended the last time, as the service's `status` says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryState {
    /// The broker keeps the entry made at `at`.
    Entered { at: Timestamp },
    /// The last attempt, at `tried`, failed; `entered` is the entry the broker kept before in this run, if it did.
    Failed { why: String, tried: Timestamp, entered: Option<Timestamp> },
}

#[derive(Serialize)]
struct StateWire<'a> {
    schema_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    entered: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tried: Option<String>,
}

impl EntryState {
    /// What the service with this `used_dir` wrote, or `None`: it never tried, or the file cannot be read.
    #[must_use]
    pub fn read(used_dir: &Path) -> Option<EntryState> {
        let bytes = std::fs::read(used_dir.join(STATE_FILE)).ok()?;
        let mut o = Object::parse(check_bytes(&bytes, usize::try_from(MAX_FILE_BYTES).ok()?).ok()?, "").ok()?;
        o.take_schema_version().ok()?;
        let mut time = |name| o.take_optional_string(name).ok()?.map(|t| t.parse().ok());
        let (entered, tried) = (time("entered"), time("tried"));
        let why = o.take_optional_string("why").ok()?;
        o.finish().ok()?;
        match (entered, why, tried) {
            (Some(at), None, None) => Some(EntryState::Entered { at: at? }),
            (entered, Some(why), Some(tried)) => {
                Some(EntryState::Failed { why, tried: tried?, entered: entered.flatten() })
            }
            _ => None,
        }
    }

    fn write(&self, used_dir: &Path) -> std::io::Result<()> {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let (entered, why, tried) = match self {
            EntryState::Entered { at } => (Some(*at), None, None),
            EntryState::Failed { why, tried, entered } => (*entered, Some(why.as_str()), Some(*tried)),
        };
        let text = |t: Timestamp| t.to_string();
        let wire = StateWire { schema_version: 1, entered: entered.map(text), why, tried: tried.map(text) };
        let bytes = serde_json::to_vec(&wire)?;
        let staged = used_dir.join(format!("{STATE_FILE}.new"));
        let _ = std::fs::remove_file(&staged);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&staged)?;
        file.write_all(&bytes)?;
        std::fs::rename(&staged, used_dir.join(STATE_FILE))
    }
}

impl std::fmt::Display for EntryState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EntryState::Entered { at } => write!(f, "in the broker's list of services, with the entry of {at}"),
            EntryState::Failed { why, tried, entered } => {
                write!(f, "NOT entered in the broker's list of services at {tried}: {why}")?;
                entered.map_or(Ok(()), |at| write!(f, "; the entry of {at} stands"))
            }
        }
    }
}

struct Failure {
    why: String,
    again: i64,
}

/// Enters the service in the broker's list, over and over: [`EntrySender::start`].
pub struct EntrySender {
    entrant: Entrant,
    link: BrokerLink,
    used_dir: PathBuf,
    log: Box<dyn Fn(&str) + Send>,
    /// What the entry the broker keeps was made of.
    entered: Option<(Certificates, Timestamp)>,
    /// What the last attempt that failed was made of, when it was made, and when the next one is due.
    tried: Option<(Option<Certificates>, i64, i64)>,
    /// The failures said since the last success, and when.
    said: Vec<(String, i64)>,
}

impl EntrySender {
    /// A sender for `entrant` over `link`. `used_dir` is the service's; the state is written there.
    #[must_use]
    pub fn new(entrant: Entrant, link: BrokerLink, used_dir: &Path, log: Box<dyn Fn(&str) + Send>) -> EntrySender {
        EntrySender {
            entrant,
            link,
            used_dir: used_dir.to_path_buf(),
            log,
            entered: None,
            tried: None,
            said: Vec::new(),
        }
    }

    /// Runs on a thread of its own until the process ends.
    ///
    /// # Errors
    /// The thread cannot be made.
    pub fn start(mut self) -> std::io::Result<()> {
        let work = move || {
            loop {
                if let Some(now) = Timestamp::now() {
                    self.step(now);
                }
                std::thread::sleep(LOOK_EVERY);
            }
        };
        std::thread::Builder::new().name("service-entry".into()).spawn(work).map(drop)
    }

    /// One look at the certificates, and an attempt if one is due at `now`.
    pub fn step(&mut self, now: Timestamp) {
        let certificates = self.entrant.certificates();
        let found = certificates.as_ref().ok();
        if let Some((made_of, at)) = &self.entered
            && found == Some(made_of)
        {
            // What the broker keeps is what is on disk, again if it was not in between.
            let at = *at;
            if self.tried.take().is_some() {
                self.write(&EntryState::Entered { at }, now);
            }
            return;
        }
        if let Some((made_of, at, next)) = &self.tried
            && found == made_of.as_ref()
            // A clock that was set back does not put the next attempt off.
            && (*at..*next).contains(&now.unix())
        {
            return;
        }
        let outcome = match &certificates {
            Ok(found) => self.attempt(found, now),
            Err(why) => Err(Failure { why: why.clone(), again: AGAIN_REFUSED }),
        };
        let state = match outcome {
            Ok(at) => {
                (self.log)(&format!("in the broker's list of services, with the entry of {at}"));
                self.entered = certificates.ok().map(|made_of| (made_of, at));
                self.tried = None;
                self.said.clear();
                EntryState::Entered { at }
            }
            Err(Failure { why, again }) => {
                self.tried = Some((certificates.ok(), now.unix(), now.unix().saturating_add(again)));
                self.say(&why, now);
                EntryState::Failed { why, tried: now, entered: self.entered.as_ref().map(|(_, at)| *at) }
            }
        };
        self.write(&state, now);
    }

    fn write(&mut self, state: &EntryState, now: Timestamp) {
        if let Err(e) = state.write(&self.used_dir) {
            self.say(&format!("the state for `status` cannot be written: {}", e.kind()), now);
        }
    }

    fn say(&mut self, why: &str, now: Timestamp) {
        self.said.retain(|(_, at)| (*at..at.saturating_add(SAY_AGAIN)).contains(&now.unix()));
        if self.said.iter().all(|(said, _)| said != why) {
            (self.log)(&format!("NOT entered in the broker's list of services: {why}"));
            self.said.push((why.to_owned(), now.unix()));
        }
    }

    fn attempt(&self, certificates: &Certificates, now: Timestamp) -> Result<Timestamp, Failure> {
        let refused = |why| Failure { why, again: AGAIN_REFUSED };
        let later = |why| Failure { why, again: AGAIN_UNREACHED };
        let entry = self.entrant.make(certificates, now).map_err(refused)?;
        match self.link.send_entry(&EntryMessage::of(&entry)) {
            Ok(EntryAnswer::Kept(hash)) if hash == entry.hash() => Ok(entry.at),
            Ok(EntryAnswer::NotKept { entry: hash, reason }) if hash == entry.hash() => {
                let why = format!("the broker refused it: {}", reason.wire());
                Err(match reason {
                    NotKeptReason::Busy | NotKeptReason::TooSoon | NotKeptReason::Unavailable => later(why),
                    _ => refused(why),
                })
            }
            Ok(EntryAnswer::Kept(_) | EntryAnswer::NotKept { .. }) => {
                Err(refused("the broker answered for another entry".into()))
            }
            Ok(EntryAnswer::Error(code)) => {
                let why = format!("the broker ended the connection: {}", code.wire());
                Err(if matches!(code, ErrorCode::Busy | ErrorCode::Timeout) { later(why) } else { refused(why) })
            }
            Err(why) => Err(later(format!("the broker was not reached: {why}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rating::{Damage, Disruption, Exposure, Rating};
    use crate::service::broker_testkit::{Conn, Got, ScriptedBroker};
    use crate::service::{Approver, BrokerParts, ParamSpec, Timing};
    use crate::testing::HANG_GUARD;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};

    fn keygen(args: &[&str]) {
        let out = Command::new("ssh-keygen").args(args).stdin(Stdio::null()).output().expect("ssh-keygen");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    /// A host `a.example` with its certificate on disk and the key and certificate of its service `probe`.
    struct Bench {
        dir: tempfile::TempDir,
        settings: Settings,
        log: Arc<Mutex<Vec<String>>>,
    }

    impl Bench {
        fn new(root: &str) -> Bench {
            let dir = tempfile::tempdir().unwrap();
            for name in ["host", "ssh-ca", "other-host"] {
                keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", dir.path().join(name).to_str().unwrap()]);
            }
            crate::service::setup::run(&dir.path().join("host"), "a.example", &dir.path().join("probe"), "probe")
                .unwrap();
            std::fs::create_dir(dir.path().join("used")).unwrap();
            let ca = std::fs::read_to_string(dir.path().join("ssh-ca.pub")).unwrap();
            let settings = Settings::broker(BrokerParts {
                host: "a.example".into(),
                service_key: dir.path().join("probe/service-key"),
                used_dir: dir.path().join("used"),
                max_waiting: 4,
                address: "broker.test:8443".into(),
                server_name: Some("broker.test".into()),
                tls_root: root.into(),
                site_ca: ca.trim().into(),
            })
            .unwrap();
            let bench = Bench { dir, settings, log: Arc::default() };
            bench.certify_host("host", "a.example", "20200101Z:20990101Z");
            bench
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        /// The host's certificate, replaced: for the key `key`.
        fn certify_host(&self, key: &str, names: &str, validity: &str) {
            let staged = self.path("staged.pub");
            std::fs::copy(self.path(&format!("{key}.pub")), &staged).unwrap();
            let (ca, public) = (self.path("ssh-ca"), staged.to_str().unwrap());
            keygen(&["-q", "-h", "-s", ca.to_str().unwrap(), "-I", "h", "-n", names, "-V", validity, public]);
            use std::os::unix::fs::PermissionsExt as _;
            let made = self.path("staged-cert.pub");
            std::fs::set_permissions(&made, std::fs::Permissions::from_mode(0o644)).unwrap();
            std::fs::rename(made, self.path("host-cert.pub")).unwrap();
        }

        fn entrant(&self) -> Entrant {
            self.entrant_of(&[])
        }

        fn entrant_of(&self, tools: &[ToolSpec]) -> Entrant {
            let url = Some("https://a.home.example:8444/mcp");
            let settings = EntrySettings::configured(url, Some(&self.path("host-cert.pub"))).unwrap().unwrap();
            Entrant::new(settings, &self.settings, "probe", tools)
        }

        fn sender(&self, connector: Connector) -> EntrySender {
            let Approver::Broker(broker) = self.settings.approver() else { panic!("broker") };
            let timing = Timing { io: HANG_GUARD, tick: Duration::from_millis(10), ..Timing::default() };
            // The wait for the broker's answer is on a clock that stands still: the answer is what ends it.
            let still = std::time::Instant::now();
            let link = BrokerLink::with_connector(broker, connector, timing).unwrap().with_monotonic(move || still);
            let log = Arc::clone(&self.log);
            let sink = move |line: &str| log.lock().unwrap().push(line.to_owned());
            EntrySender::new(self.entrant(), link, self.settings.used_dir(), Box::new(sink))
        }

        fn said(&self) -> Vec<String> {
            std::mem::take(&mut self.log.lock().unwrap())
        }

        fn state(&self) -> String {
            EntryState::read(self.settings.used_dir()).map_or_else(|| "none".into(), |s| s.to_string())
        }
    }

    type Connector = Box<dyn Fn() -> std::io::Result<Box<dyn crate::broker_tls::Wire>> + Send + Sync>;

    /// The entry a connection brought.
    fn entry_of(conn: &mut Conn) -> ServiceEntry {
        let Got::Line(line) = conn.read() else { panic!("no line") };
        EntryMessage::parse(line.as_bytes()).expect("a service's message").entry().expect("an entry")
    }

    fn keeping(conn: &mut Conn) {
        let entry = entry_of(conn);
        conn.send(&EntryAnswer::Kept(entry.hash()).encode().unwrap());
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_unix(Timestamp::now().unwrap().unix() + seconds).unwrap()
    }

    #[test]
    fn what_the_broker_said_of_an_entry_before_it_closed_is_read_though_the_entry_could_not_be_written() {
        let (closed, wait) = std::sync::mpsc::channel();
        let broker = ScriptedBroker::start(move |conn: &mut Conn| {
            conn.send(&EntryAnswer::Error(ErrorCode::Busy).encode().unwrap());
            conn.close();
            closed.send(()).unwrap();
        });
        let bench = Bench::new(broker.root_pem());
        let mut sender = bench.sender(broker.connector());
        // The link reads its clock just before the entry goes out: held there until the broker has closed.
        let (still, wait) = (std::time::Instant::now(), Mutex::new(wait));
        let held = std::sync::atomic::AtomicBool::new(false);
        sender.link = sender.link.with_monotonic(move || {
            if !held.swap(true, std::sync::atomic::Ordering::SeqCst) {
                crate::testing::recv("the broker has closed", &wait.lock().unwrap());
            }
            still
        });
        sender.step(at(0));
        let said = bench.said();
        assert!(said.iter().any(|line| line.ends_with("the broker ended the connection: busy")), "{said:?}");
    }

    #[test]
    fn both_settings_or_neither_and_a_url_agents_can_reach() {
        let path = Path::new("/etc/ssh/host-cert.pub");
        let url = "https://a.example:8444/mcp";
        assert_eq!(EntrySettings::configured(None, None), Ok(None));
        assert!(EntrySettings::configured(Some(url), Some(path)).unwrap().is_some());
        let member = |url, path| EntrySettings::configured(url, path).unwrap_err().member();
        assert_eq!(member(Some(url), None), "host_cert");
        assert_eq!(member(None, Some(path)), "url");
        assert_eq!(member(Some(url), Some(Path::new("host-cert.pub"))), "host_cert");
        for bad in ["http://a.example/", "https://127.0.0.1:8444/mcp", "https://10.0.0.1/", "http://127.0.0.1/", "a"] {
            assert_eq!(member(Some(bad), Some(path)), "url", "{bad}");
        }
    }

    #[test]
    fn an_entry_is_sent_once_and_again_when_either_certificate_changed() {
        let broker = ScriptedBroker::start(keeping);
        let bench = Bench::new(broker.root_pem());
        let mut sender = bench.sender(broker.connector());
        sender.step(at(0));
        assert_eq!(broker.connections(), 1);
        assert!(bench.state().starts_with("in the broker's list of services"), "{}", bench.state());
        assert_eq!(bench.said().len(), 1);
        // Nothing changed, whatever time passes.
        sender.step(at(100_000));
        assert_eq!(broker.connections(), 1);
        bench.certify_host("host", "a.example", "20200101Z:20980101Z");
        sender.step(at(1));
        assert_eq!(broker.connections(), 2, "the host's certificate");
        crate::service::setup::run(&bench.path("host"), "a.example", &bench.path("probe"), "probe").unwrap();
        sender.step(at(2));
        sender.step(at(3));
        assert_eq!(broker.connections(), 3, "the service's certificate");
        let entry = EntryMessage::parse(broker.lines(2)[0].as_bytes()).unwrap().entry().unwrap();
        assert_eq!(entry.service.principal(), "probe@a.example");
        assert!(!entry.host_cert_line.contains(" h"), "without the comment of the file");
    }

    /// A tool whose parameters are the positions `positions`, each with whether a delegation may narrow it.
    fn tool(action: &str, positions: &[(&str, bool)]) -> ToolSpec {
        let position = |&(name, narrowable): &(&str, bool)| ParamSpec {
            name: name.into(),
            max_len: 64,
            pattern: None,
            narrowable,
        };
        ToolSpec {
            action: action.into(),
            title: action.into(),
            description: "does it".into(),
            rating: Rating { exposure: Exposure::Open, damage: Damage::None, disruption: Disruption::None },
            host_text: false,
            max_params: positions.len(),
            param_max_len: 64,
            param_pattern: None,
            positions: positions.iter().map(position).collect(),
            min_params: 0,
        }
    }

    #[test]
    fn the_entry_names_each_narrowable_position_of_the_catalogue_with_its_place_in_the_call() {
        let bench = Bench::new(ScriptedBroker::start(keeping).root_pem());
        let tools = [
            tool("mail inbox", &[]),
            tool("mail reply", &[("id", true), ("to", true), ("subject", false), ("body", false)]),
            tool("mail send", &[("note", false), ("to", true)]),
            tool("mail peek", &[("id", false)]),
        ];
        crate::service::catalogue::check_catalogue(&tools).unwrap();
        let made = |entrant: Entrant| entrant.make(&entrant.certificates().unwrap(), at(0)).unwrap();
        let doc = String::from_utf8(made(bench.entrant_of(&tools)).doc).unwrap();
        assert!(doc.ends_with(r#"Z","narrowable":{"mail reply":{"id":0,"to":1},"mail send":{"to":1}}}"#), "{doc}");
        // Nothing to narrow: no member, so a reader from before it takes the entry.
        let doc = String::from_utf8(made(bench.entrant_of(&tools[3..])).doc).unwrap();
        assert!(doc.ends_with(r#"Z"}"#) && !doc.contains("narrowable"), "{doc}");
    }

    #[test]
    fn a_broker_that_is_not_there_is_tried_again_and_said_once() {
        let bench = Bench::new(ScriptedBroker::start(keeping).root_pem());
        let tries = Arc::new(Mutex::new(0));
        let count = Arc::clone(&tries);
        let mut sender = bench.sender(Box::new(move || {
            *count.lock().unwrap() += 1;
            Err(std::io::ErrorKind::ConnectionRefused.into())
        }));
        let start = at(0);
        let after = |s: i64| start.checked_add(s).unwrap();
        sender.step(start);
        assert!(bench.state().contains("NOT entered") && bench.state().contains("not reached"), "{}", bench.state());
        sender.step(after(AGAIN_UNREACHED - 1));
        assert_eq!(*tries.lock().unwrap(), 1);
        for n in 1..=30 {
            sender.step(after(n * AGAIN_UNREACHED));
        }
        assert_eq!(*tries.lock().unwrap(), 31);
        assert_eq!(bench.said().len(), 1, "the same failure is said once");
        sender.step(after(SAY_AGAIN));
        assert_eq!(bench.said().len(), 1, "and again after an hour");
        // A clock that is set back does not put the next attempt off.
        sender.step(after(-10_000));
        assert_eq!(*tries.lock().unwrap(), 33);
    }

    #[test]
    fn a_certificate_that_was_away_for_a_while_is_no_change_and_the_state_says_so() {
        let broker = ScriptedBroker::start(keeping);
        let bench = Bench::new(broker.root_pem());
        let mut sender = bench.sender(broker.connector());
        sender.step(at(0));
        std::fs::rename(bench.path("host-cert.pub"), bench.path("away")).unwrap();
        sender.step(at(60));
        assert!(bench.state().contains("host_cert: cannot be read") && bench.state().contains("stands"));
        std::fs::rename(bench.path("away"), bench.path("host-cert.pub")).unwrap();
        sender.step(at(120));
        assert!(bench.state().starts_with("in the broker's list of services"), "{}", bench.state());
        assert_eq!(broker.connections(), 1);
    }

    #[test]
    fn a_refusal_waits_longer_than_a_broker_that_says_later_and_a_changed_file_waits_for_neither() {
        let script = |conn: &mut Conn| {
            let entry = entry_of(conn).hash();
            let answer = match conn.index {
                0 => EntryAnswer::NotKept { entry, reason: NotKeptReason::BadEntry },
                1 => EntryAnswer::NotKept { entry, reason: NotKeptReason::Busy },
                2 => EntryAnswer::Error(ErrorCode::MalformedLine),
                3 => EntryAnswer::Kept(crate::DocumentHash::of(b"another")),
                _ => EntryAnswer::Kept(entry),
            };
            conn.send(&answer.encode().unwrap());
        };
        let broker = ScriptedBroker::start(script);
        let bench = Bench::new(broker.root_pem());
        let mut sender = bench.sender(broker.connector());
        // One moment, and the seconds after it: how long the steps take is not part of what the sender is told.
        let start = at(0);
        let mut attempt = |after: i64, connections: usize, why: &str| {
            sender.step(start.checked_add(after).unwrap());
            assert_eq!(broker.connections(), connections, "after {after} s");
            assert!(bench.state().contains(why), "{why}: {}", bench.state());
        };
        attempt(0, 1, "bad-entry");
        attempt(AGAIN_REFUSED - 5, 1, "bad-entry");
        attempt(AGAIN_REFUSED + 1, 2, "busy");
        attempt(AGAIN_REFUSED + 1 + AGAIN_UNREACHED + 1, 3, "malformed-line");
        bench.certify_host("host", "a.example", "20200101Z:20980101Z");
        attempt(AGAIN_REFUSED + 1 + AGAIN_UNREACHED + 2, 4, "for another entry");
        attempt(3 * AGAIN_REFUSED, 5, "in the broker's list of services, with");
    }

    #[test]
    fn an_entry_that_would_not_verify_is_not_sent_and_check_says_why() {
        let broker = ScriptedBroker::start(keeping);
        let bench = Bench::new(broker.root_pem());
        assert_eq!(bench.entrant().check(at(0)), Ok(()));
        let mut sender = bench.sender(broker.connector());
        for (key, names, validity, why) in [
            ("other-host", "a.example", "20200101Z:20990101Z", "by the key host_cert certifies"),
            ("host", "b.example", "20200101Z:20990101Z", "does not name the host"),
            ("host", "a.example", "20200101Z:20200102Z", "has expired"),
        ] {
            bench.certify_host(key, names, validity);
            let error = bench.entrant().check(at(0)).unwrap_err();
            assert!(error.contains(why), "{error}");
            sender.step(at(0));
            assert!(bench.state().contains(why), "{}", bench.state());
        }
        std::fs::copy(bench.path("probe/service-key-cert.pub"), bench.path("host-cert.pub")).unwrap();
        assert!(bench.entrant().check(at(0)).unwrap_err().contains("must be a host certificate"));
        std::fs::remove_file(bench.path("host-cert.pub")).unwrap();
        assert!(bench.entrant().check(at(0)).unwrap_err().starts_with("host_cert: cannot be read"));
        assert_eq!(broker.connections(), 0);
        // The identifiers' store does not mind the state file beside them.
        assert_eq!(crate::service::store::UsedStore::new(bench.settings.used_dir()).purge(at(0)), 0);
    }
}
