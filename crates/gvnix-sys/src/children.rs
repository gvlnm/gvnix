//! External commands this process started and has not reaped yet (api-0.85): the commands
//! an applet starts (`RunCtx::spawn_external`, `env CMD`, `find -exec`) and the runner's
//! external stages. A signal that ends gvnix reaches them too, as a signal sent to GNU `env`
//! reaches the command `env` replaced itself with; and the runner can stop them when a
//! cancelled pipeline gives up waiting (07 §5).
//!
//! - SIGTERM, SIGHUP, SIGQUIT, and SIGINT when it is not a cancellation request
//!   ([`interrupt_cancels`]): forwarded to every tracked child, then gvnix ends by the
//!   signal, as before.
//! - SIGINT while it cancels (`gvnix run`, a pipeline: [`crate::on_interrupt`]): forwarded;
//!   the runner then waits for the stages and kills what is left ([`signal_all`]).
//! - SIGINT and SIGTERM once an applet asked to stop its own way ([`crate::on_stop_signals`],
//!   api-0.135): forwarded; gvnix goes on and the applet ends. SIGHUP too when it called
//!   [`crate::on_end_signals`] (api-0.169).
//!
//! A signal the kernel generated for a terminal (Ctrl-C, a hangup: `si_code` `SI_KERNEL`)
//! went to the whole foreground process group, children included, so it is not sent a
//! second time; one sent with `kill(2)` (`timeout`, a supervisor, `kill PID`) reached gvnix
//! alone and is forwarded.
//!
//! On Linux a child is held by a pidfd, which names that process until it is closed: a
//! signal never reaches a reused pid. Elsewhere it is held by its pid, and a child reaped
//! but not yet untracked could in principle share it with a new process for the moment
//! between the two. Nothing is tracked on Windows (no signals).

use std::sync::atomic::{AtomicBool, Ordering};

/// What [`signal_all`] sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sig {
    /// SIGINT: what the user's Ctrl-C would have sent.
    Interrupt,
    /// SIGKILL: the runner stops waiting.
    Kill,
}

/// SIGINT cancels (the runner set [`crate::on_interrupt`]): forward it, do not end gvnix.
static INTERRUPT_CANCELS: AtomicBool = AtomicBool::new(false);

/// Called by [`crate::on_interrupt`].
pub fn interrupt_cancels() {
    INTERRUPT_CANCELS.store(true, Ordering::SeqCst);
}

/// SIGINT and SIGTERM cancel (an applet called [`crate::on_stop_signals`]): forward them,
/// do not end gvnix.
static TERM_CANCELS: AtomicBool = AtomicBool::new(false);

/// Called by [`crate::on_stop_signals`].
pub fn stop_signals_cancel() {
    INTERRUPT_CANCELS.store(true, Ordering::SeqCst);
    TERM_CANCELS.store(true, Ordering::SeqCst);
}

/// SIGHUP cancels too (an applet called [`crate::on_end_signals`]).
static HUP_CANCELS: AtomicBool = AtomicBool::new(false);

/// Called by [`crate::on_end_signals`].
pub fn end_signals_cancel() {
    stop_signals_cancel();
    HUP_CANCELS.store(true, Ordering::SeqCst);
}

/// A tracked child: untracked when dropped (after the child is reaped).
#[derive(Debug)]
pub struct Tracked {
    #[cfg_attr(not(unix), allow(dead_code))]
    slot: Option<usize>,
}

/// Tracks `child` until the returned guard is dropped. Past [`imp::SLOTS`] live children
/// the rest are not tracked (the guard holds nothing).
pub fn track(child: &std::process::Child) -> Tracked {
    imp::track(child.id())
}

/// Sends `sig` to every tracked child.
pub fn signal_all(sig: Sig) {
    imp::signal_all(sig)
}

impl Drop for Tracked {
    fn drop(&mut self) {
        imp::untrack(self);
    }
}

#[cfg(unix)]
pub(crate) mod imp {
    use super::{HUP_CANCELS, INTERRUPT_CANCELS, Sig, TERM_CANCELS, Tracked};
    use std::sync::Once;
    use std::sync::atomic::{AtomicI64, Ordering};

    pub const SLOTS: usize = 256;
    const EMPTY: i64 = -1;
    const KIND: i64 = 0xff << 32;
    /// A pidfd in the low 32 bits.
    const PIDFD: i64 = 1 << 32;
    /// A pid in the low 32 bits.
    const PID: i64 = 2 << 32;

    static LIVE: [AtomicI64; SLOTS] = [const { AtomicI64::new(EMPTY) }; SLOTS];
    static HANDLERS: Once = Once::new();

