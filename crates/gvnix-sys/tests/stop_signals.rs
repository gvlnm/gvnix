//! `on_stop_signals` (api-0.135): SIGTERM and SIGINT set the flag and gvnix goes on. In its
//! own test binary, because the handlers are process-wide.
#![cfg(unix)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn sigterm_and_sigint_set_the_flag_instead_of_ending_the_process() {
    let flag = Arc::new(AtomicBool::new(false));
    gvnix_sys::on_stop_signals(flag.clone()).unwrap();
    assert_eq!(gvnix_sys::stop_signal(), None);
    // SAFETY: raise(3) on this process; the handlers above are installed.
    assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
    assert!(flag.load(Ordering::SeqCst));
    assert_eq!(gvnix_sys::stop_signal(), Some(libc::SIGTERM));
    flag.store(false, Ordering::SeqCst);
    // SAFETY: as above.
    assert_eq!(unsafe { libc::raise(libc::SIGINT) }, 0);
    assert!(flag.load(Ordering::SeqCst));
    assert_eq!(gvnix_sys::stop_signal(), Some(libc::SIGINT));
}
