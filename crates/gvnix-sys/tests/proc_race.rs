//! The pkill race test (01 M5.5 exit gate; docs/03 C55.6): a process is matched, it exits,
//! and its pid is given at once to a process that does not match. pkill's steps (pin the
//! pid, match again on what the pin read, signal through the pin) must never reach the new
//! one. The reuse is forced: `ns_last_pid` is set so the next child gets the pid that was
//! just freed, which needs a pid namespace whose `ns_last_pid` can be written. Run it with
//! `cargo xtask proc-race` (the pinned container, `CAP_SYS_ADMIN`, only that file
//! writable).
#![cfg(target_os = "linux")]

use gvnix_sys::{Signalled, Want, process_source};
use std::process::{Command, Stdio};

const NS_LAST_PID: &str = "/proc/sys/kernel/ns_last_pid";

#[test]
#[ignore = "needs a writable ns_last_pid in its own pid namespace: cargo xtask proc-race"]
fn a_reused_pid_is_never_signalled() {
    let n: usize = std::env::var("GVNIX_RACE_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    let src = process_source();
    let (mut reused, mut same_tick, mut wrong, mut sent) = (0usize, 0usize, 0usize, 0usize);
    for _ in 0..n {
        // the match: `sleep`, seen in a snapshot
        let mut a = Command::new("sleep").arg("60").spawn().unwrap();
        // (a snapshot can see the child between fork and exec: wait for the exec)
        let seen = loop {
            let p = src.one(a.id(), Want::default()).unwrap().unwrap();
            if p.comm == "sleep" {
                break p;
            }
            std::thread::yield_now();
        };
        // it exits, and its pid goes to `cat`, which does not match
        a.kill().unwrap();
        a.wait().unwrap();
        std::fs::write(NS_LAST_PID, (seen.pid - 1).to_string()).unwrap();
        let mut b = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        if b.id() == seen.pid {
            reused += 1;
            if let Ok(Some(now)) = src.one(b.id(), Want::default())
                && now.start_ticks == seen.start_ticks
            {
                same_tick += 1; // pid + start time alone could not tell them apart
            }
        }
        // pkill: pin the pid, match again on what the pin read, signal through the pin
        if let Some(h) = src.open(seen.pid, Want::default()).unwrap()
            && h.info().comm == "sleep"
            && src.signal(&h, 9).unwrap() == Signalled::Sent
        {
            sent += 1;
        }
        std::thread::sleep(std::time::Duration::from_micros(200));
        if b.try_wait().unwrap().is_some() {
            wrong += 1;
        }
        drop(b.stdin.take());
        b.wait().unwrap();
    }
    println!(
        "proc-race: tries={n} pid reused={reused} same start tick={same_tick} sent={sent} wrong={wrong}"
    );
    assert!(
        reused * 10 >= n * 9,
        "the pid was reused in only {reused} of {n} tries"
    );
    assert_eq!((wrong, sent), (0, 0));
}
