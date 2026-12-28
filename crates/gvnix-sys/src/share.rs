//! How much of the computer's processors a server's commands may take together, and that they
//! make way for everything else.
//!
//! Windows has a limit for a job. Linux has one in cgroups, but an ordinary user may not always
//! make a cgroup, and macOS has none. There the server looks 50 times a second how much
//! processor time its commands have used, and stops them (`SIGSTOP`) for as long as they are
//! ahead of their share. A stopped command keeps its files, pipes and place.

use std::io;
use std::process::Child;

/// One for all commands of a server. The limit goes for all of them together.
pub struct CpuShare(imp::Share);

/// A command under the limit, until this is dropped. Drop it before the command is waited for:
/// after that its number may belong to another process.
pub struct CpuMember(#[allow(dead_code, reason = "does its work when dropped")] imp::Member);

impl CpuShare {
    /// `percent` of all processors together; 100 and more: no limit.
    pub fn new(percent: u32) -> Self {
        let s = CpuShare(imp::Share::new());
        s.set(percent);
        s
    }

    pub fn set(&self, percent: u32) {
        self.0.set(percent.clamp(1, 100));
    }

    /// The command makes way for the user's other programs and counts from now on. An error
    /// means that it runs without the limit.
    pub fn add(&self, child: &Child) -> io::Result<CpuMember> {
        self.0.add(child).map(CpuMember)
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::process::Child;

    /// The job is the one of [`crate::end_with_us`].
    pub struct Share;
    pub struct Member;

    impl Share {
        pub fn new() -> Self {
            Share
        }

        pub fn set(&self, percent: u32) {
            let _ = crate::desktop_win::limit_commands(percent);
        }

        pub fn add(&self, child: &Child) -> io::Result<Member> {
            crate::desktop_win::make_way(child)?;
            Ok(Member)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::super::CpuShare;
        use std::os::windows::io::AsRawHandle as _;
        use std::process::{Child, Command};
        use std::time::{Duration, Instant};
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::GetProcessTimes;

        fn used(c: &Child) -> f64 {
            let z = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut a, mut b, mut k, mut u) = (z, z, z, z);
            // SAFETY: the child is open, and four values of ours are filled.
            let ok = unsafe { GetProcessTimes(c.as_raw_handle(), &mut a, &mut b, &mut k, &mut u) };
            assert_ne!(ok, 0);
            let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
            (n(k) + n(u)) as f64 / 1e7
        }

        /// As many busy commands as there are processors get a tenth of them together.
        #[test]
        fn commands_keep_to_their_share_together() {
            let all = crate::cpu_counts().0;
            let share = CpuShare::new(10);
            let mut busy: Vec<Child> = (0..all)
                .map(|_| {
                    let c = Command::new("cmd")
                        .args(["/d", "/c", "for /l %i in (0,0,1) do @rem"])
                        .spawn()
                        .unwrap();
                    crate::end_with_us(&c).unwrap();
                    share.add(&c).unwrap();
                    c
                })
                .collect();
            let over = |ms: u64| {
                let (u, t) = (busy.iter().map(used).sum::<f64>(), Instant::now());
                std::thread::sleep(Duration::from_millis(ms));
                (busy.iter().map(used).sum::<f64>() - u) / t.elapsed().as_secs_f64()
            };
            std::thread::sleep(Duration::from_millis(500));
            let part = over(3000) / all as f64;
            share.set(100);
            let free = over(1000) / all as f64;
            for c in &mut busy {
                c.kill().unwrap();
                c.wait().unwrap();
            }
            println!("with the limit {part:.3}, without {free:.3}");
            assert!((0.03..0.16).contains(&part), "{part}");
            assert!(free > 2.0 * part, "{free} after {part}");
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    pub struct Share;
    pub struct Member;

    impl Share {
        pub fn new() -> Self {
            Share
        }

        pub fn set(&self, _: u32) {}
        pub fn add(&self, _: &std::process::Child) -> std::io::Result<Member> {
            Ok(Member)
        }
    }
}

#[cfg(unix)]
mod imp {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    use std::collections::HashMap;
    use std::io;
    use std::process::Child;
    use std::sync::{Arc, Condvar, Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    const TICK: Duration = Duration::from_millis(20);
    /// What is saved up while the commands use less: a short one is not stopped at all.
    const SAVED: f64 = 0.2;

    #[derive(Default)]
    pub struct Share(Arc<(Mutex<State>, Condvar)>);
    pub struct Member(Arc<(Mutex<State>, Condvar)>, u32);

    #[derive(Default)]
    struct State {
        /// Processors' worth; `None`: no limit.
        allowed: Option<f64>,
        /// The commands, and the processor time in seconds that is counted already.
        members: HashMap<u32, f64>,
        stopped: bool,
        watched: bool,
    }

    fn lock(s: &(Mutex<State>, Condvar)) -> MutexGuard<'_, State> {
        s.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    impl State {
        /// All members, while the lock is held: none of them is waited for before it has left.
        fn signal(&mut self, stop: bool) {
            let s = if stop {
                Signal::SIGSTOP
            } else {
                Signal::SIGCONT
            };
            for pid in self.members.keys() {
                let _ = kill(Pid::from_raw(*pid as i32), s);
            }
            self.stopped = stop;
        }

        fn used(&mut self) -> f64 {
            let mut sum = 0.0;
            for (pid, seen) in &mut self.members {
                // none: it has ended
                if let Some(t) = cpu_seconds(*pid) {
                    sum += (t - *seen).max(0.0);
                    *seen = t;
                }
            }
            sum
        }
    }

    impl Share {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn set(&self, percent: u32) {
            let all = crate::cpu_counts().0.max(1) as f64;
            let mut st = lock(&self.0);
            st.allowed = (percent < 100).then(|| all * f64::from(percent) / 100.0);
            self.0.1.notify_all();
        }

        pub fn add(&self, child: &Child) -> io::Result<Member> {
            let pid = child.id();
            make_way(pid);
            let mut st = lock(&self.0);
            let used = cpu_seconds(pid).unwrap_or(0.0);
            st.members.insert(pid, used);
            if st.stopped {
                st.signal(true);
            }
            if !st.watched {
                let s = self.0.clone();
                std::thread::Builder::new()
                    .name("cpu share".into())
                    .spawn(move || watch(&s))?;
                st.watched = true;
            }
            self.0.1.notify_all();
            Ok(Member(self.0.clone(), pid))
        }
    }

    impl Drop for Member {
        fn drop(&mut self) {
            let mut st = lock(&self.0);
            st.members.remove(&self.1);
            // a stopped process would never end
            let _ = kill(Pid::from_raw(self.1 as i32), Signal::SIGCONT);
        }
    }

    fn watch(s: &(Mutex<State>, Condvar)) {
        let mut st = lock(s);
        let mut credit = 0.0;
        let mut last = Instant::now();
        loop {
            let Some(allowed) = st.allowed.filter(|_| !st.members.is_empty()) else {
                if st.stopped {
                    st.signal(false);
                }
                st = s.1.wait(st).unwrap_or_else(|p| p.into_inner());
                st.used();
                credit = 0.0;
                last = Instant::now();
                continue;
            };
            st =
                s.1.wait_timeout(st, TICK)
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
            let gone = last.elapsed().as_secs_f64();
            last = Instant::now();
            credit = (credit + allowed * gone - st.used()).min(allowed * SAVED);
            let stop = credit < 0.0;
            if stop != st.stopped {
                st.signal(stop);
            }
        }
    }

    fn make_way(pid: u32) {
        // SAFETY: plain numbers; the child is ours and not waited for yet.
        unsafe { libc::setpriority(libc::PRIO_PROCESS as _, pid as _, 10) };
    }

    #[cfg(target_os = "macos")]
    fn cpu_seconds(pid: u32) -> Option<f64> {
        crate::process::cpu_ns(pid).map(|n| n as f64 / 1e9)
    }

    #[cfg(not(target_os = "macos"))]
    fn cpu_seconds(pid: u32) -> Option<f64> {
        let mut clock = 0;
        // SAFETY: both calls fill one plain value of ours.
        unsafe {
            if libc::clock_getcpuclockid(pid as i32, &mut clock) != 0 {
                return None;
            }
            let mut t: libc::timespec = std::mem::zeroed();
            if libc::clock_gettime(clock, &mut t) != 0 {
                return None;
            }
            Some(t.tv_sec as f64 + t.tv_nsec as f64 / 1e9)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::super::CpuShare;
        use super::*;
        use std::process::{Command, Stdio};

        fn busy() -> Child {
            Command::new("sh")
                .args(["-c", "while :; do :; done"])
                .stdin(Stdio::null())
                .spawn()
                .unwrap()
        }

        fn end(mut c: Child) {
            c.kill().unwrap();
            c.wait().unwrap();
        }

        /// Two busy commands get one half of a processor together, and all of it without.
        #[test]
        fn commands_keep_to_their_share_together() {
            let share = CpuShare::new(100);
            lock(&share.0.0).allowed = Some(0.5);
            let (a, b) = (busy(), busy());
            let (ma, mb) = (share.add(&a).unwrap(), share.add(&b).unwrap());
            let used = || cpu_seconds(a.id()).unwrap() + cpu_seconds(b.id()).unwrap();
            let over = |t: u64| {
                let (u, w) = (used(), Instant::now());
                std::thread::sleep(Duration::from_millis(t));
                (used() - u) / w.elapsed().as_secs_f64()
            };
            std::thread::sleep(Duration::from_millis(300));
            let part = over(1500);
            assert!((0.1..0.65).contains(&part), "{part}");
            share.set(100);
            let all = over(600);
            assert!(all > part, "{all} after {part}");
            drop((ma, mb));
            end(a);
            end(b);
        }

        /// One that is let go while it is stopped goes on, or nobody could wait for it.
        #[test]
        fn a_stopped_command_goes_on_when_it_leaves() {
            let share = CpuShare::new(100);
            lock(&share.0.0).allowed = Some(0.0);
            let mut c = Command::new("sh")
                .args(["-c", "i=0; while [ $i -lt 200000 ]; do i=$((i+1)); done"])
                .spawn()
                .unwrap();
            let m = share.add(&c).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            assert!(c.try_wait().unwrap().is_none(), "it was not stopped");
            drop(m);
            assert!(c.wait().unwrap().success());
        }
    }
}
