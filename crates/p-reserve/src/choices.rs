//! What a person chose through a front end on a Mac, kept in `choices.json` in preserve's state directory: the
//! sources of what is backed up (`doc/adr/what-the-mac-apps-gain-for-the-next-candidate.md`, point 2).
//!
//! The file is the daemon's: 0600, written whole, atomically and synced, by the daemon only. It is read as the settings
//! files are (a regular file of the person, no group or other write bit, at most [`MAX_BYTES`], JSON with no key twice, no
//! member that is not known). It is not the configuration: `p-reserve.toml` stays the person's own file, and a part that
//! it declares is not changed from here.

use std::path::{Path, PathBuf};

use p_reserve_core::textfile::write_atomic;
use serde::{Deserialize, Serialize};

use crate::config::check_name;

/// The file's name, in the state directory.
pub(crate) const FILE_NAME: &str = "choices.json";
/// The most bytes of the file.
pub(crate) const MAX_BYTES: u64 = 64 * 1024;
/// The most sources a Mac backs up.
pub(crate) const MAX_SOURCES: usize = 32;

/// One source the person chose: a name and the directory it stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Chosen {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

/// The file's content: a part that is not there is the person's no choice.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Content {
    #[serde(skip_serializing_if = "Option::is_none")]
    sources: Option<Vec<Chosen>>,
}

/// The person's choices, and where they are kept (`None` in a daemon that keeps none: a test's).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Choices {
    file: Option<PathBuf>,
    /// `None`: the sources are the default's or the file's.
    pub(crate) sources: Option<Vec<Chosen>>,
}

impl Choices {
    /// The choices in `file`, which is not there before the first of them.
    pub(crate) fn open(file: &Path) -> Result<Choices, String> {
        let shown = file.display();
        let bytes = match p_ermit::settings::read_checked(file, MAX_BYTES) {
            Ok(bytes) => bytes,
            Err(p_ermit::settings::SettingsError::NotFound(_)) => {
                return Ok(Choices { file: Some(file.to_owned()), sources: None });
            }
            Err(e) => return Err(format!("{shown} cannot be used: {e}")),
        };
        let value =
            p_ermit::json::parse_slice(&bytes).map_err(|_| format!("{shown} cannot be used: it is not JSON"))?;
        let content: Content = serde_json::from_value(value).map_err(|_| {
            format!("{shown} cannot be used: it holds a member that is not known, or one of the wrong kind")
        })?;
        if let Some(sources) = &content.sources {
            check(sources).map_err(|why| format!("{shown} cannot be used: {why}"))?;
        }
        Ok(Choices { file: Some(file.to_owned()), sources: content.sources })
    }

    /// The choices a daemon over `config` starts with: on a Mac those in its state directory, elsewhere none, since a
    /// host's sources are the configuration's alone.
    pub(crate) fn of(config: &crate::config::Config) -> Result<Choices, String> {
        match &config.from {
            crate::site::Targets::Site(site) => match &site.state {
                Some(state) => Choices::open(&state.join(FILE_NAME)),
                None => Ok(Choices::default()),
            },
            crate::site::Targets::Configured => Ok(Choices::default()),
        }
    }

    /// Keep these choices as they now are. `Err` where the file cannot be written; nothing is then changed in it.
    pub(crate) fn save(&self) -> std::io::Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        if self.sources.is_none() {
            return match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let content = Content { sources: self.sources.clone() };
        let mut bytes = serde_json::to_vec_pretty(&content).map_err(std::io::Error::other)?;
        bytes.push(b'\n');
        write_atomic(file, &bytes, 0o600)
    }
}

/// A list of sources the daemon would take: at most [`MAX_SOURCES`], one at least, names that are names and apart,
/// absolute paths with no `..`.
fn check(sources: &[Chosen]) -> Result<(), String> {
    if sources.is_empty() || sources.len() > MAX_SOURCES {
        return Err(format!("there are one to {MAX_SOURCES} sources"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for source in sources {
        check_name("source", &source.name)?;
        if !seen.insert(&source.name) {
            return Err("two sources have the same name".to_owned());
        }
        if !source.path.is_absolute() || source.path.components().any(|c| c == std::path::Component::ParentDir) {
            return Err("a source's path is absolute and has no `..`".to_owned());
        }
    }
    Ok(())
}

/// A short word for the state of a part, for its `revision`: 64-bit FNV-1a of what the part is made of, in hex. It says
/// whether the part is the one a front end saw, nothing else.
pub(crate) fn word(parts: &[&[u8]]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.iter().chain(&[0xff]) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}
