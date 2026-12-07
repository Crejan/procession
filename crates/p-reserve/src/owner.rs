//! The yes of the device owner, which a Mac asks for before a repository's contents are handed out (the record
//! `what-widens-on-preserves-socket`, point 3): the seam, what a yes is worth and for how long, and what the prompt
//! says. The daemon and the command line (`ls`, `restore`, `check`, `verify`) ask through this one place.
//!
//! macOS draws the prompt (Touch ID, or the login password). Its side is `mac/owner.m`, a small Objective-C part
//! linked into `preserve`. Nothing else answers a prompt: there is no setting, variable or request that says yes.
//! The tests give their own [`Owner`] as a parameter.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// How long a question waits for its answer.
pub(crate) const DEADLINE: Duration = Duration::from_secs(60);
/// How long a yes holds, at most.
pub(crate) const YES_LASTS: Duration = Duration::from_secs(30 * 60);
/// How often a waiting question is looked at.
pub(crate) const POLL: Duration = Duration::from_millis(100);
/// The most characters of a program's path in the prompt.
const PROGRAM_CHARS: usize = 256;

/// A question that is on the screen. Dropping it takes it off.
pub(crate) trait Prompt {
    /// `Some(true)`: the owner authenticated. `Some(false)`: they did not (they cancelled, or macOS could not ask).
    /// `None`: no answer within `wait`.
    fn answer(&mut self, wait: Duration) -> Option<bool>;
}

/// Whoever puts the question to the device owner.
pub(crate) trait Owner: Send + Sync {
    /// Ask, with `reason` as the words of the prompt. Returns at once.
    fn ask(&self, reason: &str) -> Box<dyn Prompt>;
}

/// What handing out a repository's contents takes on a system.
#[derive(Clone)]
// A build for one system makes one of the three; the others are the tests' parameters.
#[allow(dead_code)]
pub(crate) enum Reading {
    /// Another program of the person can read what preserve reads without it: nothing is asked (Linux).
    Free,
    /// The device owner's yes (macOS).
    Asks(Arc<dyn Owner>),
    /// Nobody has judged it: contents are not handed out.
    Never,
}

impl Reading {
    pub(crate) fn of_this_system() -> Reading {
        #[cfg(target_os = "macos")]
        return Reading::Asks(Arc::new(mac::MacOwner));
        #[cfg(not(target_os = "macos"))]
        if cfg!(target_os = "linux") { Reading::Free } else { Reading::Never }
    }
}

/// A yes that was given, by both clocks: the monotonic one stands still while a Mac sleeps, and the wall clock can be
/// set. It holds only while neither says it is old, and not where the wall clock now reads earlier than the yes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Yes {
    at: Instant,
    wall: SystemTime,
}

impl Yes {
    pub(crate) fn given(at: Instant, wall: SystemTime) -> Yes {
        Yes { at, wall }
    }

    pub(crate) fn holds(&self, now: Instant, wall: SystemTime) -> bool {
        now.saturating_duration_since(self.at) < YES_LASTS
            && wall.duration_since(self.wall).is_ok_and(|age| age < YES_LASTS)
    }
}

/// The words of a prompt, which macOS puts after "preserve is trying to": what is asked, of which targets, and the
/// program that asks. The program's path is information for the person and decides nothing; it is shown in the escape
/// form, cut, since whoever starts a program chooses its path. A target's name is a plain word by the configuration's
/// rule.
pub(crate) fn reason(what: &str, targets: &[&str], program: Option<&str>) -> String {
    let program = program
        .map_or_else(|| "unknown".to_owned(), |path| p_reserve_core::text::escape_clipped(path, PROGRAM_CHARS).text);
    format!("{what} in the backups of {} (asked by the program {program})", targets.join(", "))
}

