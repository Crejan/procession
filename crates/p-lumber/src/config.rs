//! `/etc/p-lumber.toml` (`[stat]` and `[[type]]`) and `~/.config/p-lumber/types.toml` (`[[type]]` only). Every key
//! is optional; a missing default file is the default. Both are read by `p_ermit::settings`: a regular file owned by
//! root or the running user, not writable by group or others, no unknown key, no key twice.
//!
//! A service takes the pattern of the first `[[type]]` whose glob matches its name, the person's file before the
//! system's. In a glob `*` does not cross `/`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use globset::{GlobBuilder, GlobMatcher};
use serde::Deserialize;

use crate::error::Error;
use crate::pattern::Pattern;

/// The system file.
pub const SYSTEM_PATH: &str = "/etc/p-lumber.toml";
/// The person's file under `$HOME`.
pub const USER_TYPES: &str = ".config/p-lumber/types.toml";

/// `stat` without `--duration` and without `[stat] duration`.
pub const DEFAULT_DURATION: Duration = Duration::from_secs(10);

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SystemFile {
    stat: StatFile,
    #[serde(rename = "type")]
    types: Vec<TypeEntry>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TypesFile {
    #[serde(rename = "type")]
    types: Vec<TypeEntry>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct StatFile {
    duration: Option<String>,
    cpu: Option<u32>,
    priority: Option<u8>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TypeEntry {
    service: String,
    pattern: String,
}

/// `[stat]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatDefaults {
    /// `duration`.
    pub duration: Option<Duration>,
    /// `cpu`.
    pub cpu: Option<u32>,
    /// `priority`.
    pub priority: Option<u8>,
}

/// One `[[type]]`, compiled.
#[derive(Clone, Debug)]
pub struct TypeRule {
    matcher: GlobMatcher,
    /// The pattern.
    pub pattern: Pattern,
}

/// Both files, checked.
#[derive(Clone, Debug, Default)]
pub struct Config {
    /// `[stat]` of the system file.
    pub stat: StatDefaults,
    /// The person's rules, then the system's.
    pub types: Vec<TypeRule>,
}

/// Which files to read.
#[derive(Clone, Debug, Default)]
pub struct Paths {
    /// `--config`; else [`SYSTEM_PATH`], which may be missing.
    pub system: Option<PathBuf>,
    /// `--types`; else `$HOME/`[`USER_TYPES`], which may be missing.
    pub types: Option<PathBuf>,
}

fn fail(path: &Path, detail: impl Into<String>) -> Error {
    Error::Config { path: path.display().to_string(), detail: detail.into() }
}

fn read<T: for<'de> Deserialize<'de> + Default>(path: &Path, explicit: bool) -> Result<T, Error> {
    if explicit {
        p_ermit::settings::read_toml(path).map_err(|e| fail(path, e.to_string()))
    } else {
        Ok(p_ermit::settings::read_toml_optional(path).map_err(|e| fail(path, e.to_string()))?.unwrap_or_default())
    }
}

fn compile(path: &Path, entries: Vec<TypeEntry>) -> Result<Vec<TypeRule>, Error> {
    entries
        .into_iter()
        .enumerate()
        .map(|(n, e)| {
            let matcher = GlobBuilder::new(&e.service)
                .literal_separator(true)
                .build()
                .map_err(|_| fail(path, format!("[[type]] {}: service is not a valid glob", n + 1)))?
                .compile_matcher();
            let pattern =
                Pattern::parse(&e.pattern).map_err(|err| fail(path, format!("[[type]] {}: pattern: {err}", n + 1)))?;
            Ok(TypeRule { matcher, pattern })
        })
        .collect()
}

impl Config {
    /// Reads and checks both files. An explicit path must exist.
    ///
    /// # Errors
    /// [`Error::Config`] naming the file and the entry, never a value from it.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let (sys_path, sys_explicit) = paths.system.clone().map_or((PathBuf::from(SYSTEM_PATH), false), |p| (p, true));
        let sys: SystemFile = read(&sys_path, sys_explicit)?;
        let user_path = match &paths.types {
            Some(p) => Some((p.clone(), true)),
            None => std::env::var_os("HOME").map(|h| (PathBuf::from(h).join(USER_TYPES), false)),
        };
        let user: TypesFile = match &user_path {
            Some((p, explicit)) => read(p, *explicit)?,
            None => TypesFile::default(),
        };
        let duration = match sys.stat.duration.as_deref() {
            Some(d) => Some(
                humantime::parse_duration(d)
                    .ok()
                    .filter(|d| !d.is_zero())
                    .ok_or_else(|| fail(&sys_path, "[stat] duration: not a positive duration such as \"10s\""))?,
            ),
            None => None,
        };
        if sys.stat.priority.is_some_and(|p| !(1..=99).contains(&p)) {
            return Err(fail(&sys_path, "[stat] priority: not in 1..=99"));
        }
        let mut types = match &user_path {
            Some((p, _)) => compile(p, user.types)?,
            None => Vec::new(),
        };
        types.extend(compile(&sys_path, sys.types)?);
        Ok(Self { stat: StatDefaults { duration, cpu: sys.stat.cpu, priority: sys.stat.priority }, types })
    }

    /// The pattern of the first rule whose glob matches `service`.
    #[must_use]
    pub fn pattern_for(&self, service: &str) -> Option<&Pattern> {
        self.types.iter().find(|r| r.matcher.is_match(service)).map(|r| &r.pattern)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(dir: &Path, name: &str, text: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        p
    }

    #[test]
    fn spec_example_loads_and_the_persons_rule_comes_first() {
        let d = tempfile::tempdir().unwrap();
        let sys = file(
            d.path(),
            "p-lumber.toml",
            "[stat]\nduration = \"10s\"\ncpu = 7\npriority = 80\n\n[[type]]\nservice = \"robot/*/joint_state\"\npattern = \"<seq:Q ts_ns:Q 6d\"\n",
        );
        let types = file(d.path(), "types.toml", "[[type]]\nservice = \"robot/left/*\"\npattern = \"<Q\"\n");
        let c = Config::load(&Paths { system: Some(sys), types: Some(types) }).unwrap();
        assert_eq!(c.stat, StatDefaults { duration: Some(Duration::from_secs(10)), cpu: Some(7), priority: Some(80) });
        assert_eq!(c.pattern_for("robot/left/joint_state").unwrap().size(), 8);
        assert_eq!(c.pattern_for("robot/right/joint_state").unwrap().size(), 64);
        assert!(c.pattern_for("robot/a/b/joint_state").is_none(), "* does not cross /");
    }

    #[test]
    fn bad_entries_are_refused_by_place_not_by_value() {
        let d = tempfile::tempdir().unwrap();
        let none = Some(file(d.path(), "empty.toml", ""));
        let load = |sys: &str| {
            let p = file(d.path(), "s.toml", sys);
            Config::load(&Paths { system: Some(p), types: none.clone() }).unwrap_err().to_string()
        };
        let e =
            load("[[type]]\nservice = \"a\"\npattern = \"<Q\"\n[[type]]\nservice = \"b\"\npattern = \"<SECRETZ\"\n");
        assert!(e.contains("[[type]] 2: pattern: no type letter at byte 1"), "{e}");
        assert!(!e.contains("SECRET"), "{e}");
        assert!(load("[stat]\npriority = 0\n").contains("priority"));
        assert!(load("[stat]\nduration = \"soon\"\n").contains("duration"));
        assert!(load("typo = 1\n").contains("s.toml"), "unknown keys are refused");
        // The person's file has no [stat].
        let t = file(d.path(), "t.toml", "[stat]\ncpu = 1\n");
        assert!(Config::load(&Paths { system: none.clone(), types: Some(t) }).is_err());
    }
}