    /// The pidfd of `pid`, else the pid itself.
    fn hold(pid: u32) -> i64 {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            // SAFETY: pidfd_open takes a pid and flags and returns a new descriptor (with
            // close-on-exec set) or -1; no memory is passed.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
            if fd >= 0 {
                return PIDFD | fd;
            }
        }
        PID | i64::from(pid)
    }

    fn release(v: i64) {
        if v & KIND == PIDFD {
            // SAFETY: the descriptor was opened by `hold` and this slot owned it; it was
            // taken out of the table before it is closed.
            unsafe { libc::close((v & 0xffff_ffff) as libc::c_int) };
        }
    }

    /// Async-signal-safe: atomic loads and one system call per child.
    fn send(sig: libc::c_int) {
        for s in &LIVE {
            let v = s.load(Ordering::SeqCst);
            if v == EMPTY {
                continue;
            }
            let n = v & 0xffff_ffff;
            match v & KIND {
                #[cfg(any(target_os = "linux", target_os = "android"))]
                // SAFETY: pidfd_send_signal on a descriptor this table owns; no siginfo.
                PIDFD => unsafe {
                    libc::syscall(
                        libc::SYS_pidfd_send_signal,
                        n as libc::c_int,
                        sig,
                        std::ptr::null::<libc::siginfo_t>(),
                        0,
                    );
                },
                // SAFETY: kill(2) sends a signal; no memory is involved.
                PID => unsafe {
                    libc::kill(n as libc::pid_t, sig);
                },
                _ => {}
            }
        }
    }

    /// `kill(2)`, `sigqueue(3)`, `tgkill(2)`: sent to gvnix alone, so forwarded. A signal the
    /// kernel raised for the terminal reached the children already.
    pub(crate) fn sent_by_a_process(info: &libc::siginfo_t) -> bool {
        let c = info.si_code;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        if c == libc::SI_TKILL {
            return true;
        }
        c == SI_USER || c == SI_QUEUE
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    use libc::{SI_QUEUE, SI_USER};
    // `<sys/signal.h>` on macOS and the BSDs; the libc crate does not export them there.
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const SI_USER: libc::c_int = 0x10001;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const SI_QUEUE: libc::c_int = 0x10002;

    fn install() {
        HANDLERS.call_once(|| {
            for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
                let action = move |info: &libc::siginfo_t| {
                    if sent_by_a_process(info) {
                        send(sig);
                    }
                    let cancels = (sig == libc::SIGINT && INTERRUPT_CANCELS.load(Ordering::SeqCst))
                        || (sig == libc::SIGTERM && TERM_CANCELS.load(Ordering::SeqCst))
                        || (sig == libc::SIGHUP && HUP_CANCELS.load(Ordering::SeqCst));
                    if !cancels {
                        let _ = signal_hook::low_level::emulate_default_handler(sig);
                    }
                };
                // SAFETY: the action is async-signal-safe (atomics, kill/pidfd_send_signal,
                // and signal-hook's default emulation, documented as async-signal-safe).
                let _ = unsafe { signal_hook_registry::register_sigaction(sig, action) };
            }
        });
    }

    pub fn track(pid: u32) -> Tracked {
        install();
        let v = hold(pid);
        for (i, s) in LIVE.iter().enumerate() {
            if s.compare_exchange(EMPTY, v, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return Tracked { slot: Some(i) };
            }
        }
        release(v);
        Tracked { slot: None }
    }

    pub fn untrack(t: &mut Tracked) {
        if let Some(i) = t.slot.take() {
            release(LIVE[i].swap(EMPTY, Ordering::SeqCst));
        }
    }

    pub fn signal_all(sig: Sig) {
        send(match sig {
            Sig::Interrupt => libc::SIGINT,
            Sig::Kill => libc::SIGKILL,
        });
    }
}

#[cfg(not(unix))]
mod imp {
    use super::{Sig, Tracked};

    pub fn track(_pid: u32) -> Tracked {
        Tracked { slot: None }
    }

    pub fn untrack(_t: &mut Tracked) {}

    pub fn signal_all(_sig: Sig) {}
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// The table is the process's: one test at a time.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn gone_within(c: &mut std::process::Child, d: Duration) -> Option<std::process::ExitStatus> {
        let end = Instant::now() + d;
        while Instant::now() < end {
            if let Some(st) = c.try_wait().unwrap() {
                return Some(st);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn signal_all_reaches_a_tracked_child_and_not_an_untracked_one() {
        use std::os::unix::process::ExitStatusExt;
        let _one = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let mut a = Command::new("sleep").arg("30").spawn().unwrap();
        let mut b = Command::new("sleep").arg("30").spawn().unwrap();
        let ta = track(&a);
        let tb = track(&b);
        drop(tb); // b is no longer tracked
        signal_all(Sig::Kill);
        let st = gone_within(&mut a, Duration::from_secs(5)).expect("a was killed");
        assert_eq!(st.signal(), Some(libc::SIGKILL));
        assert!(
            gone_within(&mut b, Duration::from_millis(200)).is_none(),
            "b untouched"
        );
        drop(ta);
        b.kill().unwrap();
        b.wait().unwrap();
    }

    #[test]
    fn a_full_table_tracks_nothing_more_and_frees_its_slots() {
        let _one = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let mut c = Command::new("sleep").arg("30").spawn().unwrap();
        let held: Vec<Tracked> = (0..imp::SLOTS).map(|_| track(&c)).collect();
        assert!(track(&c).slot.is_none());
        drop(held);
        assert!(track(&c).slot.is_some());
        c.kill().unwrap();
        c.wait().unwrap();
    }
}
