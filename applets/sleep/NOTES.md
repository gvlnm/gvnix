# `sleep` notes

## Known differences from GNU

None for in-scope behaviour. Everything observable was recorded from, or compared with, the
pinned GNU coreutils 9.4 in the reference container:

- 39 golden text cases and 23 errors cases (`--record-from-gnu`), including the message text
  for each rejected operand form and the exit code;
- a 91-row GNU differential matrix (identical stdout, normalized stderr and exit code),
  covering the operand grammar end to end: `s`/`m`/`h`/`d` suffixes (and their rejection in
  upper case), `.5`/`5.`/`0.`, decimal exponents (`1e-2`, `1E+2`, and `1e` rejected),
  hexadecimal floats (`0x1p-6`, `0x.8p-1`, `0x1.8p3`, and `0x`/`0x1p`/`0b1`/`0o17`
  rejected), `inf`/`INF`/`Infinity` and the lower-case-suffix rule, `nan` in every spelling,
  leading whitespace including the vertical tab and form feed, trailing whitespace rejected,
  sums of several operands, and the IEEE sign rule (see below);
- 15 pipeline cases (a stage that reads no port in the middle of a chain, an unread upstream
  edge, three cancellation cases, pipefail with and without, panic isolation);
- the generated edge suite (16) and 600 s of fuzzing on two targets;
- 23 of the 25 upstream uutils tests ported, plus the five `#[rstest]`-only ones (which
  `xtask upstream` does not list), plus one extra binary-level test for a non-UTF-8 operand.

Two behaviours are worth stating explicitly because they are easy to get wrong and both are
pinned by name:

- **Sign.** GNU tests the sign of the *parsed double*, so a negative operand is valid exactly
  when its magnitude rounds to `0.0`: `-1e-500`, `-2e-324`, `-0x1p-1075` and `-0x0.8p-1074`
  exit 0, while `-3e-324`, `-1e-323`, `-0.0000000001` and `-0x1p-1074` are invalid
  intervals. That is the IEEE-754 round-to-nearest-even tie point 2⁻¹⁰⁷⁵, and the applet
  compares it exactly with integers (`at_or_below_double_tie`), not through a float.
- **No delay on error.** GNU reports *every* bad operand, one line each in operand order, and
  never starts the delay: `sleep 3600 abc 3600` returns immediately with exit 1
  (`sleep-err-interval-then-junk`, the ported
  `test_sleep_when_multiple_input_some_with_error_then_shows_all_errors`).

## Deliberate deviations (approved by Claude)

