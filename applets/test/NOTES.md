# `test` notes

## Known differences from GNU

- `-t FD` for descriptors other than 0 and 1 always answers false (LIMITATION, G12
  round 1 S3). The API exposes the tty state of fd 1 (`Output::is_terminal`) and fd 0
  (`ParseCtx::stdin_tty`), but no hook for any other descriptor, so `test 2 -t` is
  false even when stderr is a terminal, while GNU answers `isatty(2)`. fd 1 and fd 0
  answer from the run's own streams, as GNU's do under the same redirections.
  (`-t x` with a non-number is the syntax error, as GNU has it.) A `RunCtx` hook for
  stderr's tty state (or for any descriptor) would close this; none exists in the API
  today (api-0.130), so the row is recorded, not hidden — the golden-independent test
  `tests/g12_review.rs::t_fd_above_one_is_always_false` pins the answer.
- An expression nested more than `MAX_NESTING` (256) levels of `(` deep answers
  `<prog>: expression nested more than 256 levels deep`, exit 2 (LIMITATION, G12 round
  1 S2). GNU parses far deeper — measured clean to roughly 70,000 levels, then it dies
  of a stack overflow of its own (SIGSEGV at 100,000) — but a recursive parse and drop
  overflow gvnix's stack long before that, so the excess gets GNU's own clean failure
  mode (one line on stderr, exit 2) instead of a crash. The golden case
  `test-edge-deep-nesting` pins 100,000 levels → exit 2, no crash.
- The `[` name is not registered as an applet in 0.1.0 (spec card §1: only `test` is
  registered). The `[ … ]` logic is implemented and unit-tested (`src/args.rs`); the
  five upstream `test_bracket_syntax_*` tests are excluded in `UPSTREAM.md` until `[`
  is registered. When it is, `[ ( a -a b ]` must report GNU's `[: ')' expected, found
  ']'` (G12 round 1 nit: today `test` has no `]` to report on).

## Deliberate deviations (approved by Claude)

- G12 round 1 (Claude, review of `0b540c31`), S1: a lone `--help` or `--version` prints
  **nothing** and exits 0 — POSIX and GNU silence ("`test --help` and `test --version`
  … exit silently with status 0", GNU 9.4 `src/test.c:826-836`), chosen over gvnix's
  own text. **G11 (docs/05-gates.md) is waived for `test`**: the gate's docs check
  wants `--help` to list the in-scope options, but `test` has no options of its own to
  list — to GNU every word is an operand — and Claude ruled GNU's silence wins. The
  help text is kept in `src/args.rs::help_text()` for the `[` applet, which GNU *does*
  honour the options on, and the golden case `test-help-alone` now pins the silence.

## Resolved questions

- `test --help` alone (G11 vs POSIX): resolved by G12 round 1 S1 above — silence, G11
  waived for `test`.
- `test -t 2`: remains a recorded limitation (above); the core hook it needs does not
  exist yet.