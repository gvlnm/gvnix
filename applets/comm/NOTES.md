# `comm` notes

Everything measured below was run in a scratch directory with `LC_ALL=C.UTF-8` and the host's
GNU coreutils 9.4 (`/usr/bin/comm --version` → `comm (GNU coreutils) 9.4`), which is the same
release the reference container pins (`tests/gnu-ref/VERSIONS.md`), and with
`cargo xtask gnu-run comm -- …` where the container was needed. Golden expectations come from
the container itself (`--record-from-gnu`).

## Known differences from GNU

None in the command's behaviour. Every flag of card §2 is implemented, `comm - -` included, and
all of it is checked against the reference: the 47 rows of `tests/gnu-diff.yaml` over its 9 corpus
inputs (423 cases), 56 text and 29 error goldens recorded from the pinned container, and the
review's own 65-case differential run in three locales (a script, not shipped), which ends at `cases=65 differ=2` in
`C.UTF-8` and `en_US.UTF-8`. The two that remain in that pair, and the five that appear only in
`LC_ALL=C`, are the core's, not this applet's:

| # | Behaviour | Scope | Why |
|---|---|---|---|
| 1 | `--help` and `--version` print gvnix's text, not GNU's | every applet | The core owns the option list and the version banner (04 §2, G11 asks that the in-scope options are listed). `comm`'s text is clap's rendering of GNU's own help strings, byte-identical before and after review round 1 (`--help`/`--version` are recorded as goldens with `stdout:` dropped, the way `cut` does it). |
| 2 | in `LC_ALL=C`, an operand name in a usage message is quoted ‘x’ where the reference writes 'x' | every applet | The quoting style is the core's `QuoteStyle`, and the review records it as a known follow-up for all applets. In `C.UTF-8` and `en_US.UTF-8` both sides use the ‘…’ style and the messages match. |

What used to be on this list and is **not** any more, both from the review's open questions:

- **`comm - -`.** The reference closes its two `stdin` handles, the second `fclose` fails with
  EBADF, and `error (EXIT_FAILURE, errno, "%s", quotef (infiles[i]))` exits there — after the last
  line, before the `--total` summary and before the `input is not in sorted order` complaint
  (`src/comm.c:388-391`, `src/comm.c:393`, `src/comm.c:419-421`). Measured with
  `cargo xtask gnu-run comm -- - -` and `cargo xtask gnu-run comm -- --total - -` on `a`,`b`,`c`:

  ```
  stdout  a, \tb, c                     stderr  comm: -: Bad file descriptor    exit 1
  ```

  and with an input whose alternating read *is* disordered (`c`,`b`,`a`) the per-input
  `comm: file 2 is not in sorted order` still appears, before it, and the summary complaint still
  does not. We produce all of that: `run`'s `one_stream` case ends with
  `soft_error("-", EBADF)` in exactly that position (goldens `comm-dash-dash-closes-stdin`,
  `comm-dash-dash-total`, `comm-dash-dash-unsorted`, `comm-dash-dash-rows`,
  `comm-dash-dash-error-record`). What we reproduce is the reference's *answer*; the stage input is
  still the core's to close, and we do not close it — there is no second `fclose` here, only its
  result. The record is a real one (`path: "-"`, `errno: EBADF`, `code: 9`), so it routes like any
  other (`--err_Closed=errno = 'EBADF'`).
- **A bad `--output-delimiter` before `--help`.** `--help`/`--version` are declared as ordinary
  flags, so `parse` orders the three checks the way the reference's single option pass does:
  values (`src/comm.c:474-479`), then the display (`case_GETOPT_HELP_CHAR`, `src/comm.c:487`),
  then the operands (`src/comm.c:494-509`). The core cuts argv at the first `--help`/`--version`
  (`registry.rs:193-199`), so that is exactly the token order `parse` sees. Goldens
  `comm-err-delimiters-before-help`, `comm-err-help-ends-options`,
  `comm-help-same-delimiter-twice`, `comm-help-alone`; upstream's own
  `output_delimiter_multiple_different_prevents_help`, which it had marked `#[ignore]` for this
  very reason, now runs and passes.

## Deliberate deviations (for Claude to approve)

1. **The `--total` summary is a side row** (`Output::side_row`, 04 §4) of
   `coreutils.comm.total@1` = `{unique1, unique2, shared}`, not a row of
   `coreutils.comm@1`. Card §4's field list is `{line, column}` and append-only, and there is
   no line a summary row could carry, so the mechanism `ls` uses for its `total` line is the
   one the contract offers. Consequences, all pinned in `tests/golden/structured.yaml`:
   `comm-total-emit` (not written by `--emit`), `comm-total-sql-keeps-schema` (travels with a
   `WHERE` that keeps the schema), `comm-total-select-drops-summary` (a projection drops it).
   The *text* of the line is GNU's exactly (`comm-total`, `comm-z-total` goldens), including
   that the counts are not of what was printed but of what was compared
   (`comm-total-suppressed`).
