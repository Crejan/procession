//! `/etc/p-usher.toml`. Every key is optional.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Deserializer};

use crate::accounts::{Accounts, IdRef};
use crate::cpuset::CpuSet;
use crate::decide::Exemptions;
use crate::engine::{NotifySwitches, Settings};
use crate::model::Mode;
use crate::notify::Notifier;
use crate::notify::prometheus::PrometheusTextfile;
use crate::watchdog::{CpuChoice, WatchdogSettings};

pub const DEFAULT_PATH: &str = "/etc/p-usher.toml";

/// First wait after a failed `sched_setaffinity`; doubles up to `BACKOFF_MAX`.
const BACKOFF_INITIAL: Duration = Duration::from_secs(10);
const BACKOFF_MAX: Duration = Duration::from_secs(600);

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub mode: Mode,
    #[serde(deserialize_with = "duration")]
    pub interval: Duration,
    #[serde(deserialize_with = "cpu_list")]
    pub allowed_cpus: Option<CpuSet>,
    pub move_target: Option<u32>,
    pub exempt_users: Vec<IdRef>,
    pub exempt_groups: Vec<IdRef>,
    pub exempt_comm: Vec<String>,
    #[serde(deserialize_with = "duration")]
    pub notify_throttle: Duration,
    #[serde(rename = "self")]
    pub self_protection: SelfProtection,
    pub notify: NotifySwitches,
    pub prometheus: Option<PrometheusConfig>,
    pub email: Option<EmailConfig>,
    pub watchdog: WatchdogConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::Enforce,
            interval: Duration::from_secs(1),
            allowed_cpus: None,
            move_target: None,
            exempt_users: Vec::new(),
            exempt_groups: Vec::new(),
            exempt_comm: Vec::new(),
            notify_throttle: Duration::from_secs(3600),
            self_protection: SelfProtection::default(),
            notify: NotifySwitches::default(),
            prometheus: None,
            email: None,
            watchdog: WatchdogConfig::default(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SelfProtection {
    /// `SCHED_FIFO` priority of the daemon; 0 leaves it at `SCHED_OTHER`.
    pub priority: u8,
    pub mlockall: bool,
    /// Pin the daemon to the first housekeeping CPU.
    pub pin: bool,
}

impl Default for SelfProtection {
    fn default() -> Self {
        Self { priority: 95, mlockall: true, pin: true }
    }
}

/// `[watchdog]`.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WatchdogConfig {
    pub enabled: bool,
    #[serde(deserialize_with = "cpu_choice")]
    pub canary_cpus: CpuChoice,
    #[serde(deserialize_with = "duration")]
    pub canary_interval: Duration,
    #[serde(deserialize_with = "duration")]
    pub check_interval: Duration,
    #[serde(deserialize_with = "duration")]
    pub starvation_warn: Duration,
    #[serde(deserialize_with = "duration")]
    pub starvation_act: Duration,
    pub irq_warn_percent: u8,
    pub irq_act_percent: u8,
    #[serde(deserialize_with = "duration")]
    pub cooldown: Duration,
    pub demote: bool,
    pub irq_move: bool,
    pub irq_target: Option<u32>,
    /// Group that may use the control socket besides root.
    pub control_group: Option<String>,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            canary_cpus: CpuChoice::Housekeeping,
            canary_interval: Duration::from_millis(100),
            check_interval: Duration::from_millis(500),
            starvation_warn: Duration::from_secs(2),
            starvation_act: Duration::from_secs(5),
            irq_warn_percent: 60,
            irq_act_percent: 80,
            cooldown: Duration::from_secs(5),
            demote: true,
            irq_move: false,
            irq_target: None,
            control_group: None,
        }
    }
}

