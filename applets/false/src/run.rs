use gvnix_applet_api::prelude::*;

/// The status of every `false` run: 1 (spec card §2 — "Exit 1 for every argument vector,
/// including `--help`/`--version`"). Named rather than written inline, so the one number this
/// applet exists for appears once.
pub const FAILURE: Status = Status::code(1);

// upstream: src/uu/false/src/false.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`),
// adapted (08 §1.1 approach 2): upstream writes the help/version text to process stdout and
// returns 1; here the bytes go through `StageIo` and the rest is the same — no reading, no
// opening, no output at all on a plain run, and 1 at the end either way. There is nothing to
// stream, so nothing to check for cancellation between chunks; the one check below covers a
// run that does print.
///
/// `false` fails whatever happens. A write error is not reported here: GNU's
/// `false: No space left on device` comes from its own `print_help` failure path, and the core
/// owns the stdout of a gvnix stage (NOTES.md, "Known differences from GNU"). GNU's own status
/// for such a run is still 1 — `false.c` reaches `exit (EXIT_FAILURE)` — so nothing is lost by
/// not looking at `io.status()`.
pub fn run(
    a: &crate::args::FalseArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        // A consumer that has had enough does not change the status: `false` exits 1 whether
        // its text was taken or not (contrast `true`, which exits 0 on the same path).
        let _ = io.out().bytes(crate::args::text(d).as_bytes());
    }
    Ok(FAILURE)
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};

    /// An in-process run (04 §6 testing harness). Every expectation below was checked with
    /// `cargo xtask gnu-run false -- <args>`.
    fn r(args: &[&str]) -> RunOutput {
        run::<crate::False>(args, b"")
    }

    /// stdout, asserting the exit code is 1 and stderr is empty — the shape of every `false`
    /// run that prints nothing.
    fn so(args: &[&str]) -> Vec<u8> {
        let out = r(args);
        assert_eq!(out.code, 1, "{args:?} stderr: {:?}", out.stderr);
        assert_eq!(out.stderr, Vec::<u8>::new(), "{args:?}");
        out.stdout
    }

    /// Spec card §7: nothing printed, exit 1 — the whole of `false`'s normal behaviour.
    #[test]
    fn prints_nothing_and_fails() {
        assert_eq!(so(&[]).as_slice(), b"");
        assert_eq!(so(&["a", "--bogus", "-x"]).as_slice(), b"");
        assert_eq!(so(&["--bogus"]).as_slice(), b"");
        assert_eq!(so(&["-x"]).as_slice(), b"");
        assert_eq!(so(&["-h"]).as_slice(), b"", "upstream test_short_options");
        assert_eq!(so(&["-V"]).as_slice(), b"", "upstream test_short_options");
        assert_eq!(so(&["--vers"]).as_slice(), b"", "no abbreviation");
        assert_eq!(so(&["--he"]).as_slice(), b"");
        assert_eq!(so(&["--"]).as_slice(), b"");
        assert_eq!(so(&[""]).as_slice(), b"");
    }

    /// Spec card §2: `--help`/`--version` print, and still exit 1 — the line that separates
    /// this applet from `true`.
    #[test]
    fn help_and_version_print_to_stdout_and_still_fail() {
        let h = r(&["--help"]);
        assert_eq!(h.code, 1, "stderr {:?}", h.stderr);
        assert_eq!(h.stderr, Vec::<u8>::new());
        let text = String::from_utf8(h.stdout.clone()).expect("help is UTF-8");
        assert!(
            text.starts_with(
                "Usage: false [ignored command line arguments]\n  or:  false OPTION\n"
            )
        );
        assert!(text.contains("Exit with a status code indicating failure."));
        for o in [crate::args::HELP_OPT, crate::args::VERSION_OPT] {
            assert!(text.contains(o), "{o} missing from --help");
        }
        let v = r(&["--version"]);
        assert_eq!(v.code, 1, "stderr {:?}", v.stderr);
        assert!(
            String::from_utf8(v.stdout)
                .expect("UTF-8")
                .starts_with(&String::from("false (gvnix, GNU coreutils compatible) 9.4"))
        );
    }

    /// With a second argument, even `--help --help` prints nothing (spec card §7, upstream's
    /// `test_extra_args` and `test_conflict`), and after `--` every word is data.
    #[test]
    fn help_and_version_need_to_be_alone() {
        assert_eq!(so(&["--help", "--bogus"]).as_slice(), b"");
        assert_eq!(
            so(&["--help", "--version"]).as_slice(),
            b"",
            "upstream test_conflict"
        );
        assert_eq!(so(&["--help", "--help"]).as_slice(), b"");
        assert_eq!(so(&["--", "--help"]).as_slice(), b"");
        assert_eq!(so(&["--help", ""]).as_slice(), b"");
    }

    /// stdin is ignored too: `false` reads nothing (spec card header, Input: None).
    #[test]
    fn ignores_stdin() {
        let out = run::<crate::False>(&[], b"some input that is never read\n");
        assert_eq!(out.code, 1, "stderr {:?}", out.stderr);
        assert_eq!(out.stdout, Vec::<u8>::new());
    }

    /// The status is the applet's constant, not something the run computes.
    #[test]
    fn the_status_is_always_one() {
        assert_eq!(super::FAILURE.as_u8(), 1);
        for args in [vec![], vec!["--help"], vec!["--version"], vec!["--bogus"]] {
            assert_eq!(r(&args).code, 1, "{args:?}");
        }
    }
}
