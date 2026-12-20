use crate::args::{Display, NprocArgs};
use gvnix_applet_api::prelude::*;

/// `nproc`: print one number, the processing units available to this process (spec card §1).
///
/// upstream: `vendor/uutils-coreutils/src/uu/nproc/src/nproc.rs`@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`uumain`'s tail: compute, then `stdout().write_all(format!("{cores}\n"))`), adapted: the
/// counts come from `RunCtx::cpus()` (api-0.107) and the OpenMP variables from `ctx.env`
/// (`src/upstream/nproc.rs`), the write goes through `StageIo` so a closed downstream is
/// `Flow::Stop` rather than an error (04 §4), and `--help`/`--version` print from here because
/// glibc does it inside the option loop and exits (`uname`, `dirname` are the pattern).
pub fn run(a: &NprocArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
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
    let n = crate::upstream::nproc::number(ctx, a.all, a.ignore)?;
    // one row: the count as text, `\n` added (`line_with` emits the row in structured mode,
    // so `--emit jsonl` gets `{ line: "4" }` without any code here knowing about it).
    let text = format!("{n}");
    if io.out().line_with(text.as_bytes(), b'\n') == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use crate::testutil::{call, out};

    #[test]
    fn default_prints_the_available_count() {
        assert_eq!(out(&[], &[]), "4\n");
    }

    #[test]
    fn all_prints_the_configured_count() {
        assert_eq!(out(&["--all"], &[]), "8\n");
    }

    #[test]
    fn ignore_subtracts_never_below_one() {
        for (arg, want) in [
            ("--ignore=0", "4"),
            ("--ignore=1", "3"),
            ("--ignore=3", "1"),
            ("--ignore=999", "1"),
        ] {
            assert_eq!(out(&[arg], &[]), format!("{want}\n"), "{arg}");
        }
        // the same for --all, and the counts are the hook's, not the host's
        assert_eq!(out(&["--all", "--ignore=1"], &[]), "7\n");
        assert_eq!(out(&["--all", "--ignore=999"], &[]), "1\n");
    }

    #[test]
    fn openmp_variables_beat_the_affinity_count() {
        for (omp, want) in [
            ("3", "3"),
            ("3,9", "3"),
            (" 12 ", "12"),
            ("42", "42"),
            ("junk", "4"),
            ("0", "4"),
            ("x", "4"),
            ("+7", "4"),
        ] {
            assert_eq!(
                out(&[], &[("OMP_NUM_THREADS", omp)]),
                format!("{want}\n"),
                "OMP_NUM_THREADS={omp:?}"
            );
        }
        // --all ignores it, and --ignore still applies to an OMP count (measured:
        // OMP_NUM_THREADS=42 nproc --ignore=40 printed 2)
        assert_eq!(out(&["--all"], &[("OMP_NUM_THREADS", "3")]), "8\n");
        assert_eq!(out(&["--ignore=40"], &[("OMP_NUM_THREADS", "42")]), "2\n");
    }

    #[test]
    fn omp_thread_limit_caps_the_count_before_ignore() {
        assert_eq!(out(&[], &[("OMP_THREAD_LIMIT", "2")]), "2\n");
        assert_eq!(
            out(&["--ignore=1"], &[("OMP_THREAD_LIMIT", "2")]),
            "1\n",
            "capped to 2 first, then 2-1"
        );
        assert_eq!(
            out(
                &["--ignore=40"],
                &[("OMP_NUM_THREADS", "42"), ("OMP_THREAD_LIMIT", "3")]
            ),
            "1\n",
            "capped to 3 first, then 3-40, never below 1 (upstream's order would print 2)"
        );
        assert_eq!(
            out(&[], &[("OMP_THREAD_LIMIT", "9")]),
            "4\n",
            "a cap above the count"
        );
        assert_eq!(
            out(&[], &[("OMP_THREAD_LIMIT", "0")]),
            "4\n",
            "0 means unset"
        );
        assert_eq!(out(&[], &[("OMP_THREAD_LIMIT", "2bad")]), "4\n");
        assert_eq!(
            out(&["--all"], &[("OMP_THREAD_LIMIT", "1")]),
            "8\n",
            "--all is uncapped"
        );
    }

    #[test]
    fn an_overflowing_omp_count_saturates() {
        // GNU printed 18446744073709551615 for OMP_NUM_THREADS=99999999999999999999.
        assert_eq!(
            out(&[], &[("OMP_NUM_THREADS", "99999999999999999999")]),
            "18446744073709551615\n"
        );
        assert_eq!(
            out(
                &["--ignore=1"],
                &[("OMP_NUM_THREADS", "99999999999999999999")]
            ),
            "18446744073709551614\n"
        );
    }

    #[test]
    fn usage_errors_are_gnu_worded_and_exit_1() {
        for (args, want) in [
            (vec!["--ignore=x"], "nproc: invalid number: ‘x’\n"),
            (vec!["--ignore=-1"], "nproc: invalid number: ‘-1’\n"),
            (
                vec!["--ignore=99999999999999999999"],
                "nproc: invalid number: ‘99999999999999999999’: Value too large for defined data type\n",
            ),
            (vec!["x"], "nproc: extra operand ‘x’\n"),
            (
                vec!["--ingore=1"],
                "nproc: unrecognized option '--ingore=1'\nTry 'nproc --help' for more information.\n",
            ),
        ] {
            let o = call(&args, &[]);
            assert_eq!(o.code, 1, "{args:?}");
            assert!(o.stdout.is_empty(), "{args:?}");
            let e = String::from_utf8_lossy(&o.stderr).into_owned(); // lint: allow(lossy) test text
            assert!(e.starts_with(want), "{args:?}: got {e:?}, want {want:?}");
        }
    }

    #[test]
    fn help_and_version_print_to_stdout_and_succeed() {
        let o = call(&["--help"], &[]);
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout).contains("--ignore <N>"), // lint: allow(lossy) test text
            "{o:?}"
        );
        assert!(o.stderr.is_empty());
        let o = call(&["--version"], &[]);
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout)
                .starts_with("nproc (gvnix, GNU coreutils compatible) 9.4\n"), // lint: allow(lossy) test text
            "{o:?}"
        );
    }

    #[test]
    fn a_malformed_hook_is_reported_and_exits_1() {
        let o = call(&[], &[("GVNIX_TEST_CPUS", "4")]);
        assert_eq!(o.code, 1, "{o:?}");
        assert!(o.stdout.is_empty());
        let e = String::from_utf8_lossy(&o.stderr).into_owned(); // lint: allow(lossy) test text
        assert!(
            e.starts_with("nproc: cannot get number of processors: "),
            "{e}"
        );
    }
}
