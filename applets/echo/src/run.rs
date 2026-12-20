use crate::args::Display;
use gvnix_applet_api::prelude::*;

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`execute`):
// the same join-with-spaces / escape / trailing-newline structure, adapted to write through
// `StageIo` and to decode with the core's `EscapeDecoder::echo()` instead of uucore's
// `parse_escape_only` (same GNU dialect; no `uucore` dependency, 04 §1).
///
/// `echo` is a source: it never reads anything. `\c` stops all further output including the
/// trailing newline; `-n` only drops the newline.
pub fn run(
    a: &crate::args::EchoArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // GNU changes how it reads the arguments when POSIXLY_CORRECT is set (upstream does the
    // same in `uumain`); `parse()` prepared both readings, so this only selects one.
    let a = if ctx.env("POSIXLY_CORRECT").is_some() {
        &a.posix
    } else {
        &a.plain
    };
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
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    let mut buf: Vec<u8> = Vec::new();
    let dec = EscapeDecoder::echo();
    for (i, arg) in a.strings.iter().enumerate() {
        buf.clear();
        // Don't print a space before the first argument (upstream `execute`).
        if i > 0 {
            buf.push(b' ');
        }
        let bytes = arg.as_encoded_bytes();
        let stop = if a.opts.escape {
            // The echo dialect of `EscapeDecoder` has no errors and no warnings, and it
            // produces no `Char` pieces: `\u`/`\U` stay verbatim, as in GNU.
            let d = dec.decode(bytes);
            buf.extend_from_slice(&d.bytes);
            d.stop
        } else {
            buf.extend_from_slice(bytes);
            false
        };
        if io.out().bytes(&buf) == Flow::Stop {
            return Ok(Status::OK);
        }
        if stop {
            return Ok(io.status());
        }
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
    }
    if a.opts.trailing_newline && io.out().bytes(b"\n") == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};

    /// An in-process run (`04` testing harness). Every expectation below was checked with
    /// `cargo xtask gnu-run echo -- <args>`.
    fn r(args: &[&str]) -> RunOutput {
        run::<crate::Echo>(args, b"")
    }

    /// stdout, asserting the exit code is 0.
    fn so(args: &[&str]) -> Vec<u8> {
        let out = r(args);
        assert_eq!(out.code, 0, "{args:?} stderr: {:?}", out.stderr);
        out.stdout
    }

    #[test]
    fn prints_the_arguments_joined_by_spaces() {
        assert_eq!(so(&[]).as_slice(), b"\n");
        assert_eq!(so(&["a", "b"]).as_slice(), b"a b\n");
        assert_eq!(so(&["-x"]).as_slice(), b"-x\n", "an unknown option is data");
        assert_eq!(so(&["--help", "x"]).as_slice(), b"--help x\n");
        assert_eq!(so(&["", "x"]).as_slice(), b" x\n");
    }

    #[test]
    fn n_drops_only_the_newline() {
        assert_eq!(so(&["-n"]).as_slice(), b"");
        assert_eq!(so(&["-n", "hi"]).as_slice(), b"hi");
        assert_eq!(so(&["-n", "-n", "hi"]).as_slice(), b"hi");
    }

    #[test]
    fn e_enables_escapes_e_disables_them() {
        assert_eq!(so(&["-e", r"a\tb\n"]).as_slice(), b"a\tb\n\n");
        assert_eq!(
            so(&[r"a\tb"]).as_slice(),
            b"a\\tb\n",
            "without -e escapes stay literal"
        );
        assert_eq!(so(&["-E", r"\t"]).as_slice(), b"\\t\n");
        assert_eq!(so(&["-e", "-E", r"\na"]).as_slice(), b"\\na\n");
        assert_eq!(so(&["-E", "-e", r"\na"]).as_slice(), b"\na\n");
        assert_eq!(
            so(&["-e", r"\a\b\e\f\n\r\t\v\\"]).as_slice(),
            b"\x07\x08\x1b\x0c\n\r\t\x0b\\\n"
        );
        assert_eq!(so(&["-e", r"\0100"]).as_slice(), b"@\n", "octal");
        assert_eq!(so(&["-e", r"\x41"]).as_slice(), b"A\n", "hex");
        assert_eq!(
            so(&["-e", r"\0501"]).as_slice(),
            b"A\n",
            "a 9-bit octal wraps (GNU)"
        );
        assert_eq!(
            so(&["-e", r"\u0041"]).as_slice(),
            b"\\u0041\n",
            "echo has no \\u"
        );
    }

    #[test]
    fn c_stops_all_further_output() {
        assert_eq!(so(&["-e", r"a\cb", "c"]).as_slice(), b"a");
        assert_eq!(so(&["-ne", r"show\c123"]).as_slice(), b"show");
        assert_eq!(
            so(&["-e", r"a\0b"]).as_slice(),
            b"a\0b\n",
            "NUL is not a stop"
        );
    }

    #[test]
    fn help_and_version_print_to_stdout_and_succeed() {
        let h = r(&["--help"]);
        assert_eq!(h.code, 0, "stderr {:?}", h.stderr);
        let text = String::from_utf8(h.stdout.clone()).expect("help is UTF-8");
        assert!(text.contains("Usage: echo"), "{text}");
        for o in ["-n", "-e", "-E", "--help", "--version"] {
            assert!(text.contains(o), "{o} missing from --help");
        }
        let v = r(&["--version"]);
        assert_eq!(v.code, 0);
        assert!(
            String::from_utf8(v.stdout)
                .expect("UTF-8")
                .starts_with("echo (gvnix, GNU coreutils compatible) 9.4\n")
        );
        // not the sole argument: data, as GNU does
        assert_eq!(so(&["--help", "--help"]).as_slice(), b"--help --help\n");
        assert_eq!(
            so(&["--version", "--version"]).as_slice(),
            b"--version --version\n"
        );
    }
}
