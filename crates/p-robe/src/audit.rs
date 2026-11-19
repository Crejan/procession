//! The audit line (`p_act::service::audit`: the format and the quoting) with probe's tag and priority, and probe's lock
//! directory. The events and fields of the dispatcher are in `dispatch.rs`.

use std::path::Path;

pub use p_act::service::audit::{Audit, CLIP, FileAudit, clip, line, quote};

/// The tag in syslog.
pub const TAG: &str = "probe";
/// The facility and level in syslog.
pub const PRIORITY: &str = "auth.info";

/// Syslog, through `logger(1)` run by absolute path with an empty environment, tagged `probe`.
#[derive(Debug)]
pub struct Syslog(p_act::service::audit::Syslog);

impl Syslog {
    /// Finds `logger`, as `p_act::service::audit::Syslog::new` does.
    #[must_use]
    pub fn new() -> Self {
        Self(p_act::service::audit::Syslog::new(TAG, PRIORITY))
    }
}

impl Default for Syslog {
    fn default() -> Self {
        Self::new()
    }
}

impl Audit for Syslog {
    fn write(&self, line: &str) -> Result<(), String> {
        self.0.write(line)
    }

    fn describe(&self) -> String {
        self.0.describe()
    }
}

/// An audit sink that remembers, or refuses. For the tests only.
#[cfg(test)]
pub mod fake {
    use super::Audit;
    use std::cell::RefCell;

    #[derive(Debug, Default)]
    pub struct Memory {
        pub lines: RefCell<Vec<String>>,
        /// Refuse every line after this many were written.
        pub fail_after: Option<usize>,
    }

    impl Audit for Memory {
        fn write(&self, line: &str) -> Result<(), String> {
            if self.fail_after.is_some_and(|n| self.lines.borrow().len() >= n) {
                return Err("the sink is down".into());
            }
            self.lines.borrow_mut().push(line.to_string());
            Ok(())
        }

        fn describe(&self) -> String {
            "memory".into()
        }
    }
}

/// Where the state of the dispatcher is kept: the directory with the locks.
#[must_use]
pub fn default_lock_dir() -> &'static Path {
    Path::new("/var/lib/probe/locks")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syslog_is_tagged_probe_at_auth_info() {
        assert_eq!((TAG, PRIORITY), ("probe", "auth.info"));
    }
}