2. **`-1`/`-2`/`-3` keep the suppressed rows from being emitted at all**, in text *and* in
   rows: `comm -1 x y --emit jsonl` has no `column: 1` rows. The alternative — emit every
   row and let the formatter skip the text — would make `-1` mean different things to a
   person and to a query. Pinned by `comm-jsonl-suppressed`. The indentation of the columns
   that remain is the reference's (`Columns::new`, `src/comm.c:171-197`), pinned by `comm-1`,
   `comm-2`, `comm-13`, `comm-23`, `comm-123`.
3. **The text fast path (04 §9.1) is used.** `run` writes the formatter's bytes in 64 KiB
   batches when `io.out().renders_text()`; rows are built only when a stage reads them. The
   reason is G10: without it the card's benchmark measured **×2.15 of GNU** (73 ms vs 34 ms
   for 1e6 lines), with it **0.45–1.09×** (the G10 row of `GATES.md`). Both paths call the same
   two writers (`upstream::comm::Columns::write` and `write_total`), never a second
   implementation, and G4/G7 pass on both paths (`golden comm --suite text|pipeline
   --force-rows`). On a terminal the batch does not wait for 64 KiB: `Output::is_terminal()`
   (api-0.78) is read once, next to `renders_text()`, and carried in `Emitter`, which then
   hands over after every finished line (`line`, and `total` — it drained already). GNU's
   stdio line-buffers a terminal, so the reference shows a line as soon as it has one; a
   batch held to its fill showed nothing while the input waited — `paste`'s review found it
   (the paste review's interactive script, not shipped: `comm - /dev/null` → gnu yes, gvnix
   NO). Off a terminal nothing changes, which is the path G10 measures; `run::tests`
   pins the batch itself in both wirings, since no golden can hold a terminal open.
