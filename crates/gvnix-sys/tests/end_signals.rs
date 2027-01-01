//! `on_end_signals` (api-0.169): SIGHUP sets the flag too, and an ignored signal stays
//! ignored. In its own test binary, because the handlers are process-wide.
#![cfg(unix)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn sighup_sets_the_flag_and_an_ignored_sigint_stays_ignored() {
    // SAFETY: plain dispositions, set before any handler is installed.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGHUP, libc::SIG_DFL);
        libc::signal(libc::SIGTERM, libc::SIG_DFL);
    }
    let flag = Arc::new(AtomicBool::new(false));
    gvnix_sys::on_end_signals(flag.clone()).unwrap();
    // SAFETY: raise(3) on this process; SIGINT is ignored.
    assert_eq!(unsafe { libc::raise(libc::SIGINT) }, 0);
    assert!(!flag.load(Ordering::SeqCst));
    for sig in [libc::SIGHUP, libc::SIGTERM] {
        flag.store(false, Ordering::SeqCst);
        // SAFETY: as above; the handlers are installed.
        assert_eq!(unsafe { libc::raise(sig) }, 0);
        assert!(flag.load(Ordering::SeqCst));
        assert_eq!(gvnix_sys::stop_signal(), Some(sig));
    }
}
