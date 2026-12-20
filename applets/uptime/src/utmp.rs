// Derived from procps-ng 4.0.4 library/uptime.c, Copyright (C) the procps-ng authors,
// GPL-2.0-or-later (docs/08 §2).
//!
//! The user count: procps's `count_users` (library/uptime.c:51-69).
//!
//! ```c
//! setutent();
//! while ((ut = getutent())) {
//!     if ((ut->ut_type == USER_PROCESS) && (ut->ut_name[0] != '\0'))
//!         numuser++;
//! }
//! ```
//!
//! glibc's `setutent` reads `/var/run/utmp` — the same file as `/run/utmp`, which is where
//! Ubuntu 24.04 keeps it (and where this reads it from; the reference container's procps is
//! built without systemd, so `sd_get_sessions` is out of the path).
//!
//! Ubuntu's procps 4.0.4 links libsystemd: when `/run/systemd/system` exists the count is
//! `sd_sessions`'s — the regular files of `/run/systemd/sessions/`, one per logind session
//! (review S1, measured on the host: 4 sessions, utmp 6 entries). That branch counts the
//! directory's regular files through `ctx.fs()`; the utmp walk below is the fallback.
//!
//! A record is Linux's `struct utmp`: 384 bytes, measured against the host's glibc headers
//! (`/usr/include/x86_64-linux-gnu/bits/utmp.h`, 2026-12-07, with a C probe printing the
//! offsets): `ut_type` a `short` at offset 0, `ut_pid` an `int` at 4, `ut_line[32]` at 8,
//! `ut_id[4]` at 40, **`ut_user[32]` at 44**, `ut_host[256]` at 76, `ut_time` at 340;
//! `UT_LINESIZE` is 32 and `UT_HOSTSIZE` 256. `USER_PROCESS` is 7, `RUN_LVL` 1, `BOOT_TIME`
//! 2, `DEAD_PROCESS` 8 (`INITIAL_PROCESS_TYPE` 0 is procps's own constant, not in glibc's
//! header). A file that cannot be read counts 0 — §7 pitfall 4, a container without utmp
//! shows `0 user`.

use std::io::Read;

use gvnix_applet_api::prelude::*;

pub use crate::platform::RECORD;
use crate::platform::{TYPE_AT, USER_AT, UTMP};
/// `USER_PROCESS`, from `<utmp.h>`.
const USER_PROCESS: i16 = 7;

/// The number of logged-in users, or 0 when the file is missing or unreadable
/// (§7 pitfall 4). Read through `ctx.fs()`, so a run's file policy applies.
pub fn count(ctx: &RunCtx) -> u64 {
    // Test hook beside netstat's `GVNIX_TEST_ETC_HOSTS` (api-0.97): `GVNIX_TEST_UTMP=FILE`
    // (relative to the run's cwd) stands in for `/run/utmp`, so a golden counts the entries
    // the recording was made with, on any host — and a golden can point it at a file that
    // does not exist to show `0 user`.
    let file = match ctx.env("GVNIX_TEST_UTMP") {
        Some(v) => std::path::PathBuf::from(v),
        None => std::path::PathBuf::from(UTMP),
    };
    // S1: with the systemd marker present, the count is logind's sessions directory, not
    // utmp (Ubuntu's procps links libsystemd; measured on the host 2026-12-07).
    if ctx.env("GVNIX_TEST_UTMP").is_none()
        && ctx
            .fs()
            .metadata(std::path::Path::new("/run/systemd/system"), false)
            .is_ok_and(|m| m.kind == FileKind::Dir)
    {
        return sessions(ctx);
    }
    let bytes = match ctx.fs().open_read(&file).and_then(|mut h| {
        let mut v = Vec::new();
        h.read_to_end(&mut v)?;
        Ok(v)
    }) {
        Ok(v) => v,
        // Missing or unreadable: a container without utmp. `count_users` returns 0 only
        // when the file has no entries to count; an unopenable file would have failed
        // `setutent` with every read empty, which is the same 0 here (§1: 0 when it is
        // missing).
        Err(_) => return 0,
    };
    bytes
        .chunks_exact(RECORD)
        .filter(|r| {
            let ty = i16::from_ne_bytes([r[TYPE_AT], r[TYPE_AT + 1]]);
            ty == USER_PROCESS && r[USER_AT] != 0
        })
        .count() as u64
}

