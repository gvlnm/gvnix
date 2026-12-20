# `tee` notes

## Known differences from GNU

For the in-scope flags and operands (`FILE…`, `-a`, `-i`, `-p`, `--output-error[=MODE]`)
there are none that this applet chooses to make. They are covered by:

- `cargo xtask gnu-diff tee`: **736 cases identical** — every flag and MODE alone and
  combined, with outputs that really fail (`/dev/full`, a directory, `/dev/mem`, a missing
  directory), abbreviations, clusters, `--`, and `-h`/`-V`;
- the golden text, errors and pipeline suites, every expectation recorded from GNU;
- 33 of the 35 upstream tests, whose expectations are the reference's (see `UPSTREAM.md`,
  "Adapted assertions"), plus the MODE × error-kind matrix in
  `linux_only::each_mode_answers_a_closed_stdout_the_way_gnu_does`;
- the two FIFO tests in `tests/uutils.rs`: a FILE operand whose reader goes away is exit 141
  in silence with no MODE and exit 0 in silence with `-p`, matching coreutils 9.4.

Review follow-up 1 ran its own 44-case probe set against GNU 9.4 and found only the two
things below (the help/version text, and the byte count of a partial flush, which the review
does not treat as a bug). Both were then re-checked here; the one real difference it found —
`printf x | tee --output-error=exit-nopipe f > /dev/full` leaving the FILE empty — is fixed
by api-0.16 and pinned by `tee-stdout-full-exit-nopipe`.

Two differences are not the applet's to make:

1. **`--help` and `--version` print gvnix's text**, not GNU's (08 §2: the wording may
   differ; G11 checks that every in-scope option is listed, and
   `args::tests::help_text_lists_every_in_scope_option` pins that). The layout is GNU's —
   usage line first, then the summary, then the options, then the MODE block — and
   `-h`/`-V` stay refused as GNU refuses them.
