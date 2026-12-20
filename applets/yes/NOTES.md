# `yes` notes

## Known differences from GNU

1. **How an endless run ends is the core's, not a signal's.** GNU `yes` has no end: it stops
   when its stdout closes and it dies of `SIGPIPE`, so a shell reports 141. gvnix `yes` stops at
   the closed reader itself (`Flow::Stop`, spec card §7.3) and the core reports **status 141**
   for a stdout whose reader went away (04 §4), so the shell's number is the same and only the
   mechanism differs. It matters to a test: upstream's `test_yes.rs` asserts
   `signal_name_is("PIPE")`, which cannot hold here, so the ported helper asserts
   `code_is(141)` instead (`tests/uutils.rs`, marked `// gvnix:`). Inside `gvnix run` there is no
   signal at all on either side: the stages are threads. No in-scope flag behaves differently.

## Deliberate deviations (approved by Claude)

None.

## Open questions for review

1. **G9's *generated* edge cases cannot bound this applet — `applets/yes/CONTRACT_REQUEST.md`.**
   `xtask/src/edge.rs` gives its generated cases (`edge-stdin-*`, `edge-operand-*`,
   `edge-name-*`, `edge-operand-dev-null`, `edge-operand-fifo`) `max_stdout: None`, so the
   runner drains stdout to the end of a run that has no end; each of the 16 hits the 30 s case
   timeout and is reported as `hang: no exit within 30000 ms`. Measured on this branch
   (`cargo xtask golden yes --suite edge`, 2026-12-02): `38 passed, 16 failed`, and the 16 are
   exactly those generated cases — every `edge-huge *` case passes, because the generator cuts
   *those* at 1 MiB (`HUGE_STDOUT`), which is the same bound the card's §8 asks for and which
   `yes` handles by stopping with 141. Nothing under `applets/yes/` can set that cap, and GNU's
   `yes` would "hang" in the same harness, so this is a harness gap rather than an applet
   bug: applets/yes/CONTRACT_REQUEST.md asks for the one-line change and states the alternative
   (pass `GVNIX_TEST_MAX_OUTPUT_BYTES=1048576` to the generated cases of an applet whose output
   never ends).
2. **No cancellation case, on purpose.** 05 §G7.5 asks for a `signal:` case; spec card §8
   (corrected 2026-12-02 in `3e060ca2`) forbids stopping `yes` with a signal or a timeout, so
   this suite has none and `tests/golden/edge.yaml` says where the three ways a `yes` run ends
   are pinned instead. `yes` cannot be cancelled mid-run *and* have that be
   timing-independent: the run has no other end. Claude may want a core-level test of
   cancelling a `Source` stage instead.
3. **`DISTINCT` on an endless stream never sees the end, and the refusal message lists it as
   allowed.** `gvnix yes a b --sql "SELECT DISTINCT line LIMIT 5"` runs on (measured: killed by
   a 20 s `timeout`), because the core de-duplicates before it limits; the plan-time refusal
   text says "only WHERE, SELECT, DISTINCT and LIMIT work on it". `yes --sql
   "ORDER BY line"`/`"GROUP BY line"` are refused with exit 2, so the question is whether
   `DISTINCT` should be refused the same way (core, not applet: `unbounded()` is `yes`'s, the
   fragments are the core's). `applets/yes/USAGE.md` §7 tells users to bound the run with
   `LIMIT`/`WHERE` instead; no test of ours depends on `DISTINCT` terminating.
