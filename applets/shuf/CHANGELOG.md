# `shuf` changelog

## 0.1.1 — the review's two follow-ups

Both asks of `CONTRACT_REQUEST.md` waited on core work, and `api-0.96`
(`docs/04-linkage-contract.md`) is it. This release is the applet side of the two changes the
review of 0.1.0 asked for once that landed (`REVIEW.md`): the `rs.bin` rows in the GNU matrix,
and no `fuzz_args` skip for a repeat into a file. The 0.1.0 entry below stays as the history
of the round that asked for them, including what the harness could not do at the time.

- **The GNU matrix now pins draws from this applet's own fixture (§1).** `tests/gnu-diff.yaml`
  gains a top-level `files:` (api-0.96, what `CONTRACT_REQUEST.md` §1 asked for): `tests/fixtures/shuf/rs.bin` is written into every
  case directory on both sides, so 40 `--random-source=rs.bin` rows — a twin of every
  `/dev/zero` shape, 57 argument vectors → 97, 1140 cases → 1940, all identical — compare a
  real permutation where the `/dev/zero` row can only compare the most visible order there
  is, and a row that draws more than the fixture's 1024 bytes compares the reference's
  `‘rs.bin’: end of file` at the same draw (`random-1mib`: both sides print nothing and exit
  1). A wrong `{ file: … }` path fails the run rather than thinning it, checked with the path
  broken on purpose.
- **`fuzz_args` no longer declines a repeat into an `-o` file (§2).** The runner now caps a sandboxed stage's own output file
  (`GVNIX_TEST_MAX_FILE_BYTES`, 16 MiB under `xtask fuzz`, api-0.96), so
  `-r -n 5551555555555 -e a -o out` runs in the fuzzer and ends in about half a second with
  `shuf: write error: File too large` — measured on the built target (`NOTES.md`), pinned by
  `a_write_past_the_test_file_cap_is_the_ordinary_write_error`, which runs the capped shape
  in a child process because an rlimit cannot be undone. The target's only skip is the
  applet's `unbounded()` again.
- Nothing above changes what shuf prints or exits for an argument: the applet's behaviour is
  untouched; what changed is what the gates can compare. No `--random-source` behaviour, no
  option, no message moved.

## 0.1.0 — unreleased

- Initial implementation.
- G5, first half: every `gnu-diff` row now names one random source. Without
  `--random-source=FILE` the two sides draw from their own sources and a row that permutes
  more than one line matches only by chance — that was 57 of 272 rows red at `ae27744`. The
  57 vectors × 10 corpus inputs × stdin and FILE operand are 1140 cases, all identical.
  The matrix harness mounts no fixture of this applet, so each row's source is `/dev/zero`,
  `/dev/null`, an unopenable path, or the case's own `input`; `CONTRACT_REQUEST.md` asks
  for the goldens' `files:` mechanism, and `tests/golden/text.yaml` covers the fixture bytes.
- G5, second half: the draws themselves are pinned. `src/run.rs` carries a 36-row table —
  four fixed byte strings against the input shapes the port chooses a different path for
  (whole permutations, `-n` on a pipe = the reservoir and on a FILE = the array, `-r`, `-e`,
  `-i`, the sparse map, `-z`) — with GNU 9.4's stdout, stderr and exit code recorded in the
  reference container. No change to `src/` was needed: the port already draws the same bytes.
- G5, third half: upstream's test suite. `tests/uutils.rs` ports 72 of the 77 upstream tests
  under their names; the 5 that assert uutils' own `--random-seed` are excluded in
  `UPSTREAM.md`. Where upstream expects its own surface (clap's messages, `write failed`, a
  range GNU refuses), the port keeps the test and asserts the reference's answer, marked
  `// gvnix:` with the `cargo xtask gnu-run shuf` measurement.
- `USAGE.md` (every option with its example and real output, the fields, `--sql`/`--emit`/
  routing/pipelines on them, what is planned), `NOTES.md` (which reference path is ported
  where and which test pins it, and the measured facts a later change could break),
  `UPSTREAM.md` (the approach per function, the excluded tests, and the generated check of
  the byte consumer: 4000 pairs over the same random source, 0 differences).
- The option-error order, both directions: six more `errors.yaml` cases (38 → 44) — a value
  the option loop refuses before a later getopt error, and, when the getopt error comes
  first, the core's `ctx.options_cut` meaning nothing after `shuf.c`'s loop may answer (the
  `-e`/`-i` conflict is not reported), a duplicated `-o` and a duplicated `--random-source`
  answered in the loop with one line and no `Try` line, and `--help` on both sides of a
  refused value. `NOTES.md` gains the split of `shuf.c:401-497` that `args.rs` pointed at.
