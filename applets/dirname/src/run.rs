use crate::args::Display;
use crate::upstream::dirname_string_manipulation;
use gvnix_applet_api::prelude::*;

/// `dirname` (spec card §1): compute the parent directory of every NAME operand and write
/// it, terminated by `\n`, or by NUL under `-z`. It never reads an input port and never
/// touches the file system (§7.3), so there are no operands to open and no soft errors to
/// report.
///
/// upstream: src/uu/dirname/src/dirname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`uumain`'s output loop), adapted: `uucore::os_str_as_bytes` → `OsStr::as_encoded_bytes`
/// (04 §1 forbids a `uucore` dependency), `print_verbatim` + `write!("{line_ending}")` →
/// one `io.out().line_with(..)`, `LineEnding::from_zero_flag` → the terminator byte, a
/// closed downstream is `Flow::Stop` rather than a write error (04 §4), and `ctx.cancelled()`
/// is checked per operand. The bytes written are the same ones upstream writes.
pub fn run(
    a: &crate::args::DirnameArgs,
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
    for name in &a.names {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        // The result is a slice of the operand's own bytes, so nothing is copied and the
        // memory stays bounded by one operand (spec card: `bounded_memory: true`).
        let result = dirname_string_manipulation(name.as_encoded_bytes());
        // `line_with` emits the row in structured mode and the bytes + terminator in text
        // mode, so `-z` changes only the terminator byte.
        if io.out().line_with(result, term) == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};

    /// An in-process run (the API's testing harness). Every expectation below is what the
    /// pinned GNU prints for the same arguments — checked with
    /// `cargo xtask gnu-run dirname -- <args>`, and recorded as golden cases too.
    fn r(args: &[&str]) -> RunOutput {
        run::<crate::Dirname>(args, b"")
    }

    /// stdout, asserting the exit code is 0.
    fn so(args: &[&str]) -> Vec<u8> {
        let out = r(args);
        assert_eq!(out.code, 0, "{args:?} stderr: {:?}", out.stderr);
        out.stdout
    }

    #[test]
    fn strips_the_last_component() {
        assert_eq!(so(&["a/b"]).as_slice(), b"a\n");
        assert_eq!(so(&["/usr/bin/sed"]).as_slice(), b"/usr/bin\n");
        assert_eq!(so(&["/usr/bin/"]).as_slice(), b"/usr\n");
        assert_eq!(so(&["stdio.h"]).as_slice(), b".\n"); // spec card §7.1
        assert_eq!(so(&["dir1/str", "dir2/str"]).as_slice(), b"dir1\ndir2\n");
        assert_eq!(so(&["a/b/c"]).as_slice(), b"a/b\n");
    }

    #[test]
    fn slashes_are_matched_exactly_as_gnu_prints_them() {
        // spec card §7.2 names `//`, `a//b//` and `/a`
        assert_eq!(so(&["//"]).as_slice(), b"/\n");
        assert_eq!(so(&["a//b//"]).as_slice(), b"a\n");
        assert_eq!(so(&["/a"]).as_slice(), b"/\n");
        assert_eq!(so(&["/"]).as_slice(), b"/\n");
        assert_eq!(so(&["///"]).as_slice(), b"/\n");
        assert_eq!(so(&["a/"]).as_slice(), b".\n");
        assert_eq!(so(&["/a/"]).as_slice(), b"/\n");
        assert_eq!(so(&["///a//b//"]).as_slice(), b"///a\n");
    }

    #[test]
    fn a_trailing_dot_component_goes_with_its_slashes() {
        assert_eq!(so(&["foo/."]).as_slice(), b"foo\n");
        assert_eq!(so(&["foo//."]).as_slice(), b"foo\n");
        assert_eq!(so(&["foo/./"]).as_slice(), b"foo\n");
        assert_eq!(so(&["/."]).as_slice(), b"/\n");
        assert_eq!(so(&["/home/dos/."]).as_slice(), b"/home/dos\n");
        // … but a `.` in the middle is part of the parent directory's name
        assert_eq!(so(&["foo/./bar"]).as_slice(), b"foo/.\n");
        assert_eq!(so(&["a/./b/./c"]).as_slice(), b"a/./b/.\n");
        assert_eq!(so(&["/home/dos/.."]).as_slice(), b"/home/dos\n");
    }

    #[test]
    fn a_name_without_a_slash_is_the_current_directory() {
        for a in ["", ".", "..", "-", "a", "x.y"] {
            assert_eq!(so(&[a]).as_slice(), b".\n", "{a:?}");
        }
    }

    #[test]
    fn zero_terminates_every_row_with_nul() {
        assert_eq!(so(&["-z", "a/b"]).as_slice(), b"a\0");
        assert_eq!(so(&["--zero", "a/b"]).as_slice(), b"a\0");
        assert_eq!(so(&["-z", "a/b", "c/d"]).as_slice(), b"a\0c\0");
        assert_eq!(so(&["--zero", "--zero", "foo/bar"]).as_slice(), b"foo\0");
        assert_eq!(so(&["-zz", "foo/bar"]).as_slice(), b"foo\0");
        // `-z` after an operand is still an option: GNU's optstring is `z`, not `+z`
        assert_eq!(so(&["a/b", "-z"]).as_slice(), b"a\0");
        assert_eq!(so(&["-z", "--", "-x"]).as_slice(), b".\0");
    }

    #[test]
    fn operands_are_processed_in_order() {
        assert_eq!(
            so(&[
                "/home/dos/.",
                "/var/log",
                ".",
                "/tmp/.",
                "",
                "/",
                "relative/path"
            ])
            .as_slice(),
            b"/home/dos\n/var\n.\n/tmp\n.\n/\nrelative\n"
        );
    }

    #[test]
    fn multibyte_names_are_bytes_not_characters() {
        // the same arguments the ported upstream tests use
        assert_eq!(
            so(&["/🌍/path/to/🦀.txt"]).as_slice(),
            "/🌍/path/to\n".as_bytes()
        );
        assert_eq!(
            so(&["/🎉/path/to/🚀/"]).as_slice(),
            "/🎉/path/to\n".as_bytes()
        );
        assert_eq!(
            so(&["-z", "/🌟/emoji/path/🦋.file"]).as_slice(),
            "/🌟/emoji/path\0".as_bytes()
        );
    }

    /// A name with invalid UTF-8 in it is still its bytes: the in-process harness takes
    /// `&str` arguments, so this path is carried by the pure-function test in
    /// `upstream/dirname.rs` (`test_\xFF\xFE/file.txt`) and by the ported upstream tests
    /// `test_dirname_non_utf8_paths` and `test_trailing_dot_non_utf8`, which run the real
    /// binary with `OsStr` arguments.
    #[test]
    fn the_utf8_of_a_name_is_never_interpreted() {
        assert_eq!(so(&["/a/bé/c"]).as_slice(), "/a/bé\n".as_bytes());
    }

    #[test]
    fn usage_errors_are_gnu_text_with_exit_1() {
        // GNU's `dirname` uses EXIT_FAILURE (1), not 2 — hence `USAGE_EXIT` stays 1
        for args in [&[][..], &["-z"][..], &["--zero"][..]] {
            let e = r(args);
            assert_eq!(e.code, 1, "{args:?}");
            assert!(e.stdout.is_empty());
            assert_eq!(
                e.stderr,
                b"dirname: missing operand\nTry 'dirname --help' for more information.\n"
            );
        }
        let e = r(&["--definitely-invalid"]);
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr)
                .starts_with("dirname: unrecognized option '--definitely-invalid'"),
            "{:?}",
            String::from_utf8_lossy(&e.stderr)
        );
        let e = r(&["-x"]);
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr).starts_with("dirname: invalid option -- 'x'"),
            "{:?}",
            String::from_utf8_lossy(&e.stderr)
        );
        // `-h`/`-V` are not options of GNU dirname 9.4, and an option after an operand is
        // still an option (no `+` in the optstring)
        for (args, c) in [
            (&["-h"][..], 'h'),
            (&["-V"][..], 'V'),
            (&["x", "-q"][..], 'q'),
        ] {
            let e = r(args);
            assert_eq!(e.code, 1, "{args:?}");
            assert!(
                String::from_utf8_lossy(&e.stderr).contains(&format!("invalid option -- '{c}'")),
                "{:?}",
                String::from_utf8_lossy(&e.stderr)
            );
        }
    }

    #[test]
    fn help_and_version_go_to_stdout_with_exit_0() {
        let h = r(&["--help"]);
        assert_eq!(h.code, 0, "stderr {:?}", String::from_utf8_lossy(&h.stderr));
        let text = String::from_utf8(h.stdout.clone()).expect("help is UTF-8");
        assert!(text.contains("Usage: dirname [OPTION] NAME..."), "{text}");
        for o in ["-z", "--zero", "--help", "--version"] {
            assert!(text.contains(o), "{o} missing from --help:\n{text}");
        }
        let v = r(&["--version"]);
        assert_eq!(v.code, 0);
        assert!(
            String::from_utf8(v.stdout)
                .expect("UTF-8")
                .starts_with("dirname (gvnix, GNU coreutils compatible) 9.4\n")
        );
        // glibc prints them from the option loop: they win over the missing-operand error
        // and over anything after them (api-0.4), but an operand spelled like one of them
        // after `--` is a name
        for args in [
            &["--help", "-z"][..],
            &["--version", "-q"][..],
            &["--he"][..],
        ] {
            let out = r(args);
            assert_eq!(out.code, 0, "{args:?} {:?}", out.stderr);
            assert!(!out.stdout.is_empty(), "{args:?}");
        }
        assert_eq!(so(&["--", "--help"]).as_slice(), b".\n");
    }

    /// A long argument vector is streamed: one row is emitted per name, none buffered.
    #[test]
    fn many_names() {
        let names: Vec<String> = (0..2000)
            .map(|i| format!("/dir{i}/sub/name{i}.txt"))
            .collect();
        let mut args: Vec<&str> = names.iter().map(String::as_str).collect();
        args.push("-z");
        let out = so(&args);
        let want: Vec<u8> = (0..2000)
            .flat_map(|i| format!("/dir{i}/sub\0").into_bytes())
            .collect();
        assert_eq!(out, want);
    }
}
