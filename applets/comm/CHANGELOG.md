# `comm` changelog

## 0.1.2 — regression tests for the uutils CVEs

- **CVE-2026-35346** (non-UTF-8 bytes out): golden `cve-2026-35346-non-utf8-bytes-unchanged`
  (text): lines with a `\377` byte in FILE1, FILE2 and in both come out byte for byte.
- **CVE-2026-35347** (pre-reads inputs; hangs on endless input): golden
  `cve-2026-35347-devzero-head-c-bounded` (pipeline, live against bash+GNU): a 1024-byte
  line of NULs from `head -c 1024 /dev/zero` on a pipe merges and prints (GNU itself hangs
  on the unbounded `comm f /dev/zero`, so per docs/etc/cve1.md the case is bounded);
  Rust test `cve_2026_35347_fifo_read_line_by_line` (tests/cve.rs): comm opens a FIFO,
  reads it while a writer feeds it and prints as it merges — no pre-read, no seek. A FIFO
  cannot be a golden case's `files:` on either side, hence the Rust test. No code change:
  gvnix 0.1.1 already behaved like GNU on all of these (docs/etc/cve1.md probes).

## 0.1.1 — unreleased

- **A terminal shows each line as `comm` makes it.** The §9.1 text batch (64 KiB) is handed
  to the port after every finished line when `Output::is_terminal()` says the output is one
  (api-0.78, 04 §9.1): GNU's stdio line-buffers a terminal, so the reference prints a line as
  soon as it has one, while `comm - /dev/null` or `comm /dev/null -` with a pipe held open
  printed nothing until 64 KiB had been collected or the input ended (`paste`'s review,
  the paste review's interactive script: gnu yes, gvnix NO). The flag is read once,
  next to `renders_text()`, and carried in `Emitter`; `line` and `total` hand over with it. Off
  a terminal nothing changes — the batch G10 measures — and `run::tests` pins the batch itself
  in both wirings, which the goldens cannot do.

## 0.1.0 — M5: compare two sorted inputs

- GNU coreutils 9.4 `comm`: every option of spec card §2 — `-1 -2 -3`,
  `--check-order`/`--nocheck-order`, `--output-delimiter=STR`, `--total`, `-z`,
  `--help`/`--version` — with the reference's messages, its `usage (EXIT_FAILURE)` status 1
  for usage errors, and its operand messages (`missing operand`, `missing operand after ‘x’`,
  `extra operand ‘z’`). No out-of-scope option exists for this command (card §3).
- The merge is the reference's `compare_files` (`src/comm.c:255-421`) line for line: an input
  that ended counts as greater than any line, a shared line is stepped on both sides, and the
  order check runs exactly where GNU runs it — including the second look at the last two lines
  when an unpairable line turns up after them (`src/comm.c:378-380`). So the default mode
  warns once per input, *after* the output that preceded it, ends with
  `input is not in sorted order`, and keeps going; `--check-order` is fatal and prints no
  summary line; `--nocheck-order` never checks.
- Order and comparison use the core's one collator (`Collation::from_ctx`, 02 §11.1), so
  input written by `sort` in the run's locale reads back as sorted.
- Both inputs are read in turn, never one to its end first (02 §2.4 rule 2), through
  `StageIo::open_operands` (`-` is the stage input, as GNU's `stdin`) or, when the core wired
  both named ports, through `input_named("right")`. `tests/diamond.rs` proves it with
  `testing::run_diamond` over spill **and** bounded edges.
- Columns are rows: `coreutils.comm@1` = `{line, column}` (card §4), so `--sql "WHERE
  column = 3"`, `--select`, `--emit`, routing on `column` and error routing on `errno` are the
  core's. `-1`/`-2`/`-3` also keep the suppressed rows from being emitted as rows. The
  `--total` summary is a side row (`coreutils.comm.total@1`) whose text is GNU's line.
- Bounded memory: one reused chunk buffer and one line buffer per side, plus the two lines of
  history the order check needs, rotated by swap — nothing grows with the input. The card's
  benchmark measures 0.45–1.09× GNU (it was 2.15× with the core's line iterator and a
  per-line allocation; see NOTES.md, 04 §9.1's text fast path).
- Upstream: `uu_app()`, the column-indentation rule, the separator rules and the summary line
  are adapted from `vendor/uutils-coreutils/src/uu/comm`; the reader, the order check and the
  merge loop are fresh because upstream answers differently from the reference in four proven
  places (`UPSTREAM.md`). All 46 upstream tests are ported; three carry the reference's
  expectation.
- Gates G0–G11 pass (`GATES.md`, the run on the tree this branch now carries): 56 text, 29 error,
  25 structured, 16 pipeline (each run on both output paths) and 67 edge golden cases; 423
  `gnu-diff` cases identical; 71 unit tests plus the 46 ported upstream tests, at 94.5% line
  coverage; 600 s of fuzzing with no findings.

## 0.1.0 — review round 1 (M5)

Two behaviours the review asked for, both already raised as open questions in this branch's own
NOTES.md, plus a cleanup. The version stays 0.1.0: nothing in the schema, the actions table or the
option set moved.

- A bad `--output-delimiter` is reported where the reference reports it — inside the option pass —
  so it now wins over a later `--help`, while a `--help` still wins over what follows it and over
  the operand check. `--help`/`--version` are declared as ordinary flags for that; their text is
  byte-identical to 0.1.0's, checked against the saved 0.1.0 output. `CONTRACT_REQUEST.md` §1 is
  withdrawn: no core change was needed, the core already cuts argv at the first `--help`. Goldens
  `comm-err-delimiters-before-help`, `comm-err-help-ends-options`,
  `comm-help-same-delimiter-twice`, `comm-help-alone`; upstream's
  `output_delimiter_multiple_different_prevents_help`, which it marks `#[ignore]` for this very
  case, runs and passes now — 46 ported, 0 excluded.
- `comm - -` ends the way the reference's does: after the lines, `comm: -: Bad file descriptor`
  from its second `fclose (stdin)`, exit 1, and — because that exit sits before the summary in
  `compare_files` (`src/comm.c:388-393`) — no `--total` line and no
  `input is not in sorted order` complaint. In structured mode the rows are unaffected and the
  record is an ordinary one (`path: "-"`, `errno: EBADF`, `code: 9`), so `--err_…=errno = 'EBADF'`
  routes it. Measured with `cargo xtask gnu-run comm`; goldens `comm-dash-dash-closes-stdin`,
  `comm-dash-dash-total`, `comm-dash-dash-unsorted`, `comm-dash-dash-rows`,
  `comm-dash-dash-error-record`.
- Merged `origin/main` (api-0.62, 0.63, 0.64). api-0.64 answers CONTRACT_REQUEST §2:
  `Collation::is_locale_name` is the one rule for a name that is no locale, shared with `sort`, so
  input `sort` wrote in `LC_ALL=not-a-locale` now reads back as sorted here. Golden
  `comm-locale-name-that-is-no-locale`, recorded from the reference container. A well-formed name
  with no collation data (`xx_YY`) stays the CLDR root order by the owner's reading of 02 §11.1 and
  is recorded as a deviation (NOTES.md 7, USAGE.md).
- The review's own differential (a script, not shipped), is 65 cases and now
  differs in two of them only — `--version` and `--help --bogus`, both because the help and version
  text is gvnix's, as for every applet. In `LC_ALL=C` five more differ, all of them the core's
  `QuoteStyle` in operand messages (the review notes that as a follow-up for all applets).
- Hygiene: removed the 15 `/tmp/gvnix-comm-unit-3540646-*` fixture directories that an earlier
  version of the unit-test fixture left behind (before its `Drop` and the per-test sequence
  number); the current one cleans up.

Both fixes are covered: 8 new unit tests (three for the option ordering, three for the shared-`-`
ending, two for the locale rule) and 10 new goldens — 3 text, 4 errors, 2 structured, 1 edge. The
gate table, the benchmark rows and the coverage figure above are the re-run on that tree.