2. **A gvnix pipeline is not a shell pipeline.** When the next stage stops reading, the core
   does not treat it as an error (04 §4: "Inside a gvnix pipeline a closed downstream is not
   an error"), so `gvnix run 'seq 1 1e8 | tee | head -n 1'` ends silently with status 0,
   where `sh -c '… | tee | head -n 1'` reports 141 for `tee`'s `SIGPIPE`. `tee-early-close`
   documents the gvnix behaviour; with a MODE in effect the same difference shows in the
   messages (`'standard output': Broken pipe` is only ever ours when the downstream is not a
   gvnix stage).

## Deliberate deviations (Claude's approval requested)

1. **`tee -p` does not notice a closed *pipe* output while it is blocked reading.** GNU
   polls the input and its outputs together (`pipe_check` → `iopoll`, `tee.c:431-496`), so
   with an output that is already a broken pipe and an input that never produces bytes it
   finishes at once. Measured against the pinned reference in that shape (upstream's
   `make_broken_pipe` + `make_hanging_read`, which is `test_pipe_mode_broken_pipe_only`):

   ```
   GNU  tee -p : exit 0 after 0.00 s
   gvnix tee -p : still running after 5.0 s — blocked reading an input that never ends
   ```

   The status is 0 either way once the input ends, so this is a latency difference, not a
   wrong answer: a stage here can learn that its output failed only from a write
   (`ChunkIter::next_chunk_max`, `input.rs:418`). `CONTRACT_REQUEST.md` §2 asked for the
   poll; api-0.16 does not take it — `docs/CHANGELOG.md`: "`tail -f` needs the same (M5),
   and it will be designed then. Until then it is an approved deviation." The test stays
   excluded with that reason, and its `make_hanging_read` helper is kept.
   Two shapes that look like this one are not: `sleep 3 | tee -p | true` measured 3.001 s
   (GNU) against 3.002 s (us), and `sleep 3 | tee -p > /dev/full` is not a pipe at all, so
   `iopoll` does not apply there either.
2. **`-i` is "do not look at cancellation".** GNU's `-i` is `signal (SIGINT, SIG_IGN)`: the
   copy runs to the end of its input. The applet's equivalent is not to examine
   `ctx.cancelled()` while `-i` is set. The pipeline is still cancelled — the stages around
   `tee` stop, its input reaches end-of-file, and `tee` finishes the copy of what it was
   given — which is what the spec card's "(cancellation still works for the pipeline)"
   needs. Without `-i`, `tee-cancel` shows the usual 130 within 1.5 s.

The two deviations of the previous round are gone, not relabelled: taking the stage's write
error at the point it happens (`Output::take_error`, api-0.16) put GNU's ordering back —
`descriptors[0]` first, and the `exit` MODES leave the run there — so a FILE after stdout no
longer receives a buffer the reference never writes, and the two diagnostics of one buffer
come out in output order. `tee-stdout-full-exit-nopipe` and `tee-stdout-full-warn` (both
recorded from GNU) are the pairs that show each half.

## Open questions for review

1. **Spec card §4.1/§4.3 say "pass-through", and `describe()` declares a text copy.**
   Answered by the review: `gvnix.text@1` with no lowering and no pushdown is right for M2;
   passing rows through unchanged is revisited in M3. Kept here because the wording of the
   card still reads "pass-through", and the next person will ask: `InputKind::Either` is fed
   the *text* the producer renders (04 §9), which is why `lowering: PlanFragment::None` and
   `supports: Supports::default()` are the honest answers, as `cat`'s card has for the same
   shape.
2. **May an applet call a `#[doc(hidden)]` method?** Answered by the review: no —
   `StageIo::finish_out` is out of this applet, `Output::take_error` in. Recorded here so
   the reason is not lost: `finish_out` ends the stream and settles the stage's inputs, so
   calling it mid-run is what made the ordering of the outputs wrong.
3. **Which half of a stdout failure is the core's?** The default MODE's `EPIPE` answers
   itself: status 141, nothing said — the same thing the core would give (`registry.rs:274`),
   and what the reference's `SIGPIPE` death gives. One detail differs from the letter of the
   review's note: to know that a failure *is* an `EPIPE` the applet has to take the error out
   (`take_error()` is the only way to see what an output answered), so the applet sets the
   141 rather than leaving it to the core. Not taking any error with no MODE cannot work:
   a `/dev/full` stdout with no MODE must be named `'standard output'` and the copy must go
   on, which is GNU's answer and is recorded from it in `tee-stdout-full-default`. If the
   core would rather own that branch, what it needs is a way to ask what the port answered
   without taking it.
4. **`edge-operand-fifo`** — resolved in api-0.16 (§4 above): the generator pairs a reader
   with an applet whose card §5 has a `Write` path row and no `Read` row.
5. **G10 and the card's benchmark** — resolved in api-0.16 (§3 above): `stdin:` plus
   `random-1mib-x100`. `tee-card` measures x1.00.

## Things worth knowing (not deviations)

- **The stage buffers; GNU does not.** `tee.c` sets every output `_IONBF` and POSIX says
  tee "shall not buffer output", so `run` flushes stdout after every buffer (as `cat` does
  before a read that may block). Without it `test_tee_output_not_buffered` hangs: the first
  byte would sit in the stage's writer. The flush is also what makes a failed write to the
  stage's output surface where GNU reports it.
- **The buffer size is the reference's, not the core's.** `next_chunk_max(8192)` matches
  GNU's `char buffer[BUFSIZ]`, and that is what makes the amount already written elsewhere
  when one output fails identical (8192 bytes of stdout in the `--output-error=exit` +
  `/dev/full` rows). The core would hand out 128 KiB.
- **`-` is a file named `-`** (POSIX, and the reference: `printf x | tee -` writes the
  file), so the actions use `Action::files` (which keeps `-` as a resource) rather than
  `Action::paths` (which skips it), and the input is always the stage's.
- **A missing FILE operand is not an error**: `tee` creates it. The errors in the golden
  suite come from a path under a missing directory, a directory, and a mode-0444 file.
- **`edge-huge` passes for free**: the only valued option is `--output-error=MODE`, and an
  absurd MODE is a usage error before anything is opened.
- **A byte count after a partially-flushed buffer is not a stable expectation.** How much
  reaches a FILE before a closed downstream ends the run varies in the reference itself (the
  review measured 8, 16 or 24 KiB in six runs of
  `yes | head -c 300000 | tee f g | head -c 1`), so the tests here assert *complete or
  empty*, never a partial count.
