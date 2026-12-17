//! SIGINT, SIGTERM and SIGHUP asked of an armed probe: the handler only
//! records which one came, and the probe's loop reads it between two polls of
//! its child, so the restore runs in ordinary code and not in a handler.

use std::sync::Once;
use std::sync::atomic::{AtomicI32, Ordering};

static PENDING: AtomicI32 = AtomicI32::new(0);
static INSTALL: Once = Once::new();

extern "C" fn on_signal(sig: libc::c_int) {
    // The first signal wins; an atomic store is async-signal-safe.
    let _ = PENDING.compare_exchange(0, sig, Ordering::SeqCst, Ordering::SeqCst);
}

/// Installs the handlers, once for the process. A system call interrupted by one is not restarted.
pub fn install() {
    INSTALL.call_once(|| {
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            // SAFETY: a zeroed `sigaction` is valid; the handler is an `extern "C"` function that
            // only does an atomic store; `sigemptyset` and `sigaction` get valid pointers.
            unsafe {
                let mut act: libc::sigaction = std::mem::zeroed();
                act.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as usize;
                libc::sigemptyset(&mut act.sa_mask);
                act.sa_flags = 0;
                libc::sigaction(sig, &act, std::ptr::null_mut());
            }
        }
    });
}

/// The signal that arrived since [`install`], if one did.
#[must_use]
pub fn pending() -> Option<i32> {
    match PENDING.load(Ordering::SeqCst) {
        0 => None,
        sig => Some(sig),
    }
}

/// The name of one of the three, for the report.
#[must_use]
pub fn name(sig: i32) -> String {
    match sig {
        libc::SIGINT => "SIGINT".into(),
        libc::SIGTERM => "SIGTERM".into(),
        libc::SIGHUP => "SIGHUP".into(),
        other => format!("signal {other}"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_signal_is_seen_by_the_loop_and_not_acted_on_in_the_handler() {
        super::install();
        assert_eq!(super::pending(), None);
        // SAFETY: raise has no preconditions; the handler is installed.
        unsafe { libc::raise(libc::SIGHUP) };
        assert_eq!(super::pending(), Some(libc::SIGHUP));
    }
}
