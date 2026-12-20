use crate::args::{Display, ReadlinkArgs};
use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;

// upstream: src/uu/readlink/src/readlink.rs (`uumain`, lines 37-51) and
// `canonicalize_and_print`/`print_link_with_newline` in the same file, rewritten against
// src/readlink.c:148-176, which is what the tests measure. Kept from upstream: the shape of
// the loop over the operands, `line_with` for the terminator (upstream `write_all` +
// `explicit_newline`), and the `-z` terminator. Different, because GNU 9.4 is the reference:
// the mode is one word resolved in `parse()` (`can_mode`, readlink.c:96), not three flags
// asked of clap in a fixed order; the quiet/verbose decision is one boolean decided by the
// option order, and a suppressed error still sets the exit status (upstream's `show_error`
// path returns `Err` and loses GNU's per-operand continuation); and the `-n`-with-several-
// operands warning is GNU's (readlink.c:148-153), which upstream does not print.

/// One operand's answer, as bytes: what GNU's `value` holds (readlink.c:158).
fn value(fs: &AuthFs, f: &OsStr, can: Option<CanonMode>) -> std::io::Result<Vec<u8>> {
    let p = Path::new(f);
    // `can_mode != -1 ? canonicalize_filename_mode (fname, can_mode)
    //                  : areadlink_with_size (fname, 63)` (readlink.c:158-160)
    let got = match can {
        Some(mode) => fs.canonicalize(p, mode),
        None => fs.read_link(p),
    }?;
    // the bytes of the name, unchanged: a link's target is printed exactly as it is stored
    // (spec card §7.1), and a canonical name is what the core's GNU resolver answered.
    Ok(got.as_os_str().as_encoded_bytes().to_vec())
}

