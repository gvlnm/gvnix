//! The one live run of the whole suite (spec card §9): the goldens and the unit tests all
//! signal a fixture, and the procdiff container only ever takes signal 0. Here the applet
//! sends a real `SIGTERM` — to one process and one only: the `sleep` this test spawned as
//! its own child, which it then reaps itself. Nothing else on the machine is a target, and
//! the pid never comes from a name or a pattern (08 §2).

#![cfg(unix)]

use std::os::unix::process::ExitStatusExt;
use std::process::Command;
use std::time::{Duration, Instant};

use gvnix_applet_api::testing;

/// Reaps the child on every path, panic included: a failed assert must not leave a `sleep`
/// running behind it. The kill here is by the pid of our own child, which is the one
/// `kill(2)` call this file makes outside the applet's own run.
struct ChildGuard(std::process::Child, bool);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !self.1 {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

#[test]
fn a_live_child_is_term_killed_and_reaped() {
    let child = Command::new("/bin/sleep")
        .arg("60")
        .spawn()
        .expect("spawn /bin/sleep 60");
    let pid = child.id();
    let mut child = ChildGuard(child, false);

    // `-0` first: the check the kernel answers without touching the process, so the pin
    // path is proven live before anything is signalled.
    let pid_s = pid.to_string();
    let check = testing::run::<applet_kill::Kill>(&["-0", &pid_s], &[]);
    assert_eq!(
        (check.code, check.stderr.as_slice(), check.stdout.as_slice()),
        (0, &b""[..], &b""[..]),
        "`kill -0 {pid}` on a live child of ours"
    );

    // The default signal, spelled nothing: procps sends SIGTERM (kill.c:153).
    let sent = testing::run::<applet_kill::Kill>(&[&pid_s], &[]);
    assert_eq!(
        (sent.code, sent.stderr.as_slice(), sent.stdout.as_slice()),
        (0, &b""[..], &b""[..]),
        "`kill {pid}`: procps is silent and exits 0 when the send worked"
    );

    // Reap it: the send is asynchronous, so give the child a moment to die, but a bounded
    // one. A child that outlives the deadline is killed by the guard and the test fails.
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        match child.0.try_wait().expect("try_wait") {
            Some(s) => break s,
            None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            None => panic!("the child {pid} outlived its TERM; the guard reaps it now"),
        }
    };
    child.1 = true; // it died as intended; the guard only reaps from here
    assert_eq!(
        status.signal(),
        Some(15),
        "the child died of SIGTERM, not of anything else: {status:?}"
    );
}