/// Ask `owner` and wait for the answer, at most `deadline`: whether they said yes. For a caller with nothing else to
/// attend to, which the command line is.
pub(crate) fn wait_for(owner: &dyn Owner, reason: &str, deadline: Duration) -> bool {
    let mut prompt = owner.ask(reason);
    let until = Instant::now() + deadline;
    while Instant::now() < until {
        if let Some(yes) = prompt.answer(POLL) {
            return yes;
        }
    }
    false
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CString, c_char, c_int, c_long, c_void};
    use std::time::Duration;

    use super::{Owner, Prompt};

    // What `mac/owner.m` is written against, beside LocalAuthentication below.
    #[link(name = "Foundation", kind = "framework")]
    unsafe extern "C" {}
    #[link(name = "objc")]
    unsafe extern "C" {}

    // `mac/owner.m`, compiled by `build.rs`.
    #[link(name = "LocalAuthentication", kind = "framework")]
    unsafe extern "C" {
        fn preserve_owner_ask(reason: *const c_char) -> *mut c_void;
        fn preserve_owner_wait(ask: *mut c_void, milliseconds: i64, error: *mut c_long) -> c_int;
        fn preserve_owner_end(ask: *mut c_void);
    }

    pub(super) struct MacOwner;

    /// The handle of one question, or null where none could be made, which answers no.
    struct Asked(*mut c_void);

    impl Owner for MacOwner {
        fn ask(&self, reason: &str) -> Box<dyn Prompt> {
            let handle = CString::new(reason).map_or(std::ptr::null_mut(), |reason| {
                // SAFETY: `reason` is a string ended by NUL that lives through the call, which copies it.
                unsafe { preserve_owner_ask(reason.as_ptr()) }
            });
            Box::new(Asked(handle))
        }
    }

    impl Prompt for Asked {
        fn answer(&mut self, wait: Duration) -> Option<bool> {
            if self.0.is_null() {
                eprintln!("preserve: the question could not be put to the device owner");
                return Some(false);
            }
            let mut error: c_long = 0;
            let milliseconds = i64::try_from(wait.as_millis()).unwrap_or(i64::MAX);
            // SAFETY: the handle is from `preserve_owner_ask` and not yet ended; `error` is writable.
            match unsafe { preserve_owner_wait(self.0, milliseconds, &raw mut error) } {
                1 => Some(true),
                0 => {
                    // The code of LocalAuthentication's error: a number, for the log.
                    eprintln!("preserve: macOS gave no yes (LocalAuthentication error {error})");
                    Some(false)
                }
                _ => None,
            }
        }
    }

    impl Drop for Asked {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle is from `preserve_owner_ask` and ended here only, once.
                unsafe { preserve_owner_end(self.0) }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A person the tests drive: every prompt gets what `says` holds at the time, and waits while it holds nothing.

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::{Owner, Prompt};

    #[derive(Default)]
    pub(crate) struct Person {
        /// The reason of every prompt, in order.
        pub(crate) asked: Mutex<Vec<String>>,
        pub(crate) says: Arc<Mutex<Option<bool>>>,
        /// The prompts taken off the screen.
        pub(crate) taken_off: Arc<AtomicUsize>,
    }

    impl Person {
        pub(crate) fn say(&self, yes: Option<bool>) {
            *self.says.lock().unwrap() = yes;
        }

        pub(crate) fn prompts(&self) -> usize {
            self.asked.lock().unwrap().len()
        }
    }

    struct OnScreen {
        says: Arc<Mutex<Option<bool>>>,
        taken_off: Arc<AtomicUsize>,
    }

    impl Owner for Person {
        fn ask(&self, reason: &str) -> Box<dyn Prompt> {
            self.asked.lock().unwrap().push(reason.to_owned());
            Box::new(OnScreen { says: Arc::clone(&self.says), taken_off: Arc::clone(&self.taken_off) })
        }
    }

    impl Prompt for OnScreen {
        fn answer(&mut self, wait: Duration) -> Option<bool> {
            let says = *self.says.lock().unwrap();
            if says.is_none() {
                std::thread::sleep(wait.min(Duration::from_millis(10)));
            }
            says
        }
    }

    impl Drop for OnScreen {
        fn drop(&mut self) {
            self.taken_off.fetch_add(1, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_is_old_after_half_an_hour_by_either_clock_a_sleeping_macs_included() {
        let (at, wall) = (Instant::now(), SystemTime::now());
        let yes = Yes::given(at, wall);
        let minutes = |m: u64| Duration::from_secs(m * 60);
        assert!(yes.holds(at + minutes(29), wall + minutes(29)));
        assert!(!yes.holds(at + minutes(30), wall + minutes(30)));
        // the Mac slept: the monotonic clock says a minute, the wall clock a night
        assert!(!yes.holds(at + minutes(1), wall + minutes(600)));
        // the wall clock was set back, to hide the age or by a correction: ask again
        assert!(!yes.holds(at + minutes(31), wall + minutes(1)));
        assert!(!yes.holds(at + minutes(1), wall - minutes(1)));
    }
}