- `fuzz/fuzz_targets/fuzz_args.rs` bounds itself: it timed out on `-z -e -r -o tf` with an
  operand, which is `-r` without `-n` — endless by declaration, and the in-process harness
  cannot stop a stage — so it now skips what `unbounded()` declares, as `applets/tail`'s
  target does, leaving those shapes to `shuf-early-close-endless` and `shuf-cancel`.
  `fuzz shuf`: no findings on either target.
- A unit test's unopenable path is `/nonexistent-gvnix-shuf/no-such` rather than a bare
  `/nonexistent`: on a shared CI host a name at `/` is somebody else's to create, and there
  it existed empty, which answers `no lines to repeat` instead of the open error. Same
  assertions; the recorded message is the reference's for the new name.
- G9, the deep stage's finding at `541d0697`: `shuf -i99-90229499` — thirteen bytes asking
  for the whole permutation of 90,229,401 values — went past the 5 s one fuzz input may
  take. That array is 715 MB and its draw over 3 s here; the reference spends 707 MB and 7 s
  on it. `randperm`'s memory limit is now a budget: 128 MiB, half the single allocation G9
  flags (docs/05 §G9), so `MAX_DENSE` is 2^24 elements and a new `MAX_SPARSE` bounds the
  sparse map at 2^22 drawn values — a count asks for the same kind of work, and
  `-i 1-4000000000 -n 20000000` was 1.8 GB and 6 s. Above either bound the answer is the
  reference's own `xalloc_die` words, `memory exhausted` exit 1, before anything is drawn;
  the argument that timed out is a unit case. `sparse` also stopped re-inserting the map
  entry for index `i`, which its own comment already explained nothing reads again: 903 MB
  at `-n 10000000` as the reference's two inserts stand, 486 MB without the dead entry. A
  verbatim `sparse_swap` is kept in the tests as the oracle that no drawn value changed.
- G9's second finding, from a 600 s run here (`timeout-5ec76484e585`): the output cap G9
  sets is a sink on the stage's **stdout**, and a file the applet opens through the sandbox
  is not that sink, so a repeat into an `-o` file has a length that only an argument bounds
  — `-r -n 5551555555555 -e a -o out` filled 245 MB of the scratch tree in the 5 s one
  input may take and was reported as a timeout, where the same count on the port is cut at
  1 MiB and ends in microseconds. The reference writes the same 11 TB; it is the harness
  that cannot watch the run. `fuzz_args` now declines a vector that repeats into a file,
  next to the existing `unbounded()` skip, and the shape is pinned by
  `a_repeat_written_to_a_file_holds_the_count` instead (`-n 0` with it, which leaves an
  empty file and no error on either side). `CONTRACT_REQUEST.md` §2 asks for a size bound
  the sandbox enforces on a stage's own output file, as `GVNIX_TEST_MAX_SLEEP` does for
  sleeps. The artifact that reported it replays in 0 ms: in fork mode libFuzzer's parent
  names the last unit it *dispatched*, not necessarily the one that stalled — the shape was
  found by hand from what the log said it was doing.
- G10's finding, and the first time `benches/bench.yaml` ever ran (in CI it sat `NOT RUN`
  behind G9; the first local run answered x1.64, a second one an hour later x1.95, against
  a 1.5 limit): a whole permutation of a million lines. The draws are not what costs — the
  same million draws over `-i 1-1000000`, with no lines to hold, run *faster* than the
  reference, and the same lines read in the input's own order (a `/dev/zero` source draws
  zeros, so every swap is a self-swap) run at the reference's speed. What costs is walking
  the line index in the permutation's order. `read_input`' `line[]` was a `Vec<&[u8]>`:
  16 bytes a line where the reference's array of pointers is 8, built twice over — once to
  count the lines, once to write them. `line_offsets` cuts the buffer once, into 8-byte
  offsets, and `the_offsets_are_the_references_cut` holds that cut to `split_seps`,
  upstream's verbatim copy of the reference's, for both terminators and every shape that is
  one byte wide; an input over 4 GiB, where an offset would not fit, keeps the reference's
  cut. The same bench then answered x1.17 wall and 27,904 KiB to the reference's 23,808 (its
  limit is 2× the reference + 8 MiB), with the same bytes out; `GATES.md` records a second
  run of it at x1.31.
