use gvnix_applet_api::prelude::*;

/// The work: one row, the login user's name (spec card §1, §5, §6).
///
/// `logname` reads no port; the audit login uid comes from `RunCtx::login_uid()` (api-0.122,
/// `/proc/self/loginuid`) and the name from `RunCtx::passwd_by_uid` (the core's identity
/// services, api-0.46 — the same pair `applets/whoami` uses), which are the ones the test
/// hooks `GVNIX_TEST_LOGINUID`/`GVNIX_TEST_PASSWD` reach. That is what makes a case recorded
/// in the reference container mean the same bytes on any host (docs/04 §0 row 0.122,
/// spec card §6).
///
/// glibc's `getlogin` reads the audit login uid and answers its name; GNU 9.4's
/// `logname.c` prints it with `writeln!`-equivalent (`printf ("%s\n", userlogin)`) and a
/// null answers `error (0, 0, _("no login name")); exit (1)` (spec card §7 pitfall 2).
/// An unset login uid (`4294967295`, a process not started by a login) and a uid with no
/// passwd entry are the same complaint: glibc has no utmp fallback here (spec card §6:
/// the core does not fall back either), and neither can name the user. A database that
/// cannot be read is as uninformative as a failed look-up — as in `applets/whoami`, which
/// tests only the null pointer — so it lands on the same message.
pub fn run(
    _: &crate::args::LognameArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    // `login_uid` answers `None` when unset (`4294967295`), and — since api-0.124 —
    // `Ok(None)` when `/proc/self/loginuid` does not exist at all (a kernel without
    // audit support): the core has already folded "missing file" into "no login uid",
    // as glibc's `getlogin` does, so there is nothing special to case here for it —
    // the `None` below (unset, or no such file) lands on GNU's complaint through the
    // same arm as an unknown uid. `Unsupported` (a platform whose core has no audit
    // file) is GNU's complaint too — there is no login name to find (spec card §6:
    // "Elsewhere `Unsupported` → `no login name`"). Any other error
    // (a malformed `GVNIX_TEST_LOGINUID`, docs/04 §0 row 0.122) names the call and stops,
    // as `applets/whoami` names its `GVNIX_TEST_IDS` (NOTES.md): the hook is mistyped, and
    // answering as if the system had no login would hide that.
    let uid = match ctx.login_uid() {
        Ok(uid) => uid,
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported => None,
        Err(e) => {
            return Err(RunError::Other(format!(
                "cannot get login UID: {}",
                error_text(&e)
            )));
        }
    };
    // The name of the entry the login uid has, or GNU's message and status 1.
    let name = match uid.and_then(|u| ctx.passwd_by_uid(u).ok().flatten()) {
        Some(p) => p.name,
        // `None`, an unknown uid or a database that cannot be read: all one complaint
        // (GNU's `getlogin` answers null for every one of them, spec card §7 pitfall 2,
        // as `applets/whoami`'s `user_name`).
        _ => {
            io.err_record(ErrRecord::new(crate::Logname::META.name, "no login name"));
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

    /// The real system: either the login uid has a passwd entry and its name is printed
    /// (exit 0), or there is no login name to print and GNU's complaint comes out
    /// (exit 1) — both are the real answer, and which one it is belongs to the machine,
    /// not the applet.
    #[test]
    fn the_real_system_answers_its_own_login() {
        let out = run::<crate::Logname>(&[], b"");
        if out.code == 0 {
            let name = String::from_utf8(out.stdout).expect("utf-8");
            assert!(name.ends_with('\n'), "one line: {name:?}");
            assert!(!name.trim().is_empty(), "a name was printed: {name:?}");
            assert!(out.stderr.is_empty());
        } else {
            assert_eq!(out.code, 1);
            assert!(out.stdout.is_empty(), "{:?}", out.stdout);
            assert_eq!(
                String::from_utf8_lossy(&out.stderr),
                "logname: no login name\n"
            );
        }
    }

    /// Spec card §7 pitfall 1: a login uid with a passwd entry — its name and a newline.
    #[test]
    fn a_known_login_uid_prints_its_name() {
        let dir = Scratch::new(NAMES);
        let out = run_env::<crate::Logname>(
            &[],
            b"",
            &[
                ("GVNIX_TEST_LOGINUID", "1000"),
                ("GVNIX_TEST_PASSWD", dir.path()),
            ],
        );
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout, b"ubuntu\n");
    }

    /// Spec card §7 pitfall 2, unset: GNU's message and status 1, nothing on stdout.
    ///
    /// This is also the case a kernel without audit support lands on: with no
    /// `/proc/self/loginuid` the core answers `Ok(None)` (api-0.124, pinned there in
    /// `gvnix-sys`'s tests), which is the `None` of the line above — the same
    /// "no login name", never the `cannot get login UID` error. The hook's `unset` is
    /// that `None`; nothing in `run.rs` has to know the file was missing.
    #[test]
    fn an_unset_login_uid_is_gnus_message_and_status_one() {
        let dir = Scratch::new(NAMES);
        let out = run_env::<crate::Logname>(
            &[],
            b"",
            &[
                ("GVNIX_TEST_LOGINUID", "unset"),
                ("GVNIX_TEST_PASSWD", dir.path()),
            ],
        );
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty(), "{:?}", out.stdout);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "logname: no login name\n"
        );
    }

    /// Spec card §7 pitfall 2, no passwd entry for the login uid: the same complaint.
    #[test]
    fn a_login_uid_without_an_entry_is_gnus_message_and_status_one() {
        let dir = Scratch::new(NAMES);
        let out = run_env::<crate::Logname>(
            &[],
            b"",
            &[
                ("GVNIX_TEST_LOGINUID", "4321"),
                ("GVNIX_TEST_PASSWD", dir.path()),
            ],
        );
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty(), "{:?}", out.stdout);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "logname: no login name\n"
        );
    }

    /// A database the hook names but that is not there: no name anywhere, and the same
    /// message (GNU's `getlogin` answers null for both).
    #[test]
    fn a_missing_fake_database_has_no_names() {
        let dir = Scratch::new(NAMES);
        let missing = format!("{}-not-there", dir.path());
        let out = run_env::<crate::Logname>(
            &[],
            b"",
            &[
                ("GVNIX_TEST_LOGINUID", "1000"),
                ("GVNIX_TEST_PASSWD", missing.as_str()),
            ],
        );
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "logname: no login name\n"
        );
    }

    /// A malformed `GVNIX_TEST_LOGINUID` is an error, never the real system (docs/04 §0
    /// row 0.122): the run says so and stops.
    #[test]
    fn an_unanswerable_login_has_no_uid() {
        let out = run_env::<crate::Logname>(&[], b"", &[("GVNIX_TEST_LOGINUID", "me")]);
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty());
        let e = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(e.starts_with("logname: cannot get login UID: "), "{e}");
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
                .join(format!("gvnix-logname-unit-{}-{name}", std::process::id()));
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
                eprintln!("logname: test: remove {}: {e}", self.0.display());
            }
        }
    }
}