4. **Inputs are read as chunks, not through `Input::lines`.** `Input::lines` builds a line
   buffer per line — one allocation per line — which was most of the ×2.15 above. `Side`
   therefore keeps one reused chunk buffer and one reused line buffer per side, and rotates
   the two lines of history the order check needs by swapping them (the same shape as the
   reference's four rotating `linebuffer`s, `src/comm.c:364-367`). `tests/uutils.rs` and
   `run::tests::lines_span_the_read_chunks` cover the straddling and the final line without a
   terminator. **Exception kept for correctness:** when both operands are `-` and one port is
   wired, both sides read the same stream, and the reference takes one *line* at a time from
   it — a whole chunk handed to one side would be the wrong interleaving — so that case uses
   the line iterator (`Side::read_line_by_line`, measured by `run::tests::
   two_dash_operands_share_the_stage_input`). That is also the case which ends with the
   reference's second-close record ("Known differences from GNU"), so a run of it exits 1.
5. **A `-` operand for the second side reads the `right` input port when the core wired
   both.** Card §1 and 02 §2.4 say to read with `input_named("left")`/`("right")`; today the
   runner wires one port per stage (named after `AppletMeta.inputs[0]`, `exec.rs:1652`), and
   two ports only appear in the core's diamond harness (`testing::run_diamond`). So `run`
   checks `io.input_names()`: with a single port, `-` is the stage input exactly as GNU's
   `stdin` (`src/comm.c:292-294`), and with both wired the second `-` reads `right`. The
   diamond test (`tests/diamond.rs`) passes through **spill and bounded** edges, which is what
   proves the merge reads the two ports in turn (02 §2.4 rule 2).
6. **The benchmark's corpus items.** Card §10 says `comm {corpus:sorted-a-1e6}
   {corpus:sorted-b-1e6}`; `xtask corpus` has no such items (its list is in
   `xtask/src/corpus.rs:8-27`). `benches/bench.yaml` uses `numbers-1e6` against itself (all
   lines pair) and against `jsonl-1e6` (none do, the largest output), which bound the same
   code path from both ends, and says so. `join`'s card names the same two items.
7. **A locale name that is well formed but has no data (`xx_YY`) is the CLDR root order, where
   the reference compares as in `C`.** The name is one `Collation::is_locale_name` accepts, so
   the core builds a collator for it; glibc would refuse it only because *that host* has no such
   locale installed. Measured, `f1` = `a`,`B` against `f2` = `B`,`a`, `--check-order`:

   | `LC_ALL=` | the reference | this applet |
   |---|---|---|
   | `not-a-locale` | `\tB`, `\t\ta`; `file 1 …`; exit 1 | the same (golden `comm-locale-name-that-is-no-locale`) |
   | `xx_YY` | `\tB`, `\t\ta`; `file 1 …`; exit 1 | `a`, `\t\tB`; `file 2 …`; exit 1 (root order) |

   The review confirmed the first row is the core's rule now (api-0.64, `is_locale_name`, shared
   with `sort`) and that the second stays as it is: gvnix does not ask the host which locales it
   has (02 §11.1, the owner's answer). Pinned by
   `run::tests::a_wellformed_name_with_no_data_is_the_root_order`; it is a golden only in the
   sense that the container cannot record it — `edge.yaml` would need `skip_gnu`, which 06 §4
   allows only in the structured and pipeline suites.

## Open questions — the review's answers (round 1)

1. **Should the core let an applet check option *values* before it answers `--help`?**
   *Answer: it already can — no hook is needed, so `CONTRACT_REQUEST.md` §1 is withdrawn.* The core
   cuts argv at the first `--help`/`--version` (`registry.rs:193-199`), so `parse` sees exactly the
   options that came before it; what was missing was that clap's `ArgAction::Help` answered *for*
   the applet. Declaring the two options as ordinary flags (`args::Display`, the way `head` and
   `env` do it) lets `parse` order its own checks as the reference's option loop does: values,
   then the display, then the operands. Done: the four cases the review lists are goldens
   (`comm-err-delimiters-before-help`, `comm-err-help-ends-options`,
   `comm-help-same-delimiter-twice`, `comm-help-alone`), and upstream's
   `output_delimiter_multiple_different_prevents_help` is no longer ignored.
2. **The reference's second `fclose (stdin)`.** *Answer: emulate it.* Done — "Known differences from
   GNU", the second list, and the `comm-dash-dash-*` goldens. The record is a normal error record
   (`path: "-"`, `errno: EBADF`, `code: 9`), so structured mode and `--err_…=` routing behave as for
   any other input error, and `--total` correctly produces no summary line.
3. **A locale name glibc does not have.** *Answer: `Collation::is_locale_name` is now the core's one
   rule (api-0.64, found in this branch's own CONTRACT_REQUEST §2): a name not shaped like a locale
   is byte order, as GNU's failed `setlocale` leaves it, and `sort` calls the same function.* `comm`
   needed no change — it already uses `Collation::from_ctx` — and its answer is now the reference's,
   so the mismatch in the table below is closed and pinned by
   `comm-locale-name-that-is-no-locale`. A well-formed name with no CLDR data (`xx_YY`) stays the
   root order, by the owner's reading of 02 §11.1: that is deviation 7. The measurement that opened
   the question (`f1` = `a`,`B`, `f2` = `B`,`a`; byte order puts `B` first, the root order puts `a`
   first):

   | `LC_ALL=` | GNU `comm --check-order f1 f2` | our `comm` before api-0.64 | our `comm` now |
   |---|---|---|---|
   | `not-a-locale` | `\tB`, `\t\ta`, `file 1 …`, exit 1 (bytes) | `a`, `\t\tB`, `file 2 …`, exit 1 (root) | the reference's ✓ |
   | `xx_YY` | `\tB`, `\t\ta`, `file 1 …`, exit 1 (bytes) | root order | root order (deviation 7) |

   Before the merge this was worse than it looks: our `sort` gave the byte order for `not-a-locale`
   (its own `plausible_locale`) while `comm` gave the root order, so `sort`'s output did not read
   back as sorted in `comm`'s eyes — the one promise 02 §11.1 makes.
4. **`--check-order` and a *later* disorder after a Flow::Stop.** *Answer: accepted as pinned.*
   When the reader closes, the stage returns `Status::OK` without the `input is not in sorted order`
   line (04 §4: downstream closing early is not an error). GNU has no such case; `comm-reader-gone`
   pins the behaviour we chose.

## Notes for the next M5 multi-input applet (`join`, `paste`)

- `testing::run` wires the test's stdin as a port named `in`, while the runner names port 0
  after `AppletMeta.inputs[0]` (`crates/gvnix-runner/src/exec.rs:1652`). Unit tests that use
  `-` operands work either way **only** through `open_operands` (it shares port 0); an applet
  that addressed `input_named("left")` directly would read nothing under `testing::run`.
- `Input::share()` is `pub(crate)`, so an applet cannot take a second owned handle to a port;
  the only way to read two ports at once is `lockstep`/`select` (which hold `&mut StageIo`,
  so they cannot be used while writing) or one line/chunk at a time per port. `run.rs`'s
  `Source::Port` is the second form.
- If the reference closes something twice, and `join`/`paste` will meet the same question: the
  place to reproduce that is where its `fclose` sits in the source, not at the end of `run`. For
  `comm` that position is *between* the last output and the `--total` summary
  (`src/comm.c:388-393`), which is the observable part. `StageIo::err_record`/`soft_error` flush
  the output first, and the buffer an applet keeps for its own fast path needs its own drain
  before the message (`em.drain(io)` here).