impl WatchdogConfig {
    fn validate(&self) -> Result<()> {
        for (name, d) in [("canary_interval", self.canary_interval), ("check_interval", self.check_interval)] {
            if d.is_zero() {
                bail!("watchdog.{name} must be positive");
            }
        }
        if self.canary_interval >= self.starvation_warn {
            bail!("watchdog.canary_interval must be shorter than starvation_warn");
        }
        if self.starvation_warn > self.starvation_act {
            bail!("watchdog.starvation_warn must not be longer than starvation_act");
        }
        if self.irq_act_percent > 100 || self.irq_warn_percent > self.irq_act_percent {
            bail!("watchdog: irq_warn_percent <= irq_act_percent <= 100");
        }
        if self.irq_move && self.irq_target.is_none() {
            bail!("watchdog.irq_move needs irq_target (the default target is not decided yet)");
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrometheusConfig {
    pub dir: PathBuf,
    #[serde(deserialize_with = "duration")]
    pub retain: Duration,
}

impl Default for PrometheusConfig {
    fn default() -> Self {
        Self { dir: "/var/lib/node_exporter".into(), retain: Duration::from_secs(15 * 60) }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmailConfig {
    /// `host[:port]`, port 25 by default.
    pub relay: String,
    pub from: String,
    /// Template, `{user}` is replaced by the user name.
    pub recipient: Option<String>,
    pub users: HashMap<String, String>,
    pub admin: Option<String>,
    pub functional_users: Vec<String>,
    pub functional_groups: Vec<String>,
    pub help_url: Option<String>,
    pub starttls: bool,
    pub username: Option<String>,
    pub password_file: Option<PathBuf>,
}

fn duration<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
    let s = String::deserialize(d)?;
    humantime::parse_duration(&s).map_err(serde::de::Error::custom)
}

fn cpu_choice<'de, D: Deserializer<'de>>(d: D) -> Result<CpuChoice, D::Error> {
    String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
}

fn cpu_list<'de, D: Deserializer<'de>>(d: D) -> Result<Option<CpuSet>, D::Error> {
    let s = String::deserialize(d)?;
    CpuSet::parse_list(&s).map(Some).map_err(serde::de::Error::custom)
}

impl Config {
    pub fn parse(s: &str) -> Result<Self> {
        let cfg: Self = toml::from_str(s)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Loads `path`. A missing file is fine unless it was named explicitly. The file is read by
    /// `p_ermit`: a regular file, owned by root or the running user, not writable by group or others,
    /// at most 1 MiB, no byte order mark; errors never print a line of the file.
    pub fn load(path: &Path, explicit: bool) -> Result<Self> {
        let cfg: Option<Self> = if explicit {
            Some(p_ermit::settings::read_toml(path))
        } else {
            p_ermit::settings::read_toml_optional(path).transpose()
        }
        .transpose()
        .with_context(|| format!("reading {}", path.display()))?;
        match cfg {
            Some(cfg) => {
                cfg.validate().with_context(|| format!("in {}", path.display()))?;
                Ok(cfg)
            }
            None => Ok(Self::default()),
        }
    }

    fn validate(&self) -> Result<()> {
        if self.interval.is_zero() {
            bail!("interval must be positive");
        }
        self.watchdog.validate()?;
        if let Some(e) = &self.email {
            if e.relay.is_empty() || e.from.is_empty() {
                bail!("[email] needs relay and from");
            }
            if e.recipient.is_none() && e.users.is_empty() && e.admin.is_none() {
                bail!("[email] needs recipient, [email.users] or admin");
            }
        }
        Ok(())
    }

    /// The engine settings; resolves user and group names.
    pub fn settings(&self, host: String, accounts: &dyn Accounts) -> Result<Settings> {
        let mut uids: std::collections::HashSet<u32> = [0].into();
        for u in &self.exempt_users {
            uids.insert(u.uid(accounts).context("exempt_users")?);
        }
        let gids =
            self.exempt_groups.iter().map(|g| g.gid(accounts)).collect::<Result<_>>().context("exempt_groups")?;
        let comm = self
            .exempt_comm
            .iter()
            .map(|r| Regex::new(r).with_context(|| format!("exempt_comm {r:?}")))
            .collect::<Result<_>>()?;
        Ok(Settings {
            host,
            mode: self.mode,
            allowed_override: self.allowed_cpus.clone(),
            move_target: self.move_target,
            exemptions: Exemptions { uids, gids, comm },
            notify: self.notify.clone(),
            notify_throttle: self.notify_throttle,
            backoff_initial: BACKOFF_INITIAL,
            backoff_max: BACKOFF_MAX,
        })
    }

    /// The watchdog settings, with the exemptions of `settings`.
    pub fn watchdog_settings(&self, settings: &Settings, ticks_per_second: u64) -> WatchdogSettings {
        let w = &self.watchdog;
        WatchdogSettings {
            host: settings.host.clone(),
            mode: self.mode,
            starvation_warn: w.starvation_warn,
            starvation_act: w.starvation_act,
            irq_warn_percent: w.irq_warn_percent.into(),
            irq_act_percent: w.irq_act_percent.into(),
            cooldown: w.cooldown,
            demote: w.demote,
            irq_move: w.irq_move,
            irq_target: w.irq_target,
            ticks_per_second,
            exemptions: settings.exemptions.clone(),
        }
    }

    /// The gid of `watchdog.control_group`.
    pub fn control_gid(&self, accounts: &dyn Accounts) -> Result<Option<u32>> {
        self.watchdog
            .control_group
            .as_ref()
            .map(|g| IdRef::Name(g.clone()).gid(accounts).context("watchdog.control_group"))
            .transpose()
    }

    pub fn notifiers(&self, accounts: &dyn Accounts) -> Result<Vec<Box<dyn Notifier>>> {
        let mut out: Vec<Box<dyn Notifier>> = Vec::new();
        if let Some(p) = &self.prometheus {
            if !p.dir.is_dir() {
                log_warn!("prometheus.dir {} does not exist (yet)", p.dir.display());
            }
            out.push(Box::new(PrometheusTextfile::new(&p.dir, p.retain)));
        }
        if let Some(e) = &self.email {
            out.push(email_notifier(e, accounts)?);
        }
        Ok(out)
    }
}

#[cfg(feature = "email")]
fn email_notifier(cfg: &EmailConfig, accounts: &dyn Accounts) -> Result<Box<dyn Notifier>> {
    use crate::notify::email::{EmailNotifier, Recipients, SmtpMailer};
    let recipients = Recipients::from_config(cfg, accounts)?;
    let mailer = SmtpMailer::new(cfg)?;
    Ok(Box::new(EmailNotifier::new(recipients, cfg.help_url.clone(), Box::new(mailer))?))
}

#[cfg(not(feature = "email"))]
fn email_notifier(_: &EmailConfig, _: &dyn Accounts) -> Result<Box<dyn Notifier>> {
    bail!("[email] is configured but p-usher was built without the `email` feature")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::StaticAccounts;

    fn file(mode: u32, text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("p-usher.toml");
        std::fs::write(&p, text).unwrap();
        // Set the mode, do not lean on the umask.
        std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
        (d, p)
    }

    #[test]
    fn load_reads_a_checked_file_and_treats_a_missing_default_as_defaults() {
        let (_d, p) = file(0o644, "interval = \"5s\"\n");
        assert_eq!(Config::load(&p, true).unwrap().interval, std::time::Duration::from_secs(5));
        let missing = p.with_file_name("none.toml");
        assert!(Config::load(&missing, false).is_ok(), "a missing default file is fine");
        assert!(Config::load(&missing, true).is_err(), "a missing named file is not");
    }

    #[test]
    fn load_refuses_what_was_read_before() {
        for (mode, text, why) in [
            (0o664, "", "group-writable"),
            (0o666, "", "world-writable"),
            (0o644, "\u{feff}interval = \"5s\"\n", "byte order mark"),
            (0o644, "unknown_key = 1\n", "unknown key"),
            (0o644, "interval = \"0s\"\n", "invalid value"),
        ] {
            let (_d, p) = file(mode, text);
            assert!(Config::load(&p, true).is_err(), "{why}");
        }
        let d = tempfile::tempdir().unwrap();
        assert!(Config::load(d.path(), true).is_err(), "a directory");
        let (_d, big) = file(0o644, &format!("# {}\n", "x".repeat(1 << 20)));
        assert!(Config::load(&big, true).is_err(), "over 1 MiB");
    }

    #[test]
    fn an_error_does_not_print_the_offending_line() {
        let (_d, p) = file(0o644, "interval = \"secret-value-xyz\"\n");
        let e = format!("{:#}", Config::load(&p, true).unwrap_err());
        assert!(!e.contains("secret-value-xyz"), "{e}");
    }

    #[test]
    fn empty_file_gives_defaults() {
        let c = Config::parse("").unwrap();
        assert_eq!(c.mode, Mode::Enforce);
        assert_eq!(c.interval, Duration::from_secs(1));
        assert_eq!(c.notify_throttle, Duration::from_secs(3600));
        assert_eq!(c.self_protection.priority, 95);
        assert!(c.notify.restrict && c.notify.r#move && c.notify.failed);
        assert!(c.prometheus.is_none() && c.email.is_none());
    }

    #[test]
    fn shipped_example_parses() {
        let c = Config::parse(include_str!("../contrib/p-usher.toml")).unwrap();
        let p = c.prometheus.unwrap();
        assert_eq!(p.dir, PathBuf::from("/var/lib/node_exporter"));
        assert_eq!(p.retain, Duration::from_secs(900));
    }

    #[test]
    fn full_config() {
        let c = Config::parse(
            r#"
            mode = "report"
            interval = "500ms"
            allowed_cpus = "8-15"
            move_target = 9
            exempt_users = ["alice", 1234]
            exempt_groups = ["rt"]
            exempt_comm = ["^ptp4l$"]
            [notify]
            restrict = false
            [email]
            relay = "mail.example.org:587"
            from = "p-usher@example.org"
            recipient = "{user}@example.org"
            admin = "admin@example.org"
            functional_groups = ["svc"]
            [email.users]
            bob = "robert@example.org"
            "#,
        )
        .unwrap();
        assert_eq!(c.mode, Mode::Report);
        assert_eq!(c.allowed_cpus.as_ref().unwrap().to_string(), "8-15");
        assert!(!c.notify.restrict && c.notify.r#move);
        assert_eq!(c.email.as_ref().unwrap().users["bob"], "robert@example.org");

        let accounts =
            StaticAccounts { users: [(1000, "alice".to_string())].into(), groups: [("rt".to_string(), 77)].into() };
        let s = c.settings("h".into(), &accounts).unwrap();
        assert_eq!(s.exemptions.uids, [0, 1000, 1234].into());
        assert_eq!(s.exemptions.gids, [77].into());
        assert_eq!(s.move_target, Some(9));
    }

    #[test]
    fn p_roc_reads_allowed_cpus_and_mode_as_p_usher_does() {
        let example = include_str!("../contrib/p-usher.toml");
        let full = "mode = \"report\"\nallowed_cpus = \"8-15\"\nexempt_users = [1234]\n[notify]\nrestrict = false\n\
                    [email]\nrelay = \"r\"\nfrom = \"f@x\"\nadmin = \"a@x\"\n[email.users]\nbob = \"b@x\"\n";
        for text in [
            "",
            example,
            full,
            "allowed_cpus = \"0,2-3\"\n",
            "allowed_cpus = \"\"\n",
            "allowed_cpus = \"8-\"\n",
            "allowed_cpus = \"15-8\"\n",
            "allowed_cpus = 8\n",
            "mode = \"off\"\n",
        ] {
            let (_d, p) = file(0o644, text);
            let ours = Config::load(&p, true);
            let theirs = p_ermit::settings::read_toml::<p_roc::usher::Keys>(&p);
            assert_eq!(ours.is_ok(), theirs.is_ok(), "{text:?}");
            if let (Ok(ours), Ok(theirs)) = (ours, theirs) {
                assert_eq!(ours.allowed_cpus, theirs.allowed_cpus, "{text:?}");
                let their_mode = theirs.mode.map(|m| serde_json::to_string(&m).unwrap());
                let their_mode = their_mode.unwrap_or_else(|| serde_json::to_string(&Mode::default()).unwrap());
                assert_eq!(serde_json::to_string(&ours.mode).unwrap(), their_mode, "{text:?}");
            }
        }
    }

    #[test]
    fn p_roc_reads_allowed_and_mode_from_the_status_file_p_usher_writes() {
        use crate::status::{Snapshot, StatusFile};
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("p-usher")).unwrap();
        let root = p_roc::Root::new("/nonexistent", "/nonexistent", "/nonexistent").with_run(d.path());
        let mut status = StatusFile::new(p_roc::usher::status_path(&root));
        let full = Snapshot {
            mode: Mode::Report,
            allowed: "8-11,14".parse().unwrap(),
            housekeeping: "0-7".parse().unwrap(),
            watched: Some("0-3".parse().unwrap()),
            staleness: [(1, Duration::from_millis(250))].into(),
        };
        for snapshot in [Snapshot::default(), full] {
            status.write(&snapshot).unwrap();
            let theirs = p_roc::usher::from_status(&root).unwrap().unwrap();
            assert_eq!(theirs.cpus, snapshot.allowed);
            assert_eq!(serde_json::to_string(&theirs.mode).unwrap(), serde_json::to_string(&snapshot.mode).unwrap());
        }
    }

    #[test]
    fn rejects_bad_input() {
        for bad in [
            "mode = \"off\"",
            "interval = \"soon\"",
            "interval = \"0s\"",
            "allowed_cpus = \"8-\"",
            "unknown = 1",
            "[email]\nrelay = \"x\"",
            "[email]\nrelay = \"x\"\nfrom = \"a@b\"",
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
        let c = Config::parse("exempt_users = [\"nobody-here\"]").unwrap();
        assert!(c.settings("h".into(), &StaticAccounts::default()).is_err());
        let c = Config::parse("exempt_comm = [\"(\"]").unwrap();
        assert!(c.settings("h".into(), &StaticAccounts::default()).is_err());
    }
}