- `sleep --help` and `sleep --version` print gvnix's text (`args::help_text()` renders
  `command()` with GNU's usage line and option rows; `version_text()` is a `sleep (gvnix …)`
  banner, as in the `echo`/`basename`/`dirname` applets), not GNU's bytes. G11 asks for the
  in-scope options to be listed, not for GNU's wording, so the two cases whose *bytes* are
  that text are kept out of the G5 matrix; their **recognition** is GNU's: long options only
  (`-h`/`-V` are `invalid option`), unambiguous abbreviations (`--he`, `--ver`) work, `--s`
  is `unrecognized option`, `--help=x` is `option '--help' doesn't allow an argument`, an
  option after an operand is still an option (GNU's optstring has no `+`), and
  `--help`/`--version` end option processing there (api-0.4) — all pinned in the errors
  suite, including `sleep 3600 --version`, which exits 0 **without delaying** (the case
  carries `max_ms` for exactly that).
- The interval is computed in exact integer arithmetic rather than as a `double` (the reason
  is dependency policy: upstream's BigDecimal parser is not an allowed dependency — see
  UPSTREAM.md). The only observable consequence is *below* the last representable nanosecond:
  `0.000000000000000000001` becomes the 1 ns floor instead of a rounded double. The sign
  test, which **is** observable, deliberately reproduces the double rounding, as above.
- `sleep` reads no input port, so in a gvnix pipeline the upstream stage's output is simply
  not consumed and the downstream sees an empty stream — the same as `cat F | sleep 0.05 |
  cat` in a shell. The pipeline cases `sleep-middle-stage`, `sleep-early-close` and
  `sleep-bounded-mem` pin that no buffering or deadlock appears.
- The delay goes through the core's `ctx.sleep`, which polls cancellation every 20 ms. That
  bounds how fast a stage can answer SIGINT (see Open questions 1) and adds a small overhead
  to long intervals; it is why `sleep 30` and `sleep inf` in a pipeline stop within the 1.5 s
  budget the cancel cases set.
- The G9 fuzz targets bound the wait rather than the arguments: `Sleep::planned_interval`
  runs the applet's own argument path, and a vector that would wait more than 10 ms is run
  with its operands replaced by `0.000001`. The parsing is fuzzed without restriction. This is
  a harness workaround for the missing core test hook asked for in CONTRACT_REQUEST.md.
- Windows and macOS: the applet compiles for the three cross targets (G1, 0 warnings) and the
  platform files are the required stubs. No OS-specific behaviour is claimed (spec card §6:
  "Platform notes: None"); the interval reader is pure Rust over bytes.

## Timing (spec card §10: G10 waived, one timing recorded for information)

From `cargo xtask gate sleep` at this branch's tip — the run whose report is `GATES.md` — in
the reference container, release build. Two consecutive gate runs; a command this small is
process startup, so the ratio moves by a few percent between runs (the parenthesized range is
the first run):

| Case | wall (gvnix) | wall (GNU) | ratio (max ×1.5) | peak RSS (gvnix) | peak RSS (GNU) | limit |
|---|---|---|---|---|---|---|
| `sleep-zero` (`0`) | 0.56–0.60 ms | 0.55 ms | ×1.09 (×1.03) | 3072 KiB | 1792 KiB | 11776 KiB |
| `sleep-one-millisecond` (`0.001`) | 1.62–1.65 ms | 1.62–1.72 ms | ×1.02 (×0.94) | 3072 KiB | 1792 KiB | 11776 KiB |
| `sleep-many-operands` (200 × `0`) | 0.75–0.81 ms | 0.59–0.62 ms | ×1.31 (×1.27) | 3072–3328 KiB | 1792 KiB | 11776 KiB |

The thing this applet actually costs is the wait, so one real interval was timed by hand as
well (three runs each, on the reference host, `date +%s%N` around the command, release binary):

| Command | GNU `sleep 1` | `gvnix-dev sleep 1` |
|---|---|---|
| wall | 1001, 1002, 1001 ms | 1015, 1013, 1014 ms |

≈ 12 ms, or ≈ 1.2%: `ctx.sleep` waits in 20 ms steps, so 50 steps each overshoot slightly.
It is the core's polling, not the parsing or the process (start-up itself is the ×1.03 row
above, and a single-step interval such as `sleep 0.05` is within a fraction of a millisecond:
the ported upstream timing tests, which require the wall clock to be **at least** the
requested interval, pass for 0.1 s, 0.6 s, 0.36 s and 0.9 s sums).

## Open questions for review

1. **`RunCtx::sleep` granularity.** The 20 ms polling step bounds both cancellation latency
   and long-interval accuracy (the 1.2 % above). A sleep that is *woken* by cancellation
   (a condvar, or the self-pipe `signal-hook` already gives the runner) would make both
   exact without touching a single applet. Nothing here depends on it — the cancel cases pass
   — so this is a note for the core, not a request blocking this branch.
2. **The two G6 cases that guess at M3/M4 semantics.** `sleep-select` (`--select line`) and
   `sleep-sql-2` (`--sql "SELECT line"`) on a stage whose present mask is empty are written
   as "the stream stays empty, exit 0". If the core's answer is instead a plan-time error
   ("`line` is not produced by `sleep`"), those two cases are what should change — the
   applet itself is unaffected; `describe()` reports the empty mask either way. C3.8/C3.9
   re-run G6 for M2 applets, which is where this settles.
3. **Does a routed port with no rows create its file?** `sleep-route` deliberately asserts
   only stdout and the exit code, because the answer is a property of the port layer rather
   than of this applet. Worth deciding once (02 §7) for every applet that can write zero
   rows.
4. **G5 cost of an endless command.** The `inf` row of `gnu-diff.yaml` makes both sides wait
   for the runner's `timeout(1)` (30 s each); it is the only way to compare an interval that
   never ends, and the reason only one such row is in the matrix. Would a per-matrix
   `timeout_ms` key (the golden cases already have one) be acceptable, so that `1e300`,
   `infinityh` and friends can be rows without costing minutes?
5. **Non-UTF-8 operands cannot be recorded with `gnu-run`.** `cargo xtask gnu-run` refuses
   non-UTF-8 arguments (api-0.6's clear error), so `sleep 1<FF>` was taken from the reference
   image directly — the exact `docker run` command is in `tests/uutils.rs` above the test
   that asserts GNU's bytes (`sleep: invalid time interval ‘1\377’`). Tooling note only; no
   contract change asked.
