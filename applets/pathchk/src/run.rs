use gvnix_applet_api::prelude::*;

use crate::args::Display;

/// `pathchk` (spec card §1): check every NAME operand and report the bad ones, in
/// order, one message each — GNU's `main` loop, adapted: `error()` becomes an error
/// record on `:err` (04 §8, api-0.32), which sets the status to 1, and the file system
/// is reached only through the run's [`AuthFs`] (never `std::fs`, spec card §1).
///
/// upstream: src/uu/pathchk/src/pathchk.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`uumain`'s check loop and `check_path`), adapted: the checks themselves live in
/// `src/upstream/pathchk.rs` and follow GNU 9.4's order (the five places upstream
/// differs are in `UPSTREAM.md`); every operand is checked even after a bad one
/// (spec card §2), and the loop goes on (one message per bad name, exit 1 if any was
/// bad).
pub fn run(
    a: &crate::args::PathchkArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `--help`/`--version` print and succeed; no name is processed (glibc exits from
    // the option loop). The help text is GNU's byte for byte; the version text is
    // gvnix's (NOTES.md, `args::help_text`/`args::version_text`).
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
    let prog = crate::Pathchk::META.name;
    // The file-system limits of the directories above the operands are asked once per
    // run (05 §G10: GNU keeps its `pathconf` answers; a `statfs` per name was 2x GNU).
    let mut limits = crate::upstream::pathchk::FsLimits::new();
    for name in &a.names {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        // The first check that fails is the name's only message (spec card §7); a good
        // name prints nothing. `check_path` never stops the loop: every operand is
        // checked even after a bad one (spec card §2).
        crate::upstream::pathchk::check_path(name, a.mode, ctx.fs(), &mut limits, io, prog);
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};

    /// An in-process run (`04` testing harness). Every expectation below was checked
    /// with `cargo xtask gnu-run pathchk -- <args>`.
    fn r(args: &[&str]) -> RunOutput {
        run::<crate::Pathchk>(args, b"")
    }

    /// stderr, asserting the exit code is 1.
    fn se(args: &[&str]) -> String {
        let out = r(args);
        assert_eq!(out.code, 1, "{args:?} stdout: {:?}", out.stdout);
        assert!(out.stdout.is_empty(), "{args:?}");
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    /// A good name prints nothing and exits 0, in every mode (spec card §1; measured).
    #[test]
    fn good_names_are_silent() {
        for args in [
            &["a/b/c"][..],
            &["-p", "a"][..],
            &["-p", "A-Z.0_-"][..],
            &["-P", "a"][..],
            &["-P", "a//b"][..],
            &["--portability", "a"][..],
            &["-pP", "a"][..],
            &["-"][..], // `-` is a name: it exists, so it is good (pitfall 3)
        ] {
            let out = r(args);
            assert_eq!(out.code, 0, "{args:?} stderr: {:?}", out.stderr);
            assert!(out.stderr.is_empty(), "{args:?}");
        }
    }

    /// A bad name: one message on stderr, exit 1 (spec card §1; the wording is GNU's,
    /// measured).
    #[test]
    fn bad_names_are_reported() {
        assert_eq!(
            se(&["-p", "aé"]),
            "pathchk: non-portable character \u{2018}é\u{2019} in file name 'aé'\n"
        );
        assert_eq!(
            se(&["-p", "a b/c"]),
            "pathchk: non-portable character \u{2018} \u{2019} in file name 'a b/c'\n"
        );
        assert_eq!(
            se(&["-P", "--", "-x"]),
            "pathchk: leading '-' in a component of file name '-x'\n"
        );
        // without `--`, `-x` is an option, not a name (measured: `invalid option -- 'x'`)
        assert_eq!(
            r(&["-P", "-x"]).code,
            1,
            "`-P -x` is a usage error, not a dash check"
        );
        assert_eq!(
            se(&["-P", "a/-b"]),
            "pathchk: leading '-' in a component of file name 'a/-b'\n"
        );
        assert_eq!(se(&["-p", ""]), "pathchk: empty file name\n");
        assert_eq!(se(&["-P", ""]), "pathchk: empty file name\n");
        assert_eq!(se(&["--portability", ""]), "pathchk: empty file name\n");
    }

    /// Every operand is checked even after a bad one, in order, and the status is 1 if
    /// any was bad (spec card §2; measured: `-p good 'a b'` reports only `a b`).
    #[test]
    fn all_operands_are_checked() {
        assert_eq!(
            se(&["-p", "good", "a b", "c d"]),
            "pathchk: non-portable character \u{2018} \u{2019} in file name 'a b'\n\
             pathchk: non-portable character \u{2018} \u{2019} in file name 'c d'\n"
        );
        // with `-P`: two names, two messages, in order (`--` first: a bare `-x` would
        // be an option, not a name)
        assert_eq!(
            se(&["-P", "--", "-x", "ok", "-y"]),
            "pathchk: leading '-' in a component of file name '-x'\n\
             pathchk: leading '-' in a component of file name '-y'\n"
        );
        // a good name prints nothing, even between bad ones
        let out = r(&["-p", "a b", "good", "c d"]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "pathchk: non-portable character \u{2018} \u{2019} in file name 'a b'\n\
             pathchk: non-portable character \u{2018} \u{2019} in file name 'c d'\n"
        );
    }

    /// Pitfall 6: options after the first operand are names. In default mode a name
    /// that does not exist is silent (pitfall 3), so `x --version` exits 0; with
    /// `--portability` the leading `-` fires first (measured).
    #[test]
    fn option_after_operand_is_a_name() {
        assert_eq!(
            se(&["--portability", "x", "--version"]),
            "pathchk: leading '-' in a component of file name '--version'\n"
        );
        let out = r(&["x", "--version"]);
        assert_eq!(out.code, 0, "{:?}", out.stderr);
        assert!(out.stderr.is_empty());
        // `--` before any operand ends option parsing; after one it is a name
        assert_eq!(
            se(&["-P", "--", "-x"]),
            "pathchk: leading '-' in a component of file name '-x'\n"
        );
        // after an operand `--` and `-y` are both names; neither exists (pitfall 3)
        let out = r(&["x", "--", "-y"]);
        assert_eq!(out.code, 0, "{:?}", out.stderr);
        assert!(out.stderr.is_empty());
    }

    /// Pitfall 3, the file-system branch (measured): a name that exists is good without
    /// any length check; `ENOENT` goes on to the limits; any other error is the message
    /// with the name quoted GNU's `quotef` (only when needed; the empty name's `''`).
    /// The names below are in the run's own directory, so the test does not care what
    /// the process working directory is.
    #[test]
    fn filesystem_branch() {
        // `/etc/passwd/x` is ENOTDIR on every platform the suite runs on (measured);
        // `quotef` leaves a name that needs no quoting bare (measured, job 222)
        assert_eq!(
            se(&["/etc/passwd/x"]),
            "pathchk: /etc/passwd/x: Not a directory\n"
        );
        // …and quotes it when the name needs it (GNU `quotef`, measured, job 222)
        assert_eq!(
            se(&["/etc/passwd/a b"]),
            "pathchk: '/etc/passwd/a b': Not a directory\n"
        );
        assert_eq!(
            se(&["/etc/passwd/it's"]),
            "pathchk: \"/etc/passwd/it's\": Not a directory\n"
        );
        // the empty name: quoted, the one exception (pitfall 3, measured)
        assert_eq!(se(&[""]), "pathchk: '': No such file or directory\n");
        // a name that does not exist, within every limit: good, silently
        let out = r(&["no-such-name-in-this-test-42"]);
        assert_eq!(out.code, 0, "{:?}", out.stderr);
        assert!(out.stderr.is_empty());
        // a 256-character component without `-p`, under a directory that does not
        // exist: the lookup fails at the directory (ENOENT), so the limits are
        // checked with the file system's (Linux: 255 from `statfs` of `.`); the
        // component is over it (measured: `no-such-dir/256a` reports the component).
        // A bare 256-character name is refused by the kernel itself (ENAMETOOLONG,
        // `File name too long`, pitfall 3) — asserted below.
        let long = "a".repeat(256);
        let out = r(&[&format!("no-such-dir-42/{long}")]);
        assert_eq!(out.code, 1);
        assert!(
            String::from_utf8_lossy(&out.stderr).starts_with(
                "pathchk: limit 255 exceeded by length 256 of file name component \u{2018}"
            ),
            "{:?}",
            out.stderr
        );
        // the bare name: the kernel answers first (measured: `<256 a's>: File name
        // too long`, the name unquoted)
        let out = r(&[&long]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!("pathchk: {long}: File name too long\n")
        );
    }

    /// Pitfall 4, the `-p` limits (measured): the whole name over 255, then a component
    /// over 14.
    #[test]
    fn posix_limits() {
        let name256 = "a".repeat(256);
        assert_eq!(
            se(&["-p", &name256]),
            format!(
                "pathchk: limit 255 exceeded by length 256 of file name '{}'\n",
                name256
            )
        );
        let comp15 = "a".repeat(15);
        assert_eq!(
            se(&["-p", &comp15]),
            "pathchk: limit 14 exceeded by length 15 of file name component \u{2018}aaaaaaaaaaaaaaa\u{2019}\n"
        );
        // the whole name first (measured: `-p <20 a's>/236 a's>` reports the name)
        let both = format!("{}/{}", "a".repeat(20), "a".repeat(236));
        assert_eq!(
            se(&["-p", &both]),
            format!(
                "pathchk: limit 255 exceeded by length 257 of file name '{}'\n",
                both
            )
        );
        // 255 single-character bytes are one component of 255: the component limit
        // fires, not the name limit (measured)
        let out = se(&["-p", &"a".repeat(255)]);
        assert!(
            out.starts_with(
                "pathchk: limit 14 exceeded by length 255 of file name component \u{2018}"
            ),
            "{out:?}"
        );
        // 254 = seventeen 14-character components: within every limit (measured)
        let k17: Vec<String> = (0..17).map(|_| "a".repeat(14)).collect();
        assert_eq!(r(&["-p", &k17.join("/")]).code, 0);
        assert_eq!(r(&["-p", &"a".repeat(14)]).code, 0);
        assert_eq!(r(&["-p", &format!("{}/x", "a".repeat(14))]).code, 0);
        // one more character: the name limit
        assert_eq!(r(&["-p", &format!("{}/a", k17.join("/"))]).code, 1);
    }

    /// Pitfall 2, the character check: one character, multibyte kept whole, the
    /// character quoted ‘’, the name quoted '' (measured; the tab row shows the
    /// shell-escape-always quoting of the name).
    #[test]
    fn non_portable_characters() {
        assert_eq!(
            se(&["-p", "it's-x"]),
            "pathchk: non-portable character \u{2018}'\u{2019} in file name \"it's-x\"\n"
        );
        assert_eq!(
            se(&["-p", &format!("a{}b", '\t')]),
            "pathchk: non-portable character \u{2018}\\t\u{2019} in file name 'a'$'\\t''b'\n"
        );
        // only the first bad character is reported (measured: `éÿ` reports `é`)
        assert_eq!(
            se(&["-p", "éÿ"]),
            "pathchk: non-portable character \u{2018}é\u{2019} in file name 'éÿ'\n"
        );
    }

    /// `--help`/`--version`: stdout, exit 0, GNU's text for the first, gvnix's for the
    /// second (NOTES.md).
    #[test]
    fn help_and_version_go_to_stdout_with_exit_0() {
        let h = r(&["--help"]);
        assert_eq!(h.code, 0, "{:?}", h.stderr);
        assert!(h.stderr.is_empty());
        let text = String::from_utf8(h.stdout.clone()).expect("help is UTF-8");
        assert_eq!(text, crate::args::help_text());
        assert!(text.starts_with("Usage: pathchk [OPTION]... NAME...\n"));
        let v = r(&["--version"]);
        assert_eq!(v.code, 0, "{:?}", v.stderr);
        assert!(
            String::from_utf8_lossy(&v.stdout)
                .starts_with("pathchk (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    /// No operand: the usage error, GNU's wording (pitfall 7).
    #[test]
    fn no_operand_is_a_usage_error() {
        let out = r(&[]);
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"pathchk: missing operand\nTry 'pathchk --help' for more information.\n"
        );
    }
}
