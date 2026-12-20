use gvnix_applet_api::prelude::*;

// upstream: src/uu/true/src/true.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`),
// adapted (08 §1.1 approach 2): upstream writes the help/version text to process stdout and
// returns 0; here the bytes go through `StageIo` and the rest is the same — no reading, no
// opening, no output at all on a plain run. There is nothing to stream, so nothing to check
// for cancellation between chunks; the one check below covers a run that does print.
///
/// `true` succeeds whatever happens. A write error is not reported here: GNU's `true: No
/// space left on device` comes from its own `print_help` failure path, and the core owns the
/// stdout of a gvnix stage (NOTES.md, "Known differences from GNU").
pub fn run(
    a: &crate::args::TrueArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        if io.out().bytes(crate::args::text(d).as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};

    /// An in-process run (04 §6 testing harness). Every expectation below was checked with
    /// `cargo xtask gnu-run true -- <args>`.
    fn r(args: &[&str]) -> RunOutput {
        run::<crate::True>(args, b"")
    }

    /// stdout, asserting the exit code is 0 and stderr is empty.
    fn so(args: &[&str]) -> Vec<u8> {
        let out = r(args);
        assert_eq!(out.code, 0, "{args:?} stderr: {:?}", out.stderr);
        assert_eq!(out.stderr, Vec::<u8>::new(), "{args:?}");
        out.stdout
    }

    /// Spec card §7.1: nothing printed, exit 0 — the whole of `true`'s normal behaviour.
    #[test]
    fn prints_nothing_and_succeeds() {
        assert_eq!(so(&[]).as_slice(), b"");
        assert_eq!(so(&["a", "--bogus", "-x"]).as_slice(), b"");
        assert_eq!(so(&["--bogus"]).as_slice(), b"");
        assert_eq!(so(&["-x"]).as_slice(), b"");
        assert_eq!(so(&["-h"]).as_slice(), b"");
        assert_eq!(so(&["-V"]).as_slice(), b"");
        assert_eq!(so(&["--vers"]).as_slice(), b"", "§7.2: no abbreviation");
        assert_eq!(so(&["--he"]).as_slice(), b"");
        assert_eq!(so(&["--"]).as_slice(), b"");
        assert_eq!(so(&[""]).as_slice(), b"");
    }

    /// Spec card §7.2: `--help`/`--version` are recognised only as the sole argument.
    #[test]
    fn help_and_version_print_to_stdout_and_succeed() {
        let h = r(&["--help"]);
        assert_eq!(h.code, 0, "stderr {:?}", h.stderr);
        assert_eq!(h.stderr, Vec::<u8>::new());
        let text = String::from_utf8(h.stdout.clone()).expect("help is UTF-8");
        assert!(
            text.starts_with("Usage: true [ignored command line arguments]\n  or:  true OPTION\n")
        );
        assert!(text.contains("Exit with a status code indicating success."));
        for o in [crate::args::HELP_OPT, crate::args::VERSION_OPT] {
            assert!(text.contains(o), "{o} missing from --help");
        }
        let v = r(&["--version"]);
        assert_eq!(v.code, 0, "stderr {:?}", v.stderr);
        assert!(
            String::from_utf8(v.stdout)
                .expect("UTF-8")
                .starts_with(&String::from("true (gvnix, GNU coreutils compatible) 9.4"))
        );
    }

    /// With a second argument, even `--help --help` prints nothing (spec card §7.2), and
    /// after `--` every word is data.
    #[test]
    fn help_and_version_need_to_be_alone() {
        assert_eq!(so(&["--help", "--bogus"]).as_slice(), b"");
        assert_eq!(so(&["--help", "--version"]).as_slice(), b"");
        assert_eq!(so(&["--help", "--help"]).as_slice(), b"");
        assert_eq!(so(&["--", "--help"]).as_slice(), b"");
        assert_eq!(so(&["--help", ""]).as_slice(), b"");
    }

    /// stdin is ignored too: `true` reads nothing (spec card header, Input: None).
    #[test]
    fn ignores_stdin() {
        let out = run::<crate::True>(&[], b"some input that is never read\n");
        assert_eq!(out.code, 0, "stderr {:?}", out.stderr);
        assert_eq!(out.stdout, Vec::<u8>::new());
    }
}
