//! `/etc/p-layer.toml`. Every key is optional.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use p_ermit::peer::MAX_GROUP_NAME_BYTES;
use serde::{Deserialize, Deserializer};

pub const DEFAULT_PATH: &str = "/etc/p-layer.toml";

/// The shortest `sample_interval` accepted.
pub const MIN_SAMPLE_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The Unix socket of the daemon.
    pub socket: PathBuf,
    /// The read-only TCP listener; off when absent. Loopback only.
    pub listen: Option<SocketAddr>,
    /// Read and checked; nothing uses it before tuning is built.
    pub admin_group: String,
    /// The group whose members may have their own threads changed; absent or empty: nobody. Looked up at every act.
    pub user_group: Option<String>,
    #[serde(deserialize_with = "duration")]
    pub sample_interval: Duration,
    /// Wrappers for `player debug`, in addition to its presets: an id, and the command put in front of the unit's own
    /// (`{out}` is the output file below `$XDG_RUNTIME_DIR/p-layer/`).
    pub debug_wrapper: Vec<DebugWrapper>,
    /// The one account admitted on the change socket; with `change_socket_group`, or neither (no change socket).
    pub change_socket_account: Option<String>,
    /// The group the change socket is given to (0660).
    pub change_socket_group: Option<String>,
}

/// The change socket's file, beside the view socket.
pub const CHANGE_SOCKET_NAME: &str = "change.sock";

/// The change socket's account and group, resolved at start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeAccess {
    /// The only peer admitted.
    pub uid: u32,
    /// The socket's group.
    pub gid: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugWrapper {
    pub id: String,
    pub command: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            socket: "/run/p-layer/p-layer.sock".into(),
            listen: None,
            admin_group: "wheel".into(),
            user_group: None,
            sample_interval: Duration::from_secs(1),
            debug_wrapper: Vec::new(),
            change_socket_account: None,
            change_socket_group: None,
        }
    }
}

fn resolved(
    key: &str,
    what: &str,
    name: &str,
    found: Result<Option<u32>, p_ermit::peer::PeerError>,
) -> Result<u32, String> {
    let shown = p_ermit::text::escape_clipped(name, 64).text;
    match found {
        Ok(Some(0)) => Err(format!("{key}: {shown:?} is id 0; root is never the change socket's {what}")),
        Ok(Some(id)) => Ok(id),
        Ok(None) => Err(format!("{key}: there is no {what} {shown:?}")),
        Err(e) => Err(format!("{key}: cannot look up the {what} {shown:?}: {e}")),
    }
}

/// Whether `name` is fit to be looked up as a group: no NUL, whitespace or ':', at most p-ermit's bound.
fn is_group_name(name: &str) -> bool {
    name.len() <= MAX_GROUP_NAME_BYTES && !name.chars().any(|c| c == '\0' || c == ':' || c.is_whitespace())
}

fn duration<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
    let s = String::deserialize(d)?;
    humantime::parse_duration(&s).map_err(|_| serde::de::Error::custom("not a duration such as \"1s\""))
}

impl Config {
    /// What the keys must satisfy beyond their type.
    ///
    /// # Errors
    /// The key and what is wrong with it; only `sample_interval` names its value.
    pub fn validate(&self) -> Result<(), String> {
        if self.listen.is_some_and(|a| !a.ip().is_loopback()) {
            return Err("listen: only a loopback address; the TCP listener has no peer identity".into());
        }
        if self.user_group().is_some_and(|g| !is_group_name(g)) {
            return Err(format!(
                "user_group: not a group name (no NUL, whitespace or ':', at most {MAX_GROUP_NAME_BYTES} bytes)"
            ));
        }
        if self.sample_interval < MIN_SAMPLE_INTERVAL {
            return Err(format!(
                "sample_interval: {} is under the floor of {}",
                humantime::format_duration(self.sample_interval),
                humantime::format_duration(MIN_SAMPLE_INTERVAL)
            ));
        }
        for (i, w) in self.debug_wrapper.iter().enumerate() {
            let preset = crate::unitfile::PRESETS.iter().any(|(id, _)| *id == w.id);
            if !crate::unitfile::valid_wrapper_id(&w.id)
                || preset
                || self.debug_wrapper[..i].iter().any(|o| o.id == w.id)
            {
                return Err(format!(
                    "debug_wrapper: the id {:?} is not a new name of letters, digits, _ and - (at most 32)",
                    p_ermit::text::escape_clipped(&w.id, 64).text
                ));
            }
            let words = w.command.split(' ').filter(|t| !t.is_empty()).count();
            if words == 0
                || !w.command.starts_with('/')
                || w.command.chars().any(char::is_control)
                || w.command.contains('%')
            {
                return Err(format!(
                    "debug_wrapper {}: the command is an absolute path and its arguments, on one line, without %",
                    w.id
                ));
            }
        }
        match (&self.change_socket_account, &self.change_socket_group) {
            (None, None) => {}
            (Some(_), Some(_)) if self.socket.file_name() == Some(CHANGE_SOCKET_NAME.as_ref()) => {
                return Err(format!("socket: {CHANGE_SOCKET_NAME} is the change socket's name"));
            }
            (Some(_), Some(_)) => {}
            _ => return Err("change_socket_account and change_socket_group: both or neither".into()),
        }
        Ok(())
    }

    /// `user_group` when it names a group; `None` when it is absent or empty.
    #[must_use]
    pub fn user_group(&self) -> Option<&str> {
        self.user_group.as_deref().filter(|g| !g.is_empty())
    }

    /// The change socket's account and group by name from the system's databases, or `None` without the keys.
    /// Can block on a site with a directory service; for the start only.
    ///
    /// # Errors
    /// An unknown name, a failed lookup, uid 0 or gid 0: the key and the name.
    pub fn change_access(&self) -> Result<Option<ChangeAccess>, String> {
        let (Some(account), Some(group)) = (&self.change_socket_account, &self.change_socket_group) else {
            return Ok(None);
        };
        let uid = resolved("change_socket_account", "account", account, p_ermit::peer::account_id(account))?;
        let gid = resolved("change_socket_group", "group", group, p_ermit::peer::group_id(group))?;
        Ok(Some(ChangeAccess { uid, gid }))
    }

    /// Reads and validates the file at `path`. A missing file gives the defaults, unless the path was
    /// given on the command line (`explicit`).
    ///
    /// # Errors
    /// What p-ermit refuses about the file, or [`Config::validate`], prefixed with the path.
    pub fn load(path: &Path, explicit: bool) -> Result<Self, String> {
        let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let cfg = match p_ermit::settings::read_toml_optional::<Self>(path).map_err(|e| at(&e))? {
            Some(cfg) => cfg,
            None if explicit => return Err(at(&"no such file")),
            None => Self::default(),
        };
        cfg.validate().map_err(|e| at(&e))?;
        Ok(cfg)
    }
}
