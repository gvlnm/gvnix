# `csplit` notes

## Known differences from GNU

1. *(resolved, job 356)* A write error on a piece file used to be reported at the write,
   not at the close: gvnix wrote a piece unbuffered (one `write(2)` per line) and printed
   GNU's write-failure wording `write error for 'xx01'`. A per-line `write(2)` is also
   what made an ordinary split ~5x GNU (release sweep 9). Pieces are now written through a
   buffer that flushes at piece close (as GNU's stdio does), so the failure surfaces at
   `fclose` with GNU's wording `xx01: No space left on device`, the exit status and the
   cleanup are the same, and the ported upstream tests (`test_write_error_dev_full`) pass
   as upstream has them. (The cleanup claim was wrong in 0.1.1: GNU's `cleanup_fatal`
   removes every piece made so far on a failed close, gvnix left the earlier ones. Fixed
   in 0.1.2, job 359.) A mid-piece overflow of the buffer still surfaces at the write
   that flushes it, with the `write error for '…'` wording, as GNU's fwrite failure does.
2. **Back-references in a regex are refused.** `csplit re '/\(ab\)\1/'` prints
   `csplit: ‘/\\(ab\\)\\1/’: invalid regular expression: back-references are not supported by
   gvnix`, exits 1 and writes nothing; GNU splits at the match. The core's `gnu::posix_regex`
   has no back-references (as `grep -G` and `sed`, `docs/LIMITATIONS.md`). Found in review
   round 1 (2026-12-09).

3. **Signals are not handled; a killed process leaves its pieces.** GNU installs
   `interrupt_handler` for SIGINT/SIGTERM/SIGHUP: the pieces it made go (unless `-k`).
   gvnix catches none of them in `csplit`, so a signal kills the process where it stands
   and the pieces stay. Measured 2026-12-09 (GNU 9.4 in the reference container; gvnix dev
   build) on a run with pieces in flight:
   - single-stage `csplit …`: all three leave the pieces — GNU 130/143/129 with 0 files,
     gvnix 130/143/129 with the pieces made so far.
   - multi-stage `gvnix run '… | csplit … | …'`: SIGINT reaches the run's cancellation —
     the runner's SIGINT handler raises the shared cancel flag, csplit's checks remove the
     pieces: 130, 0 files, as GNU. SIGTERM and SIGHUP have no handler on the runner at all
     (it registers SIGINT only): 143/129, the pieces stay.

   The fix is the core's, not this applet's: the runner would have to catch SIGTERM/SIGHUP
   and stop the stages, and a single-stage applet would have to ask for stop signals via
   `ctx.catch_stop_signals()` — which covers SIGINT/SIGTERM only and installs with
   SA_RESTART, so it cannot end a blocked read either. (Round 3: called out as a core
   item, deliberately not worked around here.) What csplit does remove, when it is alive
   to see the failure, are the pieces of outcomes it observes: a cancelled run, and a
   gone count reader — EPIPE on the process's stdout with SIGPIPE default, or the
   downstream gvnix stage closed — under GNU's buffer-and-flush semantics (G12 round 3).
   In particular `seq 10 | csplit - 4 | head -c0` — 141, 0 files, as GNU: the final flush
   meets the gone reader and the pieces go with it.

## Deliberate deviations (approved by Claude)

None.

## Open questions for review

None.
