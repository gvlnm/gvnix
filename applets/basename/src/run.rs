use crate::args::Display;
use crate::upstream::basename;
use gvnix_applet_api::prelude::*;

/// `basename` (spec card §1): compute the basename of every NAME operand and write it,
/// terminated by `\n` or by NUL under `-z`. It never reads an input port and never touches
/// the file system (§7.4), so there are no operands to open and no soft errors to report.
///
/// upstream: src/uu/basename/src/basename.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`uumain`'s output loop), adapted: `stdout()`/`write_all`/`write!` become `io.out()`,
/// `uucore::line_ending::LineEnding::from_zero_flag` becomes the terminator byte, and a
/// closed downstream is `Flow::Stop` rather than a write error (04 §4).
pub fn run(
    a: &crate::args::BasenameArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `--help`/`--version` print and succeed; no name is processed (glibc exits from the
    // option loop). The text is ours — see NOTES.md and `args::help_text`.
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
    let term = if a.zero { 0u8 } else { b'\n' };
    let mut buf: Vec<u8> = Vec::new();
    for name in &a.names {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        buf.clear();
        buf.extend_from_slice(&basename(name, &a.suffix));
        // `line_with` emits the row in structured mode and the bytes + terminator in text
        // mode, so the `-z` terminator is the only difference between the two flags.
        if io.out().line_with(&buf, term) == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};

    /// An in-process run (`04` testing harness). Every expectation below was checked with
    /// `cargo xtask gnu-run basename -- <args>`.
    fn r(args: &[&str]) -> RunOutput {
        run::<crate::Basename>(args, b"")
    }

    /// stdout, asserting the exit code is 0.
    fn so(args: &[&str]) -> Vec<u8> {
        let out = r(args);
        assert_eq!(out.code, 0, "{args:?} stderr: {:?}", out.stderr);
        out.stdout
    }

    /// The two forms of every spec card §7 pitfall, at run level.
    #[test]
    fn strips_the_directory_and_the_suffix() {
        assert_eq!(so(&["/usr/bin/sort"]).as_slice(), b"sort\n");
        assert_eq!(so(&["include/stdio.h", ".h"]).as_slice(), b"stdio\n");
        assert_eq!(so(&["/etc/passwd"]).as_slice(), b"passwd\n");
        assert_eq!(so(&["a/b", ""]).as_slice(), b"b\n");
    }

    #[test]
    fn trailing_slashes_are_removed_first() {
        assert_eq!(so(&["a/b/"]).as_slice(), b"b\n");
        assert_eq!(so(&["/a/b/"]).as_slice(), b"b\n");
        assert_eq!(so(&["foo/bar///"]).as_slice(), b"bar\n");
        assert_eq!(so(&["//foo//"]).as_slice(), b"foo\n");
    }

    #[test]
    fn a_root_stays_a_root() {
        assert_eq!(so(&["/"]).as_slice(), b"/\n");
        assert_eq!(so(&["//"]).as_slice(), b"/\n");
        assert_eq!(so(&["///"]).as_slice(), b"/\n");
    }

    #[test]
    fn a_suffix_equal_to_the_whole_name_is_kept() {
        assert_eq!(so(&[".h", ".h"]).as_slice(), b".h\n");
        assert_eq!(so(&["/foo/bar/baz", "baz"]).as_slice(), b"baz\n");
        assert_eq!(so(&["-s", ".hidden", ".hidden"]).as_slice(), b".hidden\n");
    }

    #[test]
    fn dots_are_names_like_any_other() {
        assert_eq!(so(&["/."]).as_slice(), b".\n");
        assert_eq!(so(&["./"]).as_slice(), b".\n");
        assert_eq!(so(&["foo/./"]).as_slice(), b".\n");
        assert_eq!(so(&[".."]).as_slice(), b"..\n");
    }

    #[test]
    fn multiple_names_and_suffix_option() {
        assert_eq!(so(&["-a", "a/b", "c/d"]).as_slice(), b"b\nd\n");
        assert_eq!(so(&["--multiple", "/x/y", "z"]).as_slice(), b"y\nz\n");
        assert_eq!(so(&["-s", ".h", "a.h", "b.h"]).as_slice(), b"a\nb\n");
        assert_eq!(
            so(&["-as", ".h", "foo.c", "bar.c", "bar.h"]).as_slice(),
            b"foo.c\nbar.c\nbar\n"
        );
        // the last `-s` wins, as in GNU
        assert_eq!(so(&["-s", ".h", "-s", ".c", "foo.c"]).as_slice(), b"foo\n");
        assert_eq!(
            so(&["-s", ".h", "-s", ".c", "foo.h"]).as_slice(),
            b"foo.h\n"
        );
    }

    #[test]
    fn zero_terminates_with_nul() {
        assert_eq!(so(&["-z", "-a", "/x/y", "/p/q"]).as_slice(), b"y\0q\0");
        assert_eq!(so(&["--zero", "/foo/bar"]).as_slice(), b"bar\0");
        // `-z` does not imply `-a` (GNU's `-z` is orthogonal)
        assert_eq!(so(&["-z", "foo.c", "c"]).as_slice(), b"foo.\0");
    }

    #[test]
    fn options_stop_at_the_first_operand_like_gnu_does() {
        // GNU's optstring is `+a s: z`: `-s` after an operand is a name/suffix, not a flag.
        assert_eq!(so(&["a-a", "-a"]).as_slice(), b"a\n");
        assert_eq!(so(&["a--help", "--help"]).as_slice(), b"a\n");
        assert_eq!(so(&["a-s", "-s"]).as_slice(), b"a\n");
        assert_eq!(so(&["a-z", "-z"]).as_slice(), b"a\n");
        assert_eq!(so(&["x", "-s"]).as_slice(), b"x\n");
        assert_eq!(so(&["-a", "x", "-s"]).as_slice(), b"x\n-s\n");
        assert_eq!(so(&["--", "-a"]).as_slice(), b"-a\n");
        assert_eq!(so(&["-a", "--", "-x"]).as_slice(), b"-x\n");
        assert_eq!(so(&["-"]).as_slice(), b"-\n");
        assert_eq!(so(&[""]).as_slice(), b"\n");
        // after an operand even `--` is an operand (GNU prints it)
        assert_eq!(so(&["-a", "x", "--", "-y"]).as_slice(), b"x\n--\n-y\n");
        // `-s` in a cluster takes the rest of the cluster as its value, and glibc takes the
        // next argv as a value even when it looks like an option
        assert_eq!(so(&["-sz", ".h", "x.h"]).as_slice(), b".h\nx.h\n");
        assert_eq!(so(&["-s", "-a", "x/y"]).as_slice(), b"y\n");
        assert_eq!(so(&["-sa", ".h", "x.h"]).as_slice(), b".h\nx.h\n");
    }

    #[test]
    fn usage_errors_are_gnu_text_with_exit_1() {
        let e = r(&[]);
        assert_eq!(e.code, 1);
        assert!(e.stdout.is_empty());
        assert_eq!(
            e.stderr,
            b"basename: missing operand\nTry 'basename --help' for more information.\n"
        );
        let e = r(&["a", "b", "c"]);
        assert_eq!(e.code, 1);
        assert_eq!(
            e.stderr,
            "basename: extra operand \u{2018}c\u{2019}\nTry 'basename --help' for more information.\n"
                .as_bytes()
        );
        let e = r(&["a", "-s", ".h", "b.h"]);
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr).contains("extra operand \u{2018}.h\u{2019}"),
            "{:?}",
            String::from_utf8_lossy(&e.stderr)
        );
        // an unknown option: GNU's wording, exit 1
        let e = r(&["-q", "/x"]);
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr).starts_with("basename: invalid option -- 'q'"),
            "{:?}",
            String::from_utf8_lossy(&e.stderr)
        );
        let e = r(&["--definitely-invalid"]);
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr)
                .starts_with("basename: unrecognized option '--definitely-invalid'"),
            "{:?}",
            String::from_utf8_lossy(&e.stderr)
        );
    }

    #[test]
    fn a_suffix_option_without_a_value_is_gnus_error() {
        // api-0.4: the core checks a `+` command up to its first operand (04 §2), so these
        // glibc messages are the core's, not the applet's.
        for (args, want) in [
            (&["-s"][..], "option requires an argument -- 's'"),
            (&["--suffix"][..], "option '--suffix' requires an argument"),
            (&["-as"][..], "option requires an argument -- 's'"),
        ] {
            let e = r(args);
            assert_eq!(e.code, 1, "{args:?}");
            let want = format!("basename: {want}\nTry 'basename --help' for more information.\n");
            assert_eq!(String::from_utf8_lossy(&e.stderr), want, "{args:?}");
        }
    }

    #[test]
    fn help_and_version_go_to_stdout_with_exit_0() {
        let h = r(&["--help"]);
        assert_eq!(h.code, 0, "stderr {:?}", String::from_utf8_lossy(&h.stderr));
        let text = String::from_utf8(h.stdout.clone()).expect("help is UTF-8");
        assert!(text.contains("Usage: basename NAME [SUFFIX]"), "{text}");
        for o in ["-a", "--multiple", "-s", "--suffix", "-z", "--zero"] {
            assert!(text.contains(o), "{o} missing from --help:\n{text}");
        }
        let v = r(&["--version"]);
        assert_eq!(v.code, 0);
        assert!(
            String::from_utf8(v.stdout)
                .expect("UTF-8")
                .starts_with("basename"),
        );
        // glibc handles `--help`/`--version` inside the option loop: they win over the
        // `-s`-without-a-value and missing-operand errors that follow them
        for args in [
            &["--help", "-s"][..],
            &["--version", "-s"][..],
            &["--he"][..],
        ] {
            let out = r(args);
            assert_eq!(out.code, 0, "{args:?} {:?}", out.stderr);
            assert!(!out.stdout.is_empty(), "{args:?}");
        }
        // … while after an operand they are plain names (GNU's `+`)
        assert_eq!(so(&["x", "--help"]).as_slice(), b"x\n");
        assert_eq!(so(&["--suffix", "--help", "a.h"]).as_slice(), b"a.h\n");
        // `-h`/`-V` are not options of GNU basename 9.4
        for f in ["-h", "-V"] {
            let e = r(&[f]);
            assert_eq!(e.code, 1, "{f} must be rejected like GNU does");
            let c = f.trim_start_matches('-').to_string();
            assert!(
                String::from_utf8_lossy(&e.stderr).contains(&format!("invalid option -- '{c}'")),
                "{:?}",
                String::from_utf8_lossy(&e.stderr)
            );
        }
        // glibc leaves the option loop at `--help`/`--version`: nothing after one of them is
        // ever looked at, so an invalid option that follows is not an error (api-0.4 puts
        // that order in the core, 04 §2 — the applet just sees the flag).
        for (args, want) in [
            (&["--help", "--definitely-invalid"][..], "help"),
            (&["--version", "--definitely-invalid"][..], "version"),
            (&["--he", "-q"][..], "help"),
            (&["--ver", "-s"][..], "version"),
        ] {
            let out = r(args);
            assert_eq!(
                out.code,
                0,
                "{args:?} stderr: {:?}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.stderr.is_empty(), "{args:?}");
            assert_eq!(
                out.stdout,
                r(&[if want == "help" {
                    "--help"
                } else {
                    "--version"
                }])
                .stdout,
                "{args:?} must print the same {want} as the bare option"
            );
            assert!(!out.stdout.is_empty(), "{args:?}");
        }
        // … in glibc's order: before one of them, the invalid option is still an error
        let e = r(&["--definitely-invalid", "--help"]);
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr)
                .starts_with("basename: unrecognized option '--definitely-invalid'")
        );
        let e = r(&["-q", "--help"]);
        assert_eq!(e.code, 1);
        assert!(String::from_utf8_lossy(&e.stderr).starts_with("basename: invalid option -- 'q'"));
    }

    /// A long argument vector is streamed: no name is buffered beyond one line.
    #[test]
    fn many_names() {
        let mut args = vec!["-a"];
        let names: Vec<String> = (0..2000).map(|i| format!("/dir{i}/name{i}.txt")).collect();
        let strs: Vec<&str> = names.iter().map(String::as_str).collect();
        args.extend(strs.iter().copied());
        let out = so(&args);
        let want: Vec<u8> = (0..2000)
            .flat_map(|i| format!("name{i}.txt\n").into_bytes())
            .collect();
        assert_eq!(out, want);
    }
}
