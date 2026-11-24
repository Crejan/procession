//! `/run/p-usher/state.json`: mode, the CPU sets, the canaries' staleness and the last events,
//! replaced atomically (temp file and rename) whenever it changes. Read by p-layer.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::control::millis;
use crate::cpuset::CpuSet;
use crate::event::Event;
use crate::model::Mode;

pub const PATH: &str = "/run/p-usher/state.json";

/// How many events the file keeps.
pub const EVENTS_KEPT: usize = 100;

/// The state besides the events.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub mode: Mode,
    pub allowed: CpuSet,
    pub housekeeping: CpuSet,
    /// `None` without the watchdog.
    pub watched: Option<CpuSet>,
    pub staleness: BTreeMap<u32, Duration>,
}

#[derive(Serialize)]
struct State<'a> {
    mode: Mode,
    allowed: &'a CpuSet,
    housekeeping: &'a CpuSet,
    #[serde(skip_serializing_if = "Option::is_none")]
    watched: Option<&'a CpuSet>,
    /// Seconds per CPU.
    staleness: BTreeMap<u32, f64>,
    /// Oldest first.
    events: &'a VecDeque<Event>,
}

pub struct StatusFile {
    path: PathBuf,
    events: VecDeque<Event>,
    written: Option<String>,
}

impl StatusFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), events: VecDeque::with_capacity(EVENTS_KEPT), written: None }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn push(&mut self, ev: Event) {
        if self.events.len() == EVENTS_KEPT {
            self.events.pop_front();
        }
        self.events.push_back(ev);
    }

    pub fn render(&self, s: &Snapshot) -> Result<String> {
        let state = State {
            mode: s.mode,
            allowed: &s.allowed,
            housekeeping: &s.housekeeping,
            watched: s.watched.as_ref(),
            staleness: s.staleness.iter().map(|(c, d)| (*c, millis(*d))).collect(),
            events: &self.events,
        };
        Ok(serde_json::to_string_pretty(&state)? + "\n")
    }

    /// Writes the file if its content changed; true if it was written.
    pub fn write(&mut self, s: &Snapshot) -> Result<bool> {
        let text = self.render(s)?;
        if self.written.as_ref() == Some(&text) {
            return Ok(false);
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, &text).with_context(|| format!("writing {}", tmp.display()))?;
        // Other tools, also unprivileged ones, read the file; the umask does not decide that.
        fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o644))
            .with_context(|| format!("setting the mode of {}", tmp.display()))?;
        fs::rename(&tmp, &self.path).with_context(|| format!("renaming to {}", self.path.display()))?;
        self.written = Some(text);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_status_file_is_readable_by_every_user_whatever_the_umask() {
        let d = tempfile::tempdir().unwrap();
        let mut status = StatusFile::new(d.path().join("state.json"));
        status.write(&Snapshot::default()).unwrap();
        assert_eq!(fs::metadata(status.path()).unwrap().permissions().mode() & 0o777, 0o644);
    }
}
