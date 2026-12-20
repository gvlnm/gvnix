# `paste` notes

Measured against GNU coreutils 9.4 in the reference container
(`cargo xtask gnu-run paste -- …`, source GNU 9.4's `src/paste.c`),
and pinned by the golden suites (`--record-from-gnu`) and the gnu-diff matrix.
Review round 1 (M5) checked this file against its own differential
(the review's differential script, not shipped: 169 cases, stdout+stderr merged and the
exit code, run under `C.UTF-8`, `C` and `en_US.UTF-8`): 166 matched in each locale, and
the three that differed are REQUIRED 1 below. After the fixes all 169 match in all three
locales; the review confirmed everything else here.

## Known differences from GNU

Behaviour: none for in-scope flags (`-d/--delimiters`, `-s/--serial`, `-z/--zero-terminated`,
FILE operands with repeated `-`). Notable agreements, each pinned by a case:

- A finished column keeps its position: the separator is still emitted for it
  (`paste.c:292-300`, `paste.c:279-291`), including after the LAST column ended
  (`paste-uneven`, `paste-d-cycle`: a trailing `3\t`/`3,` row).
- The delimiter cycle restarts at every row (`paste.c:221`) and, in `-s`, at every
  operand (`paste.c:364`) — not "continues across the file", which `-s` does within
  one operand.
- A failed `fopen` is fatal in parallel mode, before any output (`paste.c:197-205`),
  and soft in serial mode (`paste.c:352-357`); a directory operand opens and fails
  at read time, closing its column — the row it belongs to is completed first
  (`errors: paste-err-dir-operand`).
- The `-d LIST` is collapsed BYTE-wise (escapes `\\0 b f n r t v \\`), `-d ''`
  answers `"\0"` (`paste.c:473`), and the only value error is the unescaped trailing
  backslash: one message, c-maybe-quoted argument, exit 1, no "Try" line
  (`paste.c:500-506`), modelled in `args::quote_delim_arg`.
- A final line without a terminator still terminates the output row
  (`paste.c:314-321`, `src/run.rs`); in `-s` even an empty operand contributes one
  terminator (`paste.c:394-399`).

One resource difference, accepted:

- **GNU writes a long line byte by byte; `paste` holds it.** One line per column is
  in memory while it is read — the same shape `nl` and `comm` have, and 04 §9.1
  allows buffering within one line. Measured on the reference host with the release binary
  (`target/x86_64-unknown-linux-gnu/release/gvnix-dev paste …`, peak RSS of the child,
  one 64 MiB line `L`):

  | shape | GNU 9.4 | gvnix |
  |---|---|---|
  | `paste L a` | 2.1 MiB | 67.8 MiB |
  | `paste L L` | 2.1 MiB | 133.6 MiB |
  | `paste -s L` | 2.1 MiB | 68.3 MiB |

  That is the whole bound: one line per column, plus one 64 KiB output batch — a
  segment that fills a batch goes to the port itself (`run::seg`), so a long line is
  held once, not twice (before that rule it cost 133.7/198.8/133.6 MiB, and the review
  measured 148/214/148 MiB on a dev build). Nothing else grows with the input:
  G7 `paste-bounded-mem` keeps RSS growth under 64 MiB across a 1 GiB merge, and
  one operand without `-s` streams (`run::paste_one`). USAGE.md §1 states the bound
  for users.

## Deliberate deviations (approved by Claude)

None.

## Implementation notes worth knowing for review

- Message order: diagnostics are emitted exactly where the reference calls `error ()`.
  In parallel mode that is during the same round, after everything written before it
  (glibc's `error()` flushes the output; `io.soft_error` does the same, 04 §4). In
  `-s` the order is the reference's own: the operand's terminator is written FIRST
  (`src/paste.c:398-399`) and the read error reported after it (401-410) — found by
  review round 1, REQUIRED 1, visible with `2>&1` on the host. Pinned by
  `run::tests::a_read_error_follows_the_terminator_written_for_its_operand` (text
  path) and `tests/rows.rs` (row path); the golden pipeline cases that would show
  the same merge need `2>&1` in `gvnix run` — CONTRACT_REQUEST.md §1. Never collected
  for the end.
- Terminal output (review round 1, REQUIRED 2): both output decisions are made once
  in `run`, next to each other — `renders_text()` and `Output::is_terminal()` (api-0.78),
  the latter kept in `Em.terminal`. When it is true the bytes of a row are handed to
  the port as the row ends (`run::row_end`), because GNU's stdio line-buffers a
  terminal; off a terminal the 64 KiB batching is untouched, so G10 is unchanged. The
  single-operand path already writes every chunk (`run::paste_one`) and needs nothing.
  Measured with the review's interactive script (not shipped): `paste -` and
  `paste - -` show a row while the input is still open (GNU: yes), `paste -s` stays
  silent until its terminator (GNU: no, and so is gvnix). `Em`'s rule is unit-tested
  on its own (`run::tests::a_row_reaches_a_terminal_as_the_row_ends`).
- `seg` sends a segment of `BATCH` bytes or more to the port directly, so a long
  line exists once (`Col.cur`) instead of also in the batch — the shape of the resource
  difference above. Unit-tested on `Em` (`a_line_that_fills_a_batch_goes_straight_to_the_port`).
- `paste - -` (pitfall 2): two `-` operands share the stage input; columns then read
  one LINE at a time alternately (`Col.shared`), like the reference's two handles on
  one `stdin`. Chunk reads would hand a whole chunk to whichever column asks first.
- Text output uses the 04 §9.1 fast path (64 KiB batches, comm's size); a rows
  consumer gets text-schema rows from the same code (`line_with`), so both paths
  agree byte for byte — G4 runs every case twice, and `-z`'s rows render via
  `text.rs::ZeroRows` (rev's pattern).
- Single operand without `-s` streams (`run::paste_one`, upstream's
  `write_single_input_source` shape), so a 1 GiB or `/dev/zero`-like input stays
  bounded (G7 `paste-bounded-mem`, G9 edge).
- G10 measured: wall ×1.12 of GNU, peak RSS inside the card's limit (the numbers are
  in `GATES.md`, regenerated with every gate run).

## Open questions — answered by review round 1

1. Quoting of the bad `-d` argument goes through the core's gnulib port
   (`gnu::quotearg`, api-0.71 — the one `ls`/`stat` use), `c-maybe` with
   `quote_these_too = ":"` exactly as the reference calls it (`paste.c:505-506`,
   `paste.c:502-503`). A NON-UTF-8 argv still cannot be fed by `cargo xtask gnu-run`
   ("xtask cases are UTF-8 text") nor expressed by the golden harness, so the octal
   rendering of undecodable bytes stays pinned by unit tests — **the review's answer:
   that is enough.** Its own differential runs `-d $'\xff\'` against GNU under
   `C.UTF-8`, `C` and `en_US.UTF-8` and gets identical bytes in all three, because the
   rendering follows the run's codeset; it is a real argv, so the rule is confirmed
   end-to-end from the outside. Nothing in the applet changed.
2. The `-s` interleaving of a read error and the row's terminator: **observable, and
   REQUIRED 1** — the host's `/usr/bin/paste` is the same 9.4 and `2>&1` shows the
   terminator first. `paste_serial` now writes the terminator (bytes path and rows
   path) before `report`, and the parallel-mode order (`a dir`, `dir a`, `a dir b`,
   `dir dir`, `big dir`, `dir big`) was already the reference's and is unchanged.
3. The card's G7 item 7 diamond: **the review's answer is yes** — `run_diamond` with
   `["in0", "in1"]` (`tests/diamond.rs`, spill and bounded edges) is the expected
   spelling until the F9 port syntax exists; the pipeline-suite case `paste-diamond`
   stays the one-edge shape. Same split as comm's.