// upstream: — (GNU's `main` loop, src/readlink.c:148-176)
pub fn run(a: &ReadlinkArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // glibc prints `--help`/`--version` inside the option loop and exits there
    // (readlink.c:135-136): nothing else is printed, and the status is success.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }

    // src/readlink.c:148-153: with more than one operand GNU warns that `-n` is ignored, once,
    // before any operand, and prints every name with its terminator. The warning is
    // `error (0, 0, …)`: it does not touch the exit status.
    let mut no_newline = a.no_newline;
    if a.files.len() > 1 && no_newline {
        no_newline = false;
        if io
            .err()
            .bytes(b"readlink: ignoring --no-newline with multiple arguments\n")
            == Flow::Stop
        {
            return Ok(Status::OK);
        }
    }

    let fs = ctx.fs();
    // readlink.c:159-165: `fputs (value, stdout); if (!no_newline) putchar (use_nuls ? 0 : '\n')`
    let term = if a.zero { 0u8 } else { b'\n' };
    for f in &a.files {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        match value(fs, f, a.can_mode) {
            Ok(v) => {
                let flow = if no_newline {
                    io.out().bytes(&v)
                } else {
                    io.out().line_with(&v, term)
                };
                if flow == Flow::Stop {
                    return Ok(Status::OK);
                }
            }
            // readlink.c:168-173:
            //   status = EXIT_FAILURE; if (verbose) error (0, errno, "%s", quotef (fname));
            // The failure is remembered whatever `-q`/`-v` say; only the message depends on
            // them. `soft_error` prints GNU's `readlink: <quoted>: <strerror>` and fails the
            // run the same way (04 §8); `set_failed` is the silent half of it.
            Err(e) => {
                if a.verbose {
                    if io.soft_error(Path::new(f), &e) == Flow::Stop {
                        return Ok(Status::OK);
                    }
                } else {
                    io.set_failed(1);
                }
            }
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{RunOutput, run};
    use std::os::unix::fs::symlink;

    /// A fixture tree, addressed by absolute paths: an in-process `testing::run` works in the
    /// process's own directory, and every path used here is absolute, so the case does not
    /// depend on it. (Relative operands against `ctx.cwd()` are the golden suite's business:
    /// every `tests/golden/*.yaml` case runs in its own case directory.)
    ///
    /// One tree per test, since `cargo test` runs these in parallel.
    fn fixtures() -> PathBuf {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("gvnix-readlink-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("d/e")).expect("mkdir d/e");
        std::fs::create_dir_all(dir.join("sub/deeper")).expect("mkdir sub/deeper");
        std::fs::write(dir.join("f"), b"x").expect("write f");
        std::fs::write(dir.join("d/e/g"), b"g").expect("write d/e/g");
        // a link with a relative target, unresolved by the default mode
        symlink("f", dir.join("l")).expect("symlink l");
        // a link to a directory, for `-e <link>/`
        symlink("d/e", dir.join("dl")).expect("symlink dl");
        // a chain: `chain` -> `l` -> `f`
        symlink("l", dir.join("chain")).expect("symlink chain");
        // a dangling link, and one whose target's parent is missing
        symlink("missing", dir.join("dang")).expect("symlink dang");
        symlink("nope/x", dir.join("deep")).expect("symlink deep");
        // a link whose target goes through a link: `<dir>/sub/deeper/up` -> `../../d/e`
        symlink("../../d/e", dir.join("sub/deeper/up")).expect("symlink up");
        // a cycle
        symlink("loop2", dir.join("loop1")).expect("symlink loop1");
        symlink("loop1", dir.join("loop2")).expect("symlink loop2");
        dir
    }

    /// One run in the fixture tree.
    struct T {
        dir: PathBuf,
    }

    impl T {
        fn new() -> T {
            T { dir: fixtures() }
        }
        fn at(&self, p: &str) -> String {
            self.dir.join(p).to_string_lossy().into_owned() // lint: allow(lossy) a test path
        }
        fn r(&self, args: &[&str]) -> RunOutput {
            run::<crate::Readlink>(args, b"")
        }
        /// stdout of a run that must succeed.
        fn ok(&self, args: &[&str]) -> String {
            let o = self.r(args);
            assert_eq!(
                o.code,
                0,
                "{args:?} stderr: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            String::from_utf8(o.stdout).expect("output is bytes of paths")
        }
        /// (code, stdout, stderr) of any run.
        fn full(&self, args: &[&str]) -> (u8, String, String) {
            let o = self.r(args);
            (
                o.code,
                String::from_utf8_lossy(&o.stdout).into_owned(),
                String::from_utf8_lossy(&o.stderr).into_owned(),
            )
        }
    }

    /// spec card §7.1 pitfall 1: with no mode option the answer is what `readlink(2)`
    /// returns — a stored target, never resolved, and nothing at all for a name that is not
    /// a link (no message, exit 1).
    #[test]
    fn the_default_prints_the_stored_target_of_a_link_only() {
        let t = T::new();
        assert_eq!(
            t.ok(&[&t.at("l")]),
            "f\n",
            "a relative target stays relative"
        );
        assert_eq!(
            t.ok(&[&t.at("chain")]),
            "l\n",
            "one readlink(2), no following"
        );
        assert_eq!(
            t.ok(&[&t.at("dang")]),
            "missing\n",
            "a dangling target is printed"
        );
        assert_eq!(t.ok(&[&t.at("dl")]), "d/e\n");
        // not a link: silence and failure (spec card §7.1)
        assert_eq!(t.full(&[&t.at("f")]), (1, String::new(), String::new()));
        assert_eq!(t.full(&[&t.at("d")]), (1, String::new(), String::new()));
        assert_eq!(t.full(&[&t.at("nope")]), (1, String::new(), String::new()));
        assert_eq!(t.full(&[""]), (1, String::new(), String::new()));
    }

    /// spec card §7.1 pitfall 2: `-v` is what turns the same failures into messages, with
    /// the `errno` the system call answered.
    #[test]
    fn verbose_names_the_error_of_each_failing_operand() {
        let t = T::new();
        assert_eq!(
            t.full(&["-v", &t.at("f")]),
            (
                1,
                String::new(),
                format!("readlink: {}: Invalid argument\n", t.at("f"))
            )
        );
        assert_eq!(
            t.full(&["-v", &t.at("nope")]),
            (
                1,
                String::new(),
                format!("readlink: {}: No such file or directory\n", t.at("nope"))
            )
        );
        // GNU's `quotef` quotes the empty name as `''` (measured; see `errors.yaml`)
        assert_eq!(
            t.full(&["-v", ""]),
            (
                1,
                String::new(),
                "readlink: '': No such file or directory\n".to_string()
            )
        );
        // a cycle is ELOOP, not the EINVAL of a plain file
        assert_eq!(
            t.full(&["-v", "-f", &t.at("loop1")]),
            (
                1,
                String::new(),
                format!(
                    "readlink: {}: Too many levels of symbolic links\n",
                    t.at("loop1")
                )
            )
        );
        // `-v` changes nothing about a successful operand
        assert_eq!(t.ok(&["-v", &t.at("l")]), "f\n");
    }

    /// `-q`/`-s` put the silence back, whichever order they were given in (readlink.c:125-131).
    #[test]
    fn quiet_and_silent_hide_the_messages_but_not_the_failure() {
        let t = T::new();
        for opts in [
            vec!["-q"],
            vec!["-s"],
            vec!["-v", "-q"],
            vec!["-v", "-s"],
            vec!["-q", "-v", "-s"],
            vec!["-vs"],
        ] {
            let name = t.at("f");
            let mut args: Vec<&str> = opts.clone();
            args.push(&name);
            assert_eq!(t.full(&args), (1, String::new(), String::new()), "{opts:?}");
        }
    }

    /// The canonicalizing modes: the answer is the resolved name, and what must exist differs.
    #[test]
    fn the_three_canonicalize_modes_differ_in_what_must_exist() {
        let t = T::new();
        let dir = t.dir.clone();
        let d = || format!("{}/f\n", dir.display());
        // a link, resolved: all three agree
        assert_eq!(t.ok(&["-f", &t.at("l")]), d());
        assert_eq!(t.ok(&["-e", &t.at("l")]), d());
        assert_eq!(t.ok(&["-m", &t.at("l")]), d());
        // a dangling link: `-f` and `-m` answer, `-e` refuses (the target must exist)
        let dang = format!("{}/missing\n", dir.display());
        assert_eq!(t.ok(&["-f", &t.at("dang")]), dang);
        assert_eq!(t.ok(&["-m", &t.at("dang")]), dang);
        assert_eq!(
            t.full(&["-v", "-e", &t.at("dang")]),
            (
                1,
                String::new(),
                format!("readlink: {}: No such file or directory\n", t.at("dang"))
            )
        );
        // a name whose next-to-last component is missing: `-m` alone answers
        // (spec card §7.3 pitfall 3)
        assert_eq!(
            t.full(&["-v", "-f", &t.at("nope/x/y")]),
            (
                1,
                String::new(),
                format!(
                    "readlink: {}: No such file or directory\n",
                    t.at("nope/x/y")
                )
            )
        );
        assert_eq!(
            t.full(&["-v", "-e", &t.at("nope/x/y")]),
            (
                1,
                String::new(),
                format!(
                    "readlink: {}: No such file or directory\n",
                    t.at("nope/x/y")
                )
            )
        );
        assert_eq!(
            t.ok(&["-m", &t.at("nope/x/y")]),
            format!("{}/nope/x/y\n", dir.display())
        );
        // `-m` also removes `.` and `..` lexically, without needing them to exist
        assert_eq!(
            t.ok(&["-m", &format!("{}/sub/../d/./e", dir.display())]),
            format!("{}/d/e\n", dir.display())
        );
        // a chain of links is followed component by component
        assert_eq!(t.ok(&["-f", &t.at("chain")]), d());
        assert_eq!(
            t.ok(&["-f", &t.at("sub/deeper/up/g")]),
            format!("{}/d/e/g\n", dir.display())
        );
    }

    /// spec card §7.3 pitfall 4: `-e` with a trailing slash on a link to a directory prints
    /// the directory; the slash asks for the directory the link leads to.
    #[test]
    fn a_trailing_slash_asks_for_the_directory_behind_the_link() {
        let t = T::new();
        let dir = t.dir.clone();
        assert_eq!(
            t.ok(&["-e", &format!("{}/dl/", dir.display())]),
            format!("{}/d/e\n", dir.display())
        );
        assert_eq!(
            t.ok(&["-e", &format!("{}/dl", dir.display())]),
            format!("{}/d/e\n", dir.display())
        );
        // a plain name that is not a directory is refused with a trailing slash
        assert_eq!(
            t.full(&["-e", &format!("{}/f/", dir.display())]),
            (1, String::new(), String::new())
        );
        // and `-m` never asks
        assert_eq!(
            t.ok(&["-m", &format!("{}/f/", dir.display())]),
            format!("{}/f\n", dir.display())
        );
    }

    /// spec card §7.3 pitfall 5: several operands print one line each, and one failure fails
    /// the run whatever the successes looked like.
    #[test]
    fn several_operands_print_one_line_each_and_any_failure_fails_the_run() {
        let t = T::new();
        assert_eq!(t.ok(&[&t.at("l"), &t.at("chain")]), "f\nl\n");
        assert_eq!(t.ok(&["-f", &t.at("l"), &t.at("f")]), {
            let d = t.dir.display().to_string();
            format!("{d}/f\n{d}/f\n")
        });
        // the successful ones still print, the failing one is silent, and the status is 1
        assert_eq!(
            t.full(&[&t.at("l"), &t.at("f"), &t.at("chain")]),
            (1, "f\nl\n".into(), String::new())
        );
        assert_eq!(
            t.full(&[&t.at("f"), &t.at("f")]),
            (1, String::new(), String::new())
        );
        // with `-v`, each failure gets its own message, in operand order
        let (code, out, err) = t.full(&["-v", &t.at("l"), &t.at("f"), &t.at("nope")]);
        assert_eq!((code, out), (1, "f\n".to_string()));
        assert_eq!(
            err,
            format!(
                "readlink: {}: Invalid argument\nreadlink: {}: No such file or directory\n",
                t.at("f"),
                t.at("nope")
            )
        );
    }

    /// `-z` replaces the newline with NUL, for every operand and every mode.
    #[test]
    fn zero_separates_each_name_with_nul() {
        let t = T::new();
        let o = t.r(&["-z", &t.at("l"), &t.at("chain")]);
        assert_eq!(o.code, 0);
        assert_eq!(o.stdout, b"f\0l\0");
        assert!(o.stderr.is_empty());
        let o = t.r(&["-z", "-e", &t.at("d")]);
        assert_eq!(o.stdout, format!("{}/d\0", t.dir.display()).into_bytes());
        // a failing operand prints nothing, not even a NUL
        let o = t.r(&["-z", &t.at("f")]);
        assert_eq!((o.code, o.stdout.as_slice()), (1, &[][..]));
    }

    /// `-n` drops the terminator. With one operand, that is the whole story.
    #[test]
    fn no_newline_prints_the_last_name_without_a_terminator() {
        let t = T::new();
        let o = t.r(&["-n", &t.at("l")]);
        assert_eq!((o.code, o.stdout.as_slice()), (0, &b"f"[..]));
        assert!(o.stderr.is_empty());
        let o = t.r(&["-n", "-e", &t.at("d")]);
        assert_eq!(o.stdout, format!("{}/d", t.dir.display()).into_bytes());
        // `-n` and `-z` together: GNU prints the value with neither (`-z` is unused)
        let o = t.r(&["-z", "-n", &t.at("l")]);
        assert_eq!((o.code, o.stdout.as_slice()), (0, &b"f"[..]));
        // a failing operand under `-n` still fails
        let o = t.r(&["-n", &t.at("f")]);
        assert_eq!((o.code, o.stdout.as_slice()), (1, &[][..]));
    }

    /// spec card §7.3 pitfall 6: `-n` with several operands is warned about once, ignored, and
    /// the names are printed with their newlines. The warning costs nothing in status.
    #[test]
    fn no_newline_with_several_operands_warns_and_prints_newlines() {
        let t = T::new();
        let o = t.r(&["-n", &t.at("l"), &t.at("chain")]);
        assert_eq!(o.code, 0, "GNU's warning is `error (0, 0, …)`");
        assert_eq!(o.stdout, b"f\nl\n");
        assert_eq!(
            o.stderr,
            b"readlink: ignoring --no-newline with multiple arguments\n"
        );
        // with a failure among them, the status is 1 and the warning is still there
        let (code, out, err) = t.full(&["-n", &t.at("l"), &t.at("f")]);
        assert_eq!((code, out), (1, "f\n".to_string()));
        assert_eq!(
            err,
            "readlink: ignoring --no-newline with multiple arguments\n".to_string()
        );
        // three operands: one warning, not one per operand
        let o = t.r(&["-n", &t.at("l"), &t.at("chain"), &t.at("l")]);
        assert_eq!(
            o.stderr,
            b"readlink: ignoring --no-newline with multiple arguments\n"
        );
        assert_eq!(o.stdout, b"f\nl\nf\n");
        // one operand: no warning at all
        let o = t.r(&["-n", &t.at("l")]);
        assert!(o.stderr.is_empty());
    }

    /// An empty operand is a name of zero bytes: `ENOENT`, and nothing printed without `-v`
    /// (measured against GNU; see `tests/golden/errors.yaml`).
    #[test]
    fn an_empty_operand_is_no_such_file() {
        let t = T::new();
        assert_eq!(t.full(&[""]), (1, String::new(), String::new()));
        assert_eq!(t.full(&["-f", ""]), (1, String::new(), String::new()));
        assert_eq!(t.full(&["-m", ""]), (1, String::new(), String::new()));
        for opts in [
            vec!["-v"],
            vec!["-v", "-f"],
            vec!["-v", "-m"],
            vec!["-v", "-e"],
        ] {
            let mut args = opts.clone();
            args.push("");
            assert_eq!(
                t.full(&args),
                (
                    1,
                    String::new(),
                    "readlink: '': No such file or directory\n".into()
                ),
                "{opts:?}"
            );
        }
        // `-` is a name too, not stdin
        assert_eq!(
            t.full(&["-v", "-"]),
            (
                1,
                String::new(),
                "readlink: -: No such file or directory\n".into()
            )
        );
    }

    /// A `--help`/`--version` run prints its text on stdout and exits 0, whatever else was
    /// given (readlink.c:135-136 ends the option loop there).
    #[test]
    fn display_runs_print_and_leave_the_status_at_zero() {
        let t = T::new();
        let o = t.r(&["--help"]);
        assert_eq!(o.code, 0);
        assert!(o.stderr.is_empty());
        assert!(
            String::from_utf8_lossy(&o.stdout).contains("-e, --canonicalize-existing"),
            "{}",
            String::from_utf8_lossy(&o.stdout)
        );
        let o = t.r(&["--version"]);
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout)
                .starts_with("readlink (gvnix, GNU coreutils compatible) 9.4\n")
        );
        assert!(o.stderr.is_empty());
        // no operand, and no "missing operand" error either
        let o = t.r(&["-f", "--help"]);
        assert_eq!(o.code, 0);
        assert!(!t.r(&["--version", &t.at("f")]).stdout.is_empty());
    }
}