/// The regular files of `/run/systemd/sessions/` (review S1): one per logind session. A
/// directory that cannot be read counts 0, as the utmp read does.
fn sessions(ctx: &RunCtx) -> u64 {
    let Ok(dir) = ctx
        .fs()
        .open_dir(std::path::Path::new("/run/systemd/sessions"), false)
    else {
        return 0;
    };
    let (entries, _) = dir.entries();
    entries
        .iter()
        .filter(|e| e.kind == Some(FileKind::File))
        .count() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One record as glibc lays it out: `ut_type` at 0, the name at 44.
    fn record(ty: i16, user: &str) -> Vec<u8> {
        let mut r = vec![0u8; RECORD];
        r[TYPE_AT..TYPE_AT + 2].copy_from_slice(&ty.to_ne_bytes());
        let b = user.as_bytes();
        r[USER_AT..USER_AT + b.len()].copy_from_slice(b);
        r
    }

    /// A run's count with `GVNIX_TEST_UTMP` pointing at `bytes` in a file that may not
    /// exist. `tag` keeps the tests of this file (which run in parallel) off each other's
    /// temp dir.
    fn count_of(tag: &str, bytes: Option<&[u8]>) -> u64 {
        let dir =
            std::env::temp_dir().join(format!("gvnix-uptime-utmp-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("utmp");
        if let Some(b) = bytes {
            std::fs::write(&file, b).unwrap();
        }
        let out = gvnix_applet_api::testing::run_env::<crate::Uptime>(
            &[],
            b"",
            &[("GVNIX_TEST_UTMP", file.to_str().unwrap())],
        );
        let _ = std::fs::remove_dir_all(&dir);
        // the count rides the text line: `HH:MM:SS up …,  N user(s),  load average: …`
        let text = String::from_utf8_lossy(&out.stdout); // lint: allow(lossy) test output
        let before_load = text.split("  load average:").next().unwrap_or_default();
        let after = before_load.rsplit(", ").next().unwrap_or_default();
        after
            .trim_start()
            .split(' ')
            .next()
            .unwrap_or_default()
            .parse()
            .unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    #[test]
    fn one_user_process_with_a_name_counts() {
        assert_eq!(
            count_of("one", Some(&record(USER_PROCESS, "anna"))),
            1,
            "USER_PROCESS with a name"
        );
    }

    #[test]
    fn an_empty_name_or_another_type_does_not() {
        assert_eq!(
            count_of("empty", Some(&record(USER_PROCESS, ""))),
            0,
            "empty ut_user"
        );
        assert_eq!(count_of("boot", Some(&record(2, "reboot"))), 0, "BOOT_TIME");
        assert_eq!(
            count_of("runlvl", Some(&record(1, "runlevel"))),
            0,
            "RUN_LVL"
        );
    }

    #[test]
    fn a_partial_record_at_the_end_is_not_counted() {
        // chunks_exact: a trailing partial record is dropped, as getutent reads only whole
        // entries.
        let mut b = record(USER_PROCESS, "anna");
        b.extend_from_slice(&[0u8; 10]);
        assert_eq!(count_of("partial", Some(&b)), 1);
    }

    #[test]
    fn a_missing_file_counts_zero() {
        assert_eq!(
            count_of("missing", None),
            0,
            "the container case (§7 pitfall 4)"
        );
    }

    #[test]
    fn ten_users_print_two_wide() {
        // B1: ten records, the `%2d ` width shows `10 users` (and the count is right, not
        // the old offset-24 read).
        let mut b = Vec::new();
        for i in 0..10 {
            b.extend(record(USER_PROCESS, &format!("u{i}")));
        }
        assert_eq!(count_of("ten", Some(&b)), 10);
    }
}
