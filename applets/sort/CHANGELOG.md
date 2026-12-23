# `sort` changelog

## 0.1.11 — regression tests for the uutils CVEs (jobs 385-386)

- Golden cases planted from docs/etc/cve1.md (uutils coreutils CVEs and Zellic audit
  findings), each expected output recorded from GNU sort 9.4. gvnix already behaved like
  GNU on every row: no fix needed.
- `cve-2026-35348-nonutf8-files0-name` (errors): `--files0-from` with a non-UTF-8 file
  name in the list — uutils panicked; gvnix gives GNU's message (`cannot read:
  ''$'\377''.txt'`, shell-escaped, status 2).
- `zellic-g-signed-exponents` (text): `-g` orders `1e+3`/`1e-3` (and their negatives)
  numerically, ties broken by the line.
- `zellic-n-leading-plus` (text): `-n` takes a leading `+` as a sign.

## 0.1.10 — the negative `-n` prefix inverted 40 bits, not 56 (review round 1, job 358)

- 0.1.9's `num_prefix` packs a `-n` key's magnitude in 56 bits (a 24-bit digit count
  shifted by 32, plus the first four digits) and inverts it for a negative number — but
  with the mask `0x00FF_FFFF_FFFF`, 40 bits. The count's top 16 bits were never inverted,
  so among negatives only the count's low byte ordered: `-1` followed by 255 zeros
  (256 integer digits, far below -1) got a prefix **above** -1's and sorted after it. The
  fraction-only negative (`-0.5`-shaped, magnitude `0x00FF_FFFF_FFFF`) had the same width
  mistake. Both masks are now the full 56 bits (`0x00FF_FFFF_FFFF_FFFF`); every negative
  prefix stays below the zero prefix and every positive above it (asserted over the test
  set). `numeric_prefix_matches_numcompare` gained generated numbers of 255, 256, 257 and
  70 000 integer digits (both signs) plus `-1`, `-9`, `-10`; with the old mask the new
  cases fail (seen). A golden case `sort-n-huge-negative` (`sort -n` of `-1`, `-1` with
  256 zeros, `-2`, `5`) was recorded from GNU sort 9.4 and also fails on the old mask.

## 0.1.9 — `-n` on a big mixed file within 1.3x of GNU (release sweep 9, job 357)

- `sort -n` of 36 MB of mixed lines (words, numbers, long lines, tabs) took 0.164–0.172 s
  against GNU 9.4's 0.087–0.089 s, while plain `sort` was at parity: the cost was parsing
  a number on **every comparison**. Measured in-crate: a `-n` comparison averaged 23.3 ns
  against 2.5 ns for bytes, and `-g` was worse still (2.9x; its parse allocates per
  comparison — not this job).
- A `-n` comparison now has two shapes (both keep the comparator's order exactly, locale
  handling untouched). With no thousands separator — the C locale and every code that does
  not group — `numcompare` parses each side in one pass with no rescans. And a `-n` first
  key without separator, ignore or fold options now carries an order-preserving prefix in
  `Enc::pre`, computed once per line like GNU's key range: the sign class, the count of
  integer digits (saturating) and the first four of them, inverted for a negative. A
  comparison that differs in the prefix never parses either number; an equal prefix (two
  zeros, or numbers close enough) falls back to the full key comparison, so only the
  fallback can ever decide. `num_prefix` is property-tested against `numcompare` over 400
  random and 23 hand-picked lines (leading blanks, `+`, `-0`, `.5`, `1e3`, long digit runs,
  non-numbers as 0).
- The spill chunk heuristic went from 128 Ki to 32 Ki lines: a spilled buffer is re-read
  through the chunk merge, so sorting the chunks on more threads beats the deeper merge
  (measured; a 280 000-line buffer used 3 of 8 threads before).
- Measured, median of 11 runs, `LC_ALL=C`, release, 37.7 MB mixed file on the shared host
  (GNU 9.4 from the same host): `sort -n` 0.184 s → **0.121 s**, GNU 0.098 s — 1.9x down
  to **1.24x**; `-rn` 1.20x, `-k2n` 1.11x, `-u` 1.14x, plain 1.20x; 1 million numbers `-n`
  is **faster** than GNU (0.79x). `-h` stays at 1.6x, `-g` at ~2x (later work: a per-line
  cache of parsed numbers would serve both).
- No output changes: the encoder's order test now also covers `-n`, `-rn`, `-u -n`,
  `-s -n` and numeric second keys over an alphabet that makes prefixes tie while values
  differ, and every golden, gnu-diff and procdiff gate is unchanged.

## Unreleased (core change on main, Claude 2026-12-06): a run never has a name on Linux

- `tests/signals.rs` `sigterm_leaves_no_run_behind` failed once in CI (staging fb710051):
  a run was created with a name and its name removed right after, and a SIGTERM between
  the two left the file. On Linux a run is now created with `O_TMPFILE` through the core's
  `AuthFs::create_unnamed` (api-0.128): there is no instant with a name. Elsewhere (and on a
  file system without `O_TMPFILE`, or without `/proc`) the named-then-removed way stays.
  All unit, signal (24/24 under load) and golden suites pass. A sort job that rebases on main
  picks it up; the version stays 0.1.8 until then.

## 0.1.8 — a run is unnamed from creation; the runs wait in levels (job 95, M5)

- 0.1.7 made a waiting run a **name** in the temporary directory, so a signal ended the
  sort with every run behind it: `kill -INT` on a `-n -S 100k` sort of 4 million numbers
  left 1143 files there, `kill -TERM` 2354, and `SIGKILL` or the OOM killer leaves all of
  them — the core's own handler forwards the signal and takes the default action
  (`crates/gvnix-sys/src/children.rs:152-166`), so nothing of ours runs on the way out.
  Tests first: `tests/signals.rs`, three cases (INT, TERM, KILL) that wait until the
  process's own descriptors point into a `TMPDIR` of its own, signal that pid alone, and
  require death by that signal (the shell's 130, 143, 137) and an empty `TMPDIR`. All
  three are red against 0.1.7.
- A run is opened for writing **and** for reading and its name is removed at creation
  (`TmpDirs::create`): the kernel removes the file when the last descriptor closes, and no
  signal can stop that. A merge reads a run through the handle it was created with
  (`TmpFile::reader`), never by name. Where a platform may not remove an open file the
  run keeps its name and its `Drop` removes it — a fallback only; here it does nothing.
- A waiting run is therefore a descriptor, so their **number** is bounded
  (`engine::Levels`): the runs wait like the digits of a counter in base `--batch-size`,
  and a full level is merged, in its order, into one run of the level above.
  `runs_open_bound`/`levels_for` say the most that can be open at once;
  `run::merge_batch(nmerge, runs, ctx)` fits *that* into the free descriptors instead of
  `nmerge` alone; the spill store, the rows path and `-m` all feed their runs through the
  levels. Merging whole levels in their order, and what is left oldest first, is what
  keeps the output byte-identical, `-s` included.
- Measured, 20 000 numbers at `-S 512b` (1112 runs), the peak from `/proc/<pid>/fd`:
  **1091** descriptors (1082 of them runs) on 0.1.6, **45** (36 runs) now, and nothing
  left behind. 254 MB at `-S 10M`: 61 runs, 2 levels, 3 cascade merges, the same
  454 707 076 bytes written to the temporary directory as 0.1.6, peak 71 → **29**
  descriptors. `fd_limit` at `ulimit -Sn 64` and the ported uutils cases at 1024 pass;
  the five reviewed commands are byte-identical to GNU 9.4 under `--ulimit nofile=64:64`.
- `tests/fd_limit.rs`: the peak case is rewritten. 0.1.7 could require that no run be
  open outside a merge; now every run holds a descriptor from creation, and what is
  asserted is that they stay within the levels' bound — 91 for that input, 36 measured.
- CI's deep stage measured G10's 1 GiB row at x1.95 once; five rounds of that gate on one
  host give x0.68-x0.97, and the shape moves exactly the bytes 0.1.6 moves
  (`/proc/<pid>/io`: 2 773 734 820 written, 1 700 048 896 of it to storage, on both), so
  the levels add no pass there: 17 runs fill level 0 once, which is the one extra pass
  0.1.6's final merge does and GNU does (GNU holds 16 inputs plus its output too). The
  case that keeps that claim checked is new: `engine::tests`
  `::levels_add_at_most_one_merge_to_the_final_batching`, which for every `k` and run
  count up to 400 requires a level to merge only when it is full and the levels to cost at
  most one merge more than batching all the runs at the end alone.


## 0.1.7 — a run costs no file descriptor (job 79, M5)

- `sort -n -S 150b` on a 109 KiB file (over a thousand runs) failed at the usual soft
  limit of 1024 open files with `Too many open files`, exit 2, where GNU 9.4 succeeds for
  that command down to a soft limit of 6. Cause: `TmpDirs::create` kept a write handle
  **and** a read handle for every run until the final merge, so the number of runs was
  the number of open descriptors — measured as 1122 open descriptors for `-S 512b` on the
  same file — and a merge could not open its own inputs. GNU keeps its runs by name and
  opens one batch at a time (`merge` sort.c:3866–3960, `open_input_files` :2986,
  `nmrg` capped by `open_max` :3890–3900).
- `TmpFile` is now its name and nothing open: the writer is closed when the run is
  written, `TmpFile::open_read` opens a run for the merge that takes it (unlinking the
  name, as before), and a run still waiting is removed by its `Drop` — the normal end, an
  error, a cancel and a panic all run it. `engine::reduce_batches`/`merge_to_tmp` merge
  runs into runs until at most one batch remains, the pass structure of GNU's `merge`;
  the rows path (`rows.rs`) goes through the same passes with its own row runs
  (`merge_runs`, `open_runs`, `merge_rows`).
- `run::merge_batch(nmerge, ctx)`: `--batch-size`, never more than the descriptors free
  now (`fd_room`, GNU's `open_max`), and never less than 2. The spill store and `-m` both
  use it; `-m` no longer guesses half the free descriptors, which it needed only while a
  merged batch stayed open. An `--batch-size` above the limit is still refused, as GNU's
  `specify_nmerge` does (sort.c:1344–1376).
- Tests: `tests/fd_limit.rs` — seven cases that set their own low `RLIMIT_NOFILE`
  (`ulimit -Sn` in `sh -c`), because `xtask gate` runs with the high limit this machine
  pins: `-n -S 150b` on the `ext_sort.txt` fixture at 1024, 64 and 32; `-m` over 200
  inputs at the same limits; `--batch-size` at soft − 3, the largest value the rlimit
  check allows and more than a merge can open, so the batch has to be capped; a `-T DIR`
  that is empty after such a run, with a read-only `-T` as the control that it was the
  directory used; a sort tried at a list of descending limits and, at the first one where
  it fails, ending with `Too many open files` and an empty `DIR` — a written run is
  removed whether a merge took it or the process gave up (which limit that is, and which
  open loses, depends on how the test launches the core, so the case searches rather than
  assumes); the peak of `/proc/<pid>/fd` during a sort of that fixture
  with `-S 512b` (1122 before, 25 now); and the guard that the limit really reaches the
  child, read from the applet's own `--batch-size` rlimit message. Four of the seven fail
  before this change; `engine.rs` gained a unit test for the two cleanup paths (a run
  opened by a merge, a run no merge took), and the rows unit test now merges with a batch
  of 2, so its runs go through more than one pass.
- Unchanged: the run format (`RUN_VERSION` 1), the order of the merge passes and of the
  output, `-S`, `--batch-size`, and every message. `sort` still needs more descriptors
  than GNU at the extreme (a soft limit of 11 for the command above, GNU 6): the core's
  own few descriptors, not one per run.

## 0.1.6 — option value errors in GNU's order (api-0.80)

- `Sort` opts in to `OPTIONS_IN_ORDER` (04 §2): when the core's glibc-style option
  check fails at an argument, the core re-runs `parse()` on the arguments before it
  (`ctx.options_cut`); the applet answers with the error GNU's option loop gives,
  or `Ok` and the core's error stands. GNU checks option values **inside** that
  loop (`sort.c:4404–4662`), so `sort -k 0 -t` now says
  `field number is zero: invalid field specification ‘0’` (was:
  `option requires an argument -- 't'`); likewise for `-t`, `-S`, `-o`,
  `--batch-size`, `--parallel`, `--sort`, `--check`, `--random-source`, the
  in-loop `-cC` conflict and the obsolete `-POS2`. The checks GNU makes **after**
  its loop (ordering-option incompatibilities, `--debug` vs `-c`/`-o`, `-c`
  with several operands or `-o`, `--files0-from` with operands) are not raised
  there: the getopt error comes first. Nothing changes without `options_cut`;
  `walk` now reports an unknown short option as a `BadOpt` event at its position
  (GNU's `-POS2` is consumed by the `+POS1` case before a later `-Q` is reached).
- Tests: 48 goldens recorded from GNU (`sort-ord-*` in `tests/golden/errors.yaml`),
  a host differential `tests/tools/order-check.sh` (`order runs=99 differ=0`),
  unit tests for `parse()` with `options_cut` true and false (in-loop and post-loop
  cases). In-loop/post-loop lists with `sort.c` file:line in NOTES.md.
- Test hygiene: the unit tests in `src/run.rs`/`src/rows.rs` keep their `TMPDIR`
  entries in a `Scratch` guard removed on Drop (the gate's `note: tests left …`
  no longer names sort).
- Review round 2 (job 21), same version:
  - A `-k KEYDEF` is now an error at **its own position in argv**, on the normal and
    on the `options_cut` pass. GNU reads every KEYDEF inside its option loop
    (`sort.c:4514–4561`, `parse_field_count` :4518 "invalid number at field start"),
    so `sort -k nope --sort=x` says `invalid number at field start: invalid count
    at start of ‘nope’` (was: `invalid argument ‘x’ for ‘--sort’`, status 1), and
    `sort -k in -t`, `sort 1 ” -C -k g`, `sort -k in -k -s -S` likewise report the
    first KEYDEF. A KEYDEF that is a field name (the rows extension) is still
    accepted by `parse()` — only the edge says whether it names a field — but its
    message is raised in place of anything reported later, including before
    `--files0-from`'s list is read (`run`/`rows::reads_text`).
  - `xstrtoumax`'s error kinds are respected: `--batch-size`/`--parallel` are read with
    an empty suffix set and `-S` with the multiplicative one, so digits followed by
    anything else are `LONGINT_INVALID_SUFFIX_CHAR`, and that kind is reported even
    when the number itself overflows. `sort --batch-size 1K` now says
    `invalid suffix in --batch-size argument '1K'` (was: `invalid --batch-size
    argument '1K'`); same for `--parallel 1.0`, `-S 99999999999999999999999x`,
    `-S 1Qb`, `-S 10000000000000000000000%`.
  - Tests: 10 goldens more, recorded from GNU (the four measured arguments, one per
    numeric kind): `tests/golden/errors.yaml` is 87 cases; `order-check.sh` runs the
    new values in the same shapes, `order runs=153 differ=0`; unit tests for both
    rules; a randomized option-order differential against GNU 9.4
    (`sortwalk.py`, 3000 runs, seeds 1/2/3) prints `differ=0` for all three seeds.

## 0.1.5 — the sqlite store (F16, api-0.77)

- With `--store sqlite` (or `GVNIX_STORE=sqlite`) the lines go into a temporary SQLite
  database, keyed by `Cmp::encode`: order-preserving bytes of each key as it is compared
  (`-r` inverted; `-n` as sign, digit count, digits, fraction; `-f -d -i -b` as the text
  `custom_str_cmp` compares), then the whole line unless `-s` or `-u`. Equal keys come back
  in input order. Tested equal to `Cmp::compare` on 22 option sets. `Cmp::encodable`: byte
  collation, no `-g -h -M -V -R`, no field names, no thousands separator for `-n`;
  otherwise the spill store. `--store memory` keeps everything in memory.
- Benchmarks (docs/01 F16): one database is ~22× slower than the spill store on 1 GiB; the
  default stays spill.

## 0.1.4 — buffered run reads in rows mode

- The rows mode read each record of a spilled run with two unbuffered reads (two system
  calls per row): a 64 KiB `BufReader` now. `find tree-200k --select path,size | sort -k
  size` 0.99 → 0.49 s (G10 `find-rows-sort-size` x1.18). Text mode already read in chunks.

## 0.1.3 — a smaller default buffer for rows (api-0.72)

- Without `-S`, the rows mode (`gvnix run 'find T | sort -k size'`) buffers 8 MiB of rows
  (`rows::ROWS_DEFAULT_BUDGET`), not the text mode's 32 MiB: rows cost more memory per
  record. RSS 49 → 24 MiB on tree-200k, same wall time. Text mode is unchanged.

## 0.1.2 — messages quote through the core (api-0.71)

- `keys::quote_l` sets the codeset sort decided on and calls the core's `quote_arg`,
  which quotes by codeset since api-0.71 (it used to strip `‘’` and re-quote by hand; in
  C a non-ASCII field spec is now octal-escaped, as GNU does). The ported upstream tests
  that upstream runs in `LC_ALL=C` now say so (gvnix-test defaults to `C.UTF-8`).

## 0.1.1 — keyed sorts at GNU's speed

- `KeyEncoder` (02 §14.1, `src/encode.rs`): each line's first key (its range, and an 8-byte
  order-preserving prefix when it compares by bytes) is computed once when the buffer is
  sorted and when a merged run's line comes up, not in every comparison (GNU's `keybeg`/
  `keylim`). Keys of at most 8 bytes compare without touching the line.
- `--parallel=N` (default: the processors available, at most 8, as GNU; `GVNIX_THREADS`
  caps it): a buffer of at least 2 × 128 Ki lines is sorted as chunks on several threads
  (`ctx.par_map`, api-0.40) and the chunks are merged as the buffer is written, so memory
  stays within `-S`. Ties go to the earlier chunk: `-s` and `-u` are unchanged.
- `sort -t ' ' -k2,2 -k1,1` on 1 GiB: 33.6 s → 15.6 s (GNU 9.4: 14.3 s); a G10 bench for it.
- A buffer line costs 24 bytes of the `-S` budget (was 16).

## 0.1.0 — unreleased

- GNU sort 9.4: every in-scope option of spec card §2 (`-b -d -f -i -g -h -M -n -V -R -r
  -k -t -s -u -c -C -m -o -S -T -z`, `--parallel`, `--files0-from`, `--debug`,
  `--batch-size`, `--sort`, `--random-source`, the obsolete `+POS1 -POS2`), GNU's messages
  and status 2 for errors; `--compress-program` listed and refused.
- External merge sort: a bounded buffer (`-S`, default 32 MiB), sorted runs in unnamed
  temporary files (`-T`), merges `--batch-size` at a time; `-m` within the descriptor limit.
- Pluggable stores (`RunStore`, `pick_store`) and runs (`SortedRun`, a versioned run
  format); test hook `GVNIX_TEST_SORT_SPILL=1`.
- `-R` with `--random-source` in GNU's exact order, else the run's seed (`--seed`).
- Locale collation through the core's `Collation`.
- Structured input: `-k NAME` sorts rows by a typed field and keeps their schema; a plain
  sort of whole lines lowers to a Sort plan node.
