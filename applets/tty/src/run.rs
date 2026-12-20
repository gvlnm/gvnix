use gvnix_applet_api::prelude::*;

/// The work: the terminal's name, or GNU's `not a tty` (spec card §1, §5, §7).
///
/// The name comes from `RunCtx::stdin_tty_name` (api-0.122) with `ParseCtx::stdin_tty`
/// carried in the args (spec card §1): the core knows whether *this stage* reads a
/// terminal (a pipe or a `<` file behind the process's own tty is not one — pitfall 5),
/// and the test hook `GVNIX_TEST_TTY=NAME` (empty: not a terminal) is what makes a case
/// recorded in the reference container mean the same bytes on any host, as
/// `GVNIX_TEST_IDS`/`GVNIX_TEST_PASSWD` do in `applets/whoami`.
///
/// GNU 9.4's `tty.c` (measured, spec card §7):
///   * on a terminal: its name and a newline on stdout, exit 0;
///   * not a terminal: `not a tty` on **stdout** (not an error message), exit 1;
///   * `-s`: nothing printed; the same two statuses.
///
/// An `Err` from `stdin_tty_name` (Windows: the core answers `Unsupported`, card §6) is
/// the not-a-terminal branch, as GNU's `ttyname` returning null is there.
pub fn run(
    args: &crate::args::TtyArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    match ctx.stdin_tty_name(args.stdin_tty) {
        // Pitfall 1: the name and a newline, exit 0. Pitfall 3: `-s` prints nothing and
        // keeps the same status.
        Ok(Some(name)) => {
            if !args.silent && io.out().line(&name) == Flow::Stop {
                return Ok(Status::OK);
            }
        }
        // Pitfall 2: `not a tty` on stdout (GNU's `fputs`, not `error`), status 1.
        // Pitfall 3: `-s` prints nothing; the status is the same.
        Ok(None) | Err(_) => {
            if !args.silent && io.out().line(b"not a tty") == Flow::Stop {
                return Ok(Status::OK);
            }
            io.set_failed(1);
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run_env;
    use gvnix_applet_api::{PlanCtx, Requirements, RunCtx, StageIo};

    /// A stdout that keeps what the stage wrote.
    #[derive(Clone, Default)]
    struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The stage driven directly, so that `TtyArgs::stdin_tty` — the carried
    /// `ParseCtx::stdin_tty`, spec card §1 — is set by the test instead of coming from the
    /// process's own stdin (which is never a terminal under a test runner, and so says the
    /// same thing whichever branch is under test). The output is configured and ended as the
    /// core does for a stage (`StageIo::configure_output`/`finish`, what `AppletImpl::main`
    /// calls around `run`). Returns the status the stage ends with and the bytes on stdout.
    fn run_stage(stdin_tty: bool, silent: bool, hook: Option<&str>) -> (u8, Vec<u8>) {
        let mut env: std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString> =
            Default::default();
        env.insert("LC_ALL".into(), "C.UTF-8".into());
        if let Some(v) = hook {
            env.insert("GVNIX_TEST_TTY".into(), v.into());
        }
        let mut ctx = RunCtx::new(".".into(), env, 0, Default::default());
        let out = Buf::default();
        let mut io = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(out.clone()),
            Box::new(std::io::sink()),
        );
        let args = crate::args::TtyArgs {
            silent,
            stdin_tty,
            operands: Vec::new(),
        };
        let described =
            crate::plan::describe(&args, &[], &Requirements::default(), &PlanCtx::default())
                .expect("describe");
        io.configure_output(described.schema, None);
        let st = crate::run::run(&args, &mut ctx, &mut io).expect("run");
        io.finish(st);
        (st.as_u8(), out.0.lock().unwrap().clone())
    }

    /// An in-process invocation with no terminal behind it: GNU's `not a tty` on stdout,
    /// status 1, nothing on stderr (spec card §7 pitfall 2).
    #[test]
    fn no_terminal_is_not_a_tty() {
        let out = run_env::<crate::Tty>(&[], b"", &[("GVNIX_TEST_TTY", "")]);
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"not a tty\n");
        assert!(out.stderr.is_empty(), "{:?}", out.stderr);
    }

    /// Spec card §7 pitfall 1: the hook names the terminal, and its name is printed with
    /// a newline, status 0.
    #[test]
    fn a_terminal_is_named() {
        let out = run_env::<crate::Tty>(&[], b"", &[("GVNIX_TEST_TTY", "/dev/pts/0")]);
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout, b"/dev/pts/0\n");
        assert!(out.stderr.is_empty());
    }

    /// Spec card §7 pitfall 3, both outcomes: `-s` prints nothing, and the statuses are
    /// the terminal's and the not-a-terminal's.
    #[test]
    fn silent_prints_only_the_status() {
        for (flag, tty, code) in [
            ("-s", "/dev/pts/0", 0),
            ("-s", "", 1),
            ("--silent", "/dev/pts/0", 0),
            ("--silent", "", 1),
            ("--quiet", "/dev/pts/0", 0),
            ("--quiet", "", 1),
        ] {
            let out = run_env::<crate::Tty>(&[flag], b"", &[("GVNIX_TEST_TTY", tty)]);
            assert_eq!(out.code, code, "{flag} {tty:?}");
            assert!(out.stdout.is_empty(), "{flag} {tty:?}: {:?}", out.stdout);
            assert!(out.stderr.is_empty(), "{flag} {tty:?}");
        }
    }

    /// The hook's name is any bytes the environment holds, printed as they are.
    #[test]
    fn the_hook_name_is_the_bytes_it_holds() {
        let out = run_env::<crate::Tty>(&[], b"", &[("GVNIX_TEST_TTY", "/dev/ttscy0")]);
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"/dev/ttscy0\n");
    }

    /// Spec card §7 pitfall 5, the half a golden cannot pin: a stage behind a pipe answers
    /// GNU's `not a tty` and exits 1 because *its own* flag says it reads no terminal. The
    /// `echo | tty` golden passes even if that flag were ignored (a runner's stdin is never
    /// a terminal, so `ttyname (STDIN_FILENO)` answers the same no either way); here the
    /// flag is the test's, so the branch is the one under test.
    #[test]
    fn a_stage_behind_a_pipe_is_not_a_tty() {
        // nothing pinned, the stage reads a pipe: pitfall 2's bytes at pitfall 5's status
        assert_eq!(run_stage(false, false, None), (1, b"not a tty\n".to_vec()));
        // the empty hook pins "no terminal" over a stage that could be on one
        assert_eq!(
            run_stage(true, false, Some("")),
            (1, b"not a tty\n".to_vec())
        );
        // and a stage on a terminal names it; `-s` keeps the status and prints nothing
        assert_eq!(
            run_stage(true, false, Some("/dev/pts/9")),
            (0, b"/dev/pts/9\n".to_vec())
        );
        assert_eq!(run_stage(true, true, Some("/dev/pts/9")), (0, Vec::new()));
        assert_eq!(run_stage(false, true, None), (1, Vec::new()));
    }

    /// The other half of pitfall 5, and the one place a test cannot have GNU's expectation:
    /// `GVNIX_TEST_TTY` replaces *both* halves of the question (`RunCtx::stdin_tty_name`,
    /// api-0.122), so a stage that reads a pipe while the hook names a terminal prints that
    /// name. That is deliberate and load-bearing — neither the reference container nor CI
    /// ever has a terminal to hand a stage, so the hook is the only way the terminal side of
    /// pitfall 1 and 3 is pinned at all (golden `tty-terminal`, `tty-silent-terminal`,
    /// `tty-hook-in-pipeline`, `tty-early-close`). `NOTES.md` records it under "Open
    /// questions for review".
    #[test]
    fn the_pin_names_a_terminal_for_a_stage_that_reads_a_pipe() {
        assert_eq!(
            run_stage(false, false, Some("/dev/pts/9")),
            (0, b"/dev/pts/9\n".to_vec())
        );
        // `-s` keeps the pin and prints nothing, as pitfall 3 says
        assert_eq!(run_stage(false, true, Some("/dev/pts/9")), (0, Vec::new()));
    }
}
