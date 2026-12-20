# `tty` notes

## Known differences from GNU

None. Every measured GNU behaviour in the reference image (spec card §7) is reproduced:
the terminal name and status 0 (pitfall 1, via the `GVNIX_TEST_TTY` hook — the reference
run has no terminal to be given), `not a tty` on stdout and status 1 (pitfall 2),
`-s`'s two outcomes (pitfall 3), the operand refusal and the unknown option at status 2,
GNU's `TTY_FAILURE` (pitfall 4), and the pipeline stage reading its pipe rather than the
process's terminal (pitfall 5, the `pipeline` suite's live `echo | tty`). The gnu-diff
matrix is 0 different over 26 rows.

One GNU behaviour the spec card does not name, measured anyway because the ported
upstream tests reach it: a failed write is GNU's `tty: write error: No space left on
device` with status **3** (`tty > /dev/full` in the reference image, golden
`tty-write-error` — the same 3 upstream's `test_stdout_fail`/`test_write_error` expect),
so `AppletImpl::FAILURE_EXIT` is 3; a *broken pipe* stays the core's 141 (SIGPIPE),
which is what GNU dies of there.

## Platform notes (spec card §6)

- Windows: the applet compiles for the Windows targets (G1, `x86_64-pc-windows-msvc` and
  `-gnu` in the gate run), and the five `src/platform/` files are there as 04 §6 asks but
  carry nothing: the look-up is the core's. On Windows `RunCtx::stdin_tty_name` answers
  `Unsupported` (`ttyname (STDIN_FILENO)` has no Windows spelling, 04 §6), which
  `src/run.rs` takes as the not-a-terminal branch — so `tty` prints GNU's `not a tty` on
  stdout and exits **1**, exactly as it does on a pipe. That is the behaviour card §6 asks
  for; nothing else about Windows is claimed or tested (there is no Windows runner, spec
  card §12, future track F7).

## Deliberate deviations (approved by Claude)

None. Two spots where upstream uutils differs from GNU and GNU won (card §1.1), both
recorded in `UPSTREAM.md` and marked `// gvnix:` in `tests/uutils.rs`:

* the write-error message: uucore's `show_error!` with `strip_errno` prints `tty: No
  space left on device`; GNU prints `tty: write error: No space left on device`
  (`error (0, errno, _("write error"))`). GNU's bytes are what the port asserts.
* a closed stdout: upstream exits 3 after disabling SIGPIPE; GNU dies of SIGPIPE (the
  shell reports 141), and the gvnix core maps a `BrokenPipe` write to 141 (registry
  `finish_run`). The port asserts 141.

## Open questions for review

The `text`-suite cases `tty-terminal` and `tty-silent-terminal` are `[hook]` cases —
written from the `GVNIX_TEST_TTY` pin, not recorded from GNU — because the reference run
has no terminal (card §8 says exactly this) and 06 §4 does not allow `skip_gnu` in the
`text` suite. This is the shape `applets/nproc` and `applets/df` set for the same
reason (a number the container cannot be given), documented in the suite's header.

**0.1.1, from the G12 review: can a test ask "a pipe behind the pin" and expect GNU's
`not a tty`?** Not as the api stands, and the applet must not decide it alone.
`RunCtx::stdin_tty_name(stage_reads_terminal)` (api-0.122, `crates/gvnix-applet-api/src/ctx.rs`)
answers `GVNIX_TEST_TTY=NAME` before it ever looks at the flag — its own doc says the hook
"replaces both" — so with the pin set, a stage that reads a pipe is named, not
`not a tty`. Making the flag authoritative instead (which is what GNU's `isatty (STDIN_FILENO)
`-first shape would give) would print `not a tty` in every run where the hook is the only
source of a terminal — the reference container and CI have none — and would empty the four
`[hook]` cases (`tty-terminal`, `tty-silent-terminal`, `tty-hook-in-pipeline`,
`tty-early-close`) and the terminal half of pitfall 1 and 3 with them, including the card's
required case id `tty-terminal`. So 0.1.1 leaves the precedence as the core documents it and
pins what a unit test *can* pin: `src/run.rs`'s `a_stage_behind_a_pipe_is_not_a_tty` drives
`run()` with `TtyArgs::stdin_tty` set by the test (the flag no golden can set, since a
runner's stdin is never a terminal) and asserts GNU's `not a tty`/1 for a stage behind a
pipe, the empty pin over a flagged stage, and a named terminal; and
`the_pin_names_a_terminal_for_a_stage_that_reads_a_pipe` records the precedence as
load-bearing rather than accidental. A rule where the flag wins would be an api change (a
hook that names a terminal only for a stage allowed to read one), which is outside this
applet's files.