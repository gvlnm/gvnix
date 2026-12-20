use gvnix_applet_api::prelude::*;

/// The work: one row, the effective user's name (spec card §1, §5, §6).
///
/// `whoami` reads no port; the effective uid comes from `RunCtx::process_ids` and the name
/// from `RunCtx::passwd_by_uid` (the core's identity services, api-0.46 — the same pair
/// `applets/id` uses), which are the ones the test hooks `GVNIX_TEST_IDS`/`GVNIX_TEST_PASSWD`
/// reach. That is what makes a case recorded in the reference container mean the same bytes
/// on any host (docs/04 §0 row 0.46, spec card §6, §7 pitfall 3: with
/// `GVNIX_TEST_IDS="1000 0 100 5"` it is uid 0's name — the **effective** one).
///
/// GNU 9.4's `whoami.c` asks `geteuid()`, then `getpwuid()`, and answers a null with
/// `error (0, 0, _("cannot find name for user ID %lu"), …); exit (1)` (spec card §7
/// pitfall 1). A database that cannot be read is as uninformative as a failed look-up —
/// as in `applets/id`, which tests only the null pointer — so both land on that message.
pub fn run(
    _: &crate::args::WhoamiArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    // `geteuid` never fails on a real system; a failure here is the stage's own ids being
    // unanswerable (a malformed `GVNIX_TEST_IDS`, docs/04 §0 row 0.46). GNU has no message
    // for it — `geteuid` has no error branch in `whoami.c` — so this names the call as
    // `applets/id` names its `cannot get effective UID` (NOTES.md).
    let ids = ctx.process_ids().map_err(|e| {
        RunError::Other(format!("cannot get effective user ID: {}", error_text(&e)))
    })?;
    // `getpwuid (uid)`: the name of the entry the effective uid has, or GNU's message and
    // status 1.
    let name = match ctx.passwd_by_uid(ids.euid) {
        Ok(Some(p)) => p.name,
        // `Err` is a database that cannot be read: as uninformative as a failed look-up
        // (GNU tests only the null pointer, `whoami.c`), so the same answer (spec card
        // §7 pitfall 1, as `applets/id`'s `user_name`).
        _ => {
            io.err_record(ErrRecord::new(
                crate::Whoami::META.name,
                format!("cannot find name for user ID {}", ids.euid),
            ));
            return Ok(Status::code(1));
        }
    };
    // The one row: the name, and the newline GNU's `printf` adds after it.
    if io.out().line(name.as_bytes()) == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{run, run_env};

    /// The databases every in-process case here uses. The same file, with the same name,
    /// is the `files:` of the golden cases that cover this behaviour: the reference
    /// container's own `/etc/passwd`, whose user 1000 is `ubuntu`.
    const NAMES: &str = "root:x:0:0:root:/root:/bin/bash\n\
                         ubuntu:x:1000:1000:Ubuntu:/home/ubuntu:/bin/bash\n";

    /// An in-process invocation on the real system: it must succeed and print one line
    /// naming the effective user (whatever that is here).
    #[test]
    fn the_real_system_prints_one_name() {
        let out = run::<crate::Whoami>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let name = String::from_utf8(out.stdout).expect("utf-8");
        assert!(name.ends_with('\n'), "one line: {name:?}");
        assert!(!name.trim().is_empty(), "a name was printed: {name:?}");
    }

    /// Spec card §6/§7 pitfall 3: the **effective** user. `GVNIX_TEST_IDS` is
    /// `ruid euid rgid egid`; with `1000 0 100 5` the name is uid 0's.
    #[test]
    fn the_effective_user_is_the_one_printed() {
        let dir = Scratch::new(NAMES);
        let out = run_env::<crate::Whoami>(
            &[],
            b"",
            &[
                ("GVNIX_TEST_IDS", "1000 0 100 5"),
                ("GVNIX_TEST_PASSWD", dir.path()),
            ],
        );
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout, b"root\n");
    }

    /// Spec card §7 pitfall 1: an unknown uid is GNU's message and status 1, and nothing
    /// is printed on stdout.
    #[test]
    fn an_unknown_uid_is_gnus_message_and_status_one() {
        let dir = Scratch::new(NAMES);
        let out = run_env::<crate::Whoami>(
            &["--"],
            b"",
            &[
                ("GVNIX_TEST_IDS", "4321 4321 4321 4321"),
                ("GVNIX_TEST_PASSWD", dir.path()),
            ],
        );
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty(), "{:?}", out.stdout);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "whoami: cannot find name for user ID 4321\n"
        );
    }

    /// A database the hook names but that is not there: no name anywhere, and the same
    /// message (GNU's `getpwuid` answers null for both).
    #[test]
    fn a_missing_fake_database_has_no_names() {
        let dir = Scratch::new(NAMES);
        let missing = format!("{}-not-there", dir.path());
        let out = run_env::<crate::Whoami>(
            &[],
            b"",
            &[
                ("GVNIX_TEST_IDS", "1000 1000 1000 1000"),
                ("GVNIX_TEST_PASSWD", missing.as_str()),
            ],
        );
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "whoami: cannot find name for user ID 1000\n"
        );
    }

    /// A malformed `GVNIX_TEST_IDS` is an error, never the real system (docs/04 §0 row
    /// 0.46): the run says so and stops.
    #[test]
    fn an_unanswerable_process_has_no_ids() {
        let out = run_env::<crate::Whoami>(&[], b"", &[("GVNIX_TEST_IDS", "1000 1000 100")]);
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty());
        let e = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            e.starts_with("whoami: cannot get effective user ID: "),
            "{e}"
        );
    }

    /// The fixture database of the in-process cases, in a directory that goes away with
    /// the test: an assertion that trips unwinds, and `Drop` still removes the tree
    /// (the `Scratch` guard `applets/rm/src/run.rs` established; 08 §4 step 9.8).
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(passwd: &str) -> Scratch {
            let name = std::thread::current()
                .name()
                .unwrap_or("main")
                .replace([':', '/'], "_");
            let d = std::env::temp_dir()
                .join(format!("gvnix-whoami-unit-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).expect("dir");
            std::fs::write(d.join("passwd"), passwd).expect("passwd");
            Scratch(d.join("passwd"))
        }

        fn path(&self) -> &str {
            self.0.to_str().expect("utf-8 path")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if let Err(e) = std::fs::remove_dir_all(&self.0) {
                eprintln!("whoami: test: remove {}: {e}", self.0.display());
            }
        }
    }
}
