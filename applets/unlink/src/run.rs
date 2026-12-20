use std::path::Path;

use gvnix_applet_api::prelude::*;

/// `unlink`: remove the one `FILE` operand (spec card §1).
///
/// The removal goes through the core (`ctx.fs().remove_file`, the same call `rm` makes
/// for an argument it removes, src/remove.c:391-403 / `applets/rm/src/run.rs`
/// `remove_at`'s `Loc::Arg` arm), so the auth policy sees it as `ActionClass::Delete`
/// before it happens and never `std::fs` is called. GNU 9.4's `unlink.c` is the whole
/// of this: no options but `--help`/`--version`, one operand, one `unlink(2)` (via
/// `unlinkat` on the operand path), and
///
/// ```c
/// if (unlink (av[optind]) != 0)
///   error (0, errno, _("cannot unlink %s"), quoteaf (av[optind]));
/// ```
///
/// — the message is `cannot unlink <quoted>: <strerror>` with GNU's `quoteaf`
/// (shell-escape-always) quoting, and the record carries the errno for the router
/// (04 §8), as `rm`'s `cannot_remove` does.
pub fn run(
    a: &crate::args::UnlinkArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // GNU answers `--help`/`--version` inside its option loop and exits there, before it
    // looks at an operand (measured: `unlink --version f` prints the version text). The
    // bytes are the applet's own, so they go out as text, the way `printenv`'s do.
    if let Some(d) = a.display {
        let text = match d {
            crate::args::Display::Help => crate::args::help_text(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    // `parse` has made the operands exactly one (spec card §2).
    let path = Path::new(&a.operands[0]);
    match ctx.fs().remove_file(path) {
        Ok(()) => {}
        Err(e) => cannot_unlink(io, path, &e),
    }
    Ok(io.status())
}

/// `error (0, errno, "cannot unlink %s", quoteaf (…))` and then the strerror: the quoting
/// is GNU's `quoteaf` (shell-escape-always), the record carries the errno and the code
/// (04 §8), the status becomes 1, and the stage's output is flushed first
/// (`StageIo::err_record`, glibc's `error()` order) — the same shape as `rm`'s
/// `cannot_remove`.
fn cannot_unlink(io: &mut StageIo, p: &Path, e: &std::io::Error) {
    let _ = io.err_record(
        ErrRecord::new(
            crate::Unlink::META.name,
            format!(
                "cannot unlink {}: {}",
                quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways),
                error_text(e)
            ),
        )
        .path(p)
        .io(e),
    );
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// A scratch directory of our own, named with the process id like
    /// `applets/rm/src/run.rs`: another test process must not be removing these names
    /// while they are being checked. It is a guard: `Drop` takes the directory down, so
    /// a failing test does not leave one behind.
    pub(crate) struct Scratch(PathBuf);

    impl AsRef<Path> for Scratch {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn dir(name: &str) -> Scratch {
        let d =
            std::env::temp_dir().join(format!("gvnix-unlink-run-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))
            .expect("chmod scratch");
        Scratch(d)
    }

    /// A stage context whose working directory is `d`, the way the dispatcher builds one
    /// (`testing::run` calls the same constructor with `"."`, api-0.6), and the codeset
    /// that decides how a name is quoted in a message: `LC_ALL=C.UTF-8`, as `testing::run`
    /// and the golden harness give a stage.
    fn ctx_at(d: &Path, cancelled: bool) -> RunCtx {
        let mut env: std::collections::BTreeMap<OsString, OsString> =
            std::collections::BTreeMap::new();
        env.insert(OsString::from("LC_ALL"), OsString::from("C.UTF-8"));
        RunCtx::new(
            d.to_path_buf(),
            env,
            0,
            Arc::new(std::sync::atomic::AtomicBool::new(cancelled)),
        )
    }

    /// A shared byte sink, like the one `gvnix_applet_api::testing` builds.
    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("not poisoned").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Runs the applet in `d` exactly as the dispatcher does and returns the exit status
    /// and both streams as text. The arguments are bytes: `testing::run` takes `&str` and
    /// runs in the process's own directory, and one thing `unlink` has to get right is a
    /// name that is not text (the ported upstream test `test_unlink_non_utf8_paths`).
    fn run_in(d: &Path, argv: &[&OsStr]) -> (u8, String, String) {
        let applet = gvnix_applet_api::Registration::new::<crate::Unlink>().applet();
        let mut full: Vec<OsString> = vec![OsString::from("unlink")];
        full.extend(argv.iter().map(|a| a.to_os_string()));
        let out = Buf::default();
        let err = Buf::default();
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(out.clone()),
            Box::new(err.clone()),
        );
        let mut ctx = ctx_at(d, false);
        let code = applet.main(full, &mut ctx, &mut io);
        drop(io);
        let take = |b: &Buf| -> String {
            String::from_utf8_lossy(&b.0.lock().expect("not poisoned")).into_owned()
        };
        (code, take(&out), take(&err))
    }

    fn s(b: &[u8]) -> OsString {
        <OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b).to_os_string()
    }

    /// The whole applet end to end, in the process: the removal is GNU's, the errors are
    /// GNU's, and the scratch directory is gone either way (pitfalls 3-6, measured with
    /// `cargo xtask gnu-run unlink -- …`).
    #[test]
    fn runs_in_process() {
        let d = dir("runs");
        // pitfall 6 / §8 `unlink-file`: nothing on stdout on success, exit 0
        std::fs::write(d.join("f"), b"x").expect("write");
        let (code, out, err) = run_in(&d, &[OsStr::new("f")]);
        assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
        assert!(!d.join("f").exists(), "the file is gone");

        // pitfall 5 / §8 `unlink-symlink`: the link goes, the target stays
        std::fs::write(d.join("t"), b"target").expect("write");
        std::os::unix::fs::symlink("t", d.join("lk")).expect("symlink");
        let (code, out, err) = run_in(&d, &[OsStr::new("lk")]);
        assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
        assert!(!d.join("lk").exists(), "the link is gone");
        assert_eq!(std::fs::read(d.join("t")).expect("read"), b"target");

        // pitfall 3 / §8 `unlink-missing`
        let (code, out, err) = run_in(&d, &[OsStr::new("nonexist")]);
        assert_eq!(code, 1);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "unlink: cannot unlink 'nonexist': No such file or directory\n"
        );

        // pitfall 4 / §8 `unlink-dir`: EISDIR, and the directory is not removed
        std::fs::create_dir(d.join("dd")).expect("mkdir");
        let (code, _, err) = run_in(&d, &[OsStr::new("dd")]);
        assert_eq!(code, 1);
        assert_eq!(err, "unlink: cannot unlink 'dd': Is a directory\n");
        assert!(d.join("dd").exists(), "never rmdir it");

        // pitfall 1 / §8 `unlink-no-operand`, and `unlink --` is the same
        for argv in [vec![], vec![OsStr::new("--")]] {
            let (code, _, err) = run_in(&d, &argv);
            assert_eq!(code, 1, "{argv:?}");
            assert_eq!(
                err,
                "unlink: missing operand\nTry 'unlink --help' for more information.\n"
            );
        }

        // pitfall 2 / §8 `unlink-extra-operand`: GNU's curly quotes
        let (code, _, err) = run_in(&d, &[OsStr::new("f2"), OsStr::new("b")]);
        assert_eq!(code, 1);
        assert_eq!(
            err,
            "unlink: extra operand \u{2018}b\u{2019}\n\
             Try 'unlink --help' for more information.\n"
        );

        // a name that is not text: the bytes reach `unlink` as they are
        let odd = s(b"odd_\xFF\xFE");
        std::fs::write(d.join(&odd), b"y").expect("write odd");
        let (code, _, err) = run_in(&d, &[&odd]);
        assert_eq!((code, err.as_str()), (0, ""));
        assert!(!d.join(&odd).exists());
    }

    /// `--help` and `--version` print the applet's texts and exit 0 without touching the
    /// file system (GNU answers them inside its option loop: measured,
    /// `unlink --version f` is the version text).
    #[test]
    fn help_and_version_print_and_succeed() {
        let d = dir("display");
        let (code, out, err) = run_in(&d, &[OsStr::new("--help")]);
        assert_eq!(code, 0, "{err}");
        assert!(out.contains("Usage: unlink FILE"), "{out}");
        assert!(out.contains("--help") && out.contains("--version"), "{out}");
        assert_eq!(err, "");
        let (code, out, _) = run_in(&d, &[OsStr::new("--version")]);
        assert_eq!(code, 0);
        assert!(
            out.starts_with("unlink (gvnix, GNU coreutils compatible) 9.4\n"),
            "{out}"
        );
        // the option that comes first is the one answered, and an option after it is
        // never looked at (the core truncates there, 04 §2)
        let (code, out, _) = run_in(&d, &[OsStr::new("--version"), OsStr::new("--help")]);
        assert_eq!(code, 0);
        assert!(
            out.starts_with("unlink (gvnix, GNU coreutils compatible) 9.4\n"),
            "{out}"
        );
        // but `-h` and `-V` are invalid options, as GNU's (empty optstring) makes them
        for flag in ["-h", "-V"] {
            let (code, out, err) = run_in(&d, &[OsStr::new(flag)]);
            assert_eq!(code, 1, "{flag}");
            assert_eq!(out, "");
            assert_eq!(
                err,
                format!("unlink: invalid option -- '{}'\n", &flag[1..])
                    + "Try 'unlink --help' for more information.\n"
            );
        }
    }

    /// A cancelled stage stops before the removal (G7.5): nothing is removed.
    #[test]
    fn cancelled_stops_before_removing() {
        let d = dir("cancelled");
        std::fs::write(d.join("f"), b"x").expect("write");
        let applet = gvnix_applet_api::Registration::new::<crate::Unlink>().applet();
        let out = Buf::default();
        let err = Buf::default();
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(out),
            Box::new(err),
        );
        let mut ctx = ctx_at(&d, true);
        let argv: Vec<OsString> = vec![OsString::from("unlink"), OsString::from("f")];
        let code = applet.main(argv, &mut ctx, &mut io);
        assert_ne!(code, 0);
        assert!(d.join("f").exists(), "a cancelled stage removes nothing");
    }

    /// An operand that is a directory under a path is still EISDIR, never a walk (the
    /// card: no directories, no recursion): the directory keeps its entries.
    #[test]
    fn a_directory_operand_is_never_a_walk() {
        let d = dir("nodirs");
        std::fs::create_dir_all(d.join("dd/sub")).expect("mkdir");
        std::fs::write(d.join("dd/sub/f"), b"x").expect("write");
        let (code, _, err) = run_in(&d, &[OsStr::new("dd/sub")]);
        assert_eq!(code, 1);
        assert_eq!(err, "unlink: cannot unlink 'dd/sub': Is a directory\n");
        assert!(d.join("dd/sub/f").exists(), "nothing below it is touched");
    }
}
