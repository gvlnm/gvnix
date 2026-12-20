use crate::args::Display;
use gvnix_applet_api::prelude::*;

/// `sleep` (spec card §1): wait for the sum of the NUMBER[SUFFIX] operands, then finish.
/// It reads no input port and writes nothing on any output port, so there are no operands
/// to open, no rows to emit, and no `Flow::Stop` to watch for — the only thing that can
/// interrupt it is cancellation.
///
/// upstream: src/uu/sleep/src/sleep.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`sleep()`: fold the accepted intervals with `Duration::saturating_add`, then sleep),
/// adapted in one essential way: `std::thread::sleep(d)` becomes `ctx.sleep(d)`
/// (spec card §7.1), because the core's sleep is cancellable — `sleep 100` inside a
/// pipeline must stop within a second of SIGINT (G7.5), and an uninterruptible sleep in a
/// stage thread would not. The sum is identical to upstream's, saturation included.
pub fn run(
    a: &crate::args::SleepArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `--help`/`--version` print and succeed; no delay happens (glibc exits from the
    // option loop). The text is ours — see NOTES.md and `args::help_text`.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    // `ctx.sleep` polls cancellation, so an endless interval (`inf`, `1e300`) is still a
    // stage that stops on SIGINT; `Flow::Stop` is the cancelled case.
    if ctx.sleep(a.total()) == Flow::Stop {
        return Ok(Status::cancelled());
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};
    use std::time::Instant;

    /// An in-process run (the API's testing harness). Every expectation here is what the
    /// pinned GNU prints for the same arguments — checked with
    /// `cargo xtask gnu-run sleep -- <args>`, and recorded as golden cases too. Only
    /// intervals short enough not to slow the test suite down are *run*; the long ones are
    /// checked as parse results in `args.rs` and `upstream/parse_time.rs`.
    fn r(args: &[&str]) -> RunOutput {
        run::<crate::Sleep>(args, b"")
    }

    fn so(args: &[&str]) -> Vec<u8> {
        let out = r(args);
        assert_eq!(out.code, 0, "{args:?} stderr: {:?}", out.stderr);
        out.stdout
    }

    #[test]
    fn a_delay_produces_no_output_at_all() {
        for args in [
            &["0"][..],
            &["0.0"][..],
            &["--", "-0"][..],
            &["0s", "0m", "0h", "0d"][..],
            &["0.000001"][..],
            &["0.001"][..],
            &["0.001m", "0.01s"][..],
            &[" 0.001"][..],
            &["0x0"][..],
        ] {
            assert!(so(args).is_empty(), "{args:?}");
            let e = r(args);
            assert!(e.stderr.is_empty(), "{args:?} {:?}", e.stderr);
        }
    }

    /// The interval is really waited for: this is what `ctx.sleep` is for, and the reason
    /// the applet must not be a no-op.
    #[test]
    fn it_waits_for_the_sum_of_the_operands() {
        let t = Instant::now();
        assert_eq!(r(&["0.05", "0.05"]).code, 0);
        let e = t.elapsed();
        assert!(e >= std::time::Duration::from_millis(95), "slept {e:?}");
        assert!(e < std::time::Duration::from_secs(5), "slept {e:?}");
    }

    #[test]
    fn zero_sleeps_not_at_all() {
        let t = Instant::now();
        assert_eq!(r(&["0", "0", "0"]).code, 0);
        assert!(t.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn an_invalid_operand_means_no_delay_at_all() {
        // GNU reports every bad operand and never sleeps: `sleep 0.1 abc 0.2` returns at
        // once with exit 1 (proven with `cargo xtask gnu-run sleep -- 0.1 abc 0.2`).
        let t = Instant::now();
        let e = r(&["3600", "abc", "3600"]);
        assert_eq!(e.code, 1);
        assert!(t.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(
            String::from_utf8_lossy(&e.stderr),
            "sleep: invalid time interval ‘abc’\nTry 'sleep --help' for more information.\n"
        );
    }

    #[test]
    fn usage_errors_are_gnu_text_with_exit_1() {
        // GNU's `sleep` uses EXIT_FAILURE (1), not 2 — hence `USAGE_EXIT` stays 1
        for args in [&[][..], &["--"][..], &["x"][..], &["1y"][..], &["-1"][..]] {
            let e = r(args);
            assert_eq!(e.code, 1, "{args:?}");
            assert!(e.stdout.is_empty());
            assert!(!e.stderr.is_empty());
        }
        let e = r(&[]);
        assert_eq!(
            String::from_utf8_lossy(&e.stderr),
            "sleep: missing operand\nTry 'sleep --help' for more information.\n"
        );
    }

    #[test]
    fn help_and_version_go_to_stdout_with_exit_0() {
        let h = r(&["--help"]);
        assert_eq!(h.code, 0, "stderr {:?}", String::from_utf8_lossy(&h.stderr));
        let text = String::from_utf8(h.stdout.clone()).expect("help is UTF-8");
        assert!(text.contains("Usage: sleep NUMBER[SUFFIX]..."), "{text}");
        for o in ["--help", "--version"] {
            assert!(text.contains(o), "{o} missing from --help:\n{text}");
        }
        let v = r(&["--version"]);
        assert_eq!(v.code, 0);
        assert!(
            String::from_utf8(v.stdout)
                .expect("UTF-8")
                .starts_with("sleep (gvnix, GNU coreutils compatible) 9.4\n")
        );
        // glibc prints them from the option loop: they win over the missing-operand error,
        // over a bad operand, and over anything after them (api-0.4). GNU also accepts an
        // option *after* an operand — `sleep 0.1 --version` prints the version, and no
        // delay happens.
        for args in [
            &["--help", "-x"][..],
            &["--version", "abc"][..],
            &["0.01", "--version"][..],
            &["--he"][..],
        ] {
            let out = r(args);
            assert_eq!(out.code, 0, "{args:?} {:?}", out.stderr);
            assert!(!out.stdout.is_empty(), "{args:?}");
        }
    }

    /// Many operands: the sum is taken one at a time, nothing is buffered.
    #[test]
    fn many_operands() {
        let args: Vec<&str> = std::iter::repeat_n("0.000001", 500).collect();
        let out = r(&args);
        assert_eq!(out.code, 0, "{:?}", String::from_utf8_lossy(&out.stderr));
        assert!(out.stdout.is_empty());
    }
}
