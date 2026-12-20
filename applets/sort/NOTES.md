# `sort` notes

## Known differences from GNU

None for the in-scope flags in the C, POSIX and C.UTF-8 locales (G4, G5: 1170 differential
cases identical; a randomized comparison with GNU 9.4 over keys, options and separators,
with and without the forced spill path, found none). Outside those locales:

- Text order comes from the core's `Collation` (card §3), an ICU approximation of glibc:
  lines that differ only in blanks can tie-break differently in `en_US.UTF-8` (example in
  CONTRACT_REQUEST.md §6). Numbers use the locale's decimal point and thousands
  separator for `en_*` and a few common European locales; others use C's.
- `-M` knows the English month abbreviations (C, POSIX, C.UTF-8, en_*), not other
  locales' `nl_langinfo(ABMON)` names.
- `-R --random-source=F` gives GNU's exact order in C, POSIX and C.UTF-8 (where
  `strxfrm` is the identity); in other locales GNU hashes `strxfrm`'s output, which gvnix
  cannot reproduce, so the shuffle differs (it is still a valid one).
- A locale name that cannot be a locale (`not-a-locale`) is GNU's `setlocale` failure: C
  order and `--debug`'s "failed to set locale". A well-formed name of a locale that is not
  installed is taken as that locale (GNU would fall back to C).
- `--batch-size` above the descriptor limit is refused at run time (GNU: while parsing),
  with GNU's message; without `/proc` the limit is taken as 1048576.

## Option errors in GNU's order (0.1.6, api-0.80)

`Sort` sets `OPTIONS_IN_ORDER = true` (04 §2): when the core's glibc-style check fails
at argument *k*, the core calls `parse()` again on the arguments before *k* with
`ctx.options_cut`; `parse()` returns GNU's error for those options, or `Ok` — and then
the core prints its own. `args::parse` keeps every check where GNU runs it: the
`for e in events` loop is GNU's `while ((c = getopt_long (…)) != -1)` switch
(`src/sort.c` of the reference GNU tree: optstring `short_options` :547, the
loop 4404–4662), and only the checks after the loop are skipped when
`options_cut` is set. The `+POS1 -POS2` arguments of the obsolete syntax are consumed
by the `+POS1` case itself (case `1`), so an error there is reported before getopt
reaches a later argument; `walk` therefore defers an unknown short option to a
`BadOpt` event, reported when the loop gets to it, not while scanning.

**In-loop checks (run on the cut pass; errors as GNU prints them):**

| option | GNU (sort.c) | port (`src/args.rs`) |
|---|---|---|
| `+POS1 [-POS2]` | case `1` :4414–4461: `parse_field_count` w/ `"invalid number after '-'"` :4438, `"invalid number after '.'"` :4441, `badfieldspec … 'stray character in field spec'` :4454; an invalid `+POS1` silently becomes a file (msgid `nullptr` :4426) | `Ev::Plus` in the events loop |
| `--sort=WORD` | case `SORT_OPTION` :4466, `XARGMATCH ("--sort"…)`:4467 (invalid/ambiguous, status 1) | `"sort"` in the events loop (`argmatch_error`) |
| `--check=WORD` | case `CHECK_OPTION` :4488, `XARGMATCH ("--check"…)` :4490 | `"check"` in the events loop |
| `-c`/`-C` conflict | cases `'c'`/`'C'` :4493–4496, `incompatible_options ("cC")` :4495 | `'c'/'C'` in the events loop |
| `-k KEYDEF` | case `'k'` :4514–4561: `parse_field_count` :4518/:4527/:4546/:4555, `badfieldspec` :4523 (field number is zero), :4532 (character offset is zero), :4561 (stray character) | `'k'` in the events loop (`keys::parse_keydef`); a KEYDEF that is a field name keeps its position as a pending error — see the next section |
| `--batch-size` | case `NMERGE_OPTION` :4569–4571 → `specify_nmerge` :1330 ("minimum --batch-size argument", "too large") | `"batch-size"` in the events loop |
| `-o FILE` | case `'o'` :4573–4576 ("multiple output files specified" :4575) | `'o'` in the events loop |
| `--random-source` | case `RANDOM_SOURCE_OPTION` :4579–4582 ("multiple random sources specified" :4581) | `"random-source"` in the events loop |
| `-S SIZE` | case `'S'` :4589–4591 → `specify_sort_size` :1384 (`xstrtol_fatal` on error) | `'S'` in the events loop (`parse_sort_size`) |
| `-t SEP` | case `'t'` :4593–4616: empty tab :4597, multi-character tab :4608, incompatible tabs :4613 | `'t'` in the events loop |
| `--parallel` | case `PARALLEL_OPTION` :4622–4623 → `specify_nthreads` :1445 ("number in parallel must be nonzero") | `"parallel"` in the events loop |
| unknown short option (`-Q`, `-5`) | glibc's own error, when the loop reaches it; `command()` declares `-y` and the digits `0`–`9` (GNU's `-POS2`/Solaris shapes), so the core leaves those to the applet: `walk`'s `BadOpt` prints glibc's message at the right position | `Ev::BadOpt` |

(`--compress-program`'s "multiple compress programs specified" (:4500–4502) is out of
scope: gvnix rejects the option itself, also on the cut pass — noted as a deviation.)

**Post-loop checks (skipped when `options_cut`; the core's getopt error wins):**

| check | GNU (sort.c) | port |
|---|---|---|
| `--files0-from` with FILE operands | :4663–4672 ("extra operand" :4669, "file operands cannot be combined with --files0-from" :4671) | guarded by `skip_post_loop` before the events tail |
| inheritance of global options; `gkey_only` | :4712–4737 (not errors; computed either way) | same code, no error raised |
| ordering-option incompatibilities (`-gn`, per-key OPTS) | `check_ordering_compatibility` :4134–4149, called :4740 | `later` block, guarded |
| `--debug` with `-c`/`-C`/`-o` | :4742–4749 (`incompatible_options` :4748) | `later` block, guarded |
| `-c` with more than one operand | :4794–4799 ("extra operand %s not allowed with -%c" :4797) | `later` block, guarded |
| `-c`/`-C` with `-o` | :4803–4805 (`incompatible_options` :4804) | `later` block, guarded |

### A `-k KEYDEF` is an error at its own position in argv (round 2)

GNU reads **every** KEYDEF inside the loop, so its error precedes any later option's
error, any getopt error after it, and every post-loop check. One KEYDEF cannot be
answered there: a field name (`-k size`) is this applet's rows extension (spec card
§4.1) and only the edge says whether it names a field. `parse()` therefore keeps that
message (`keydef`, raised through `keydef_wins`) and prints it in place of anything
this pass reports later:

| pass | what happens |
|---|---|
| normal | a later in-loop value error, or any post-loop check (`:4663`, `:4740`, `:4744`, `:4797`, `:4804`), is replaced by the KEYDEF error; with nothing else wrong the deferral stands |
| `options_cut` | the KEYDEF error is the answer: the core's getopt error is at a later argument |
| `run` | `rows::reads_text` asks whether the run reads text (an operand, `--files0-from`, or a bytes edge); if so the KEYDEF error is returned **before** `--files0-from`'s list is read (`:4663`) and before any file is opened |

Measured (GNU 9.4 first, `LC_ALL=C.UTF-8`), all matched by 0.1.6 now:
`sort -k nope --sort=x h in`, `sort -k in -t`, `sort 1 ” -C -k g`,
`sort -k in -k -s -S` → `invalid number at field start: invalid count at start of
‘<first KEYDEF>’`, status 2. `-k 0` (a position) errors at that same point, as
before. An *earlier* argument's error still wins: `sort -k 0 -k x` reports
`field number is zero`, `sort -Q -k x` the getopt error (`sort-ord-*-getopt-first`).

### `xstroumax`'s error kinds (`--batch-size`, `--parallel`, `-S`)

`specify_nmerge` (:1330) and `specify_nthreads` (:1445) call
`xstrtoumax (s, nullptr, 10, &n, "")` — no suffix is valid — and `specify_sort_size`
(:1384) `xstrtoumax (s, &suffix, 10, &n, "EgGkKmMPQRtTYZ")`. `xstrtol.c` keeps scanning
after the number overflows (`err = LONGINT_OVERFLOW`, :117) and OR-es an invalid
suffix character onto it (:135/:138, and :242 after a *valid* unit); `xstrtol-error.c:66-69`
prints the suffix kind for `LONGINT_INVALID_SUFFIX_CHAR` **and** for
`LONGINT_SUFFIX_CHAR_WITH_OVERFLOW`, so an invalid suffix wins over "too large". Measured,
GNU first:

| arguments | GNU | 0.1.6 before |
|---|---|---|
| `sort --batch-size 1K` | `invalid suffix in --batch-size argument '1K'` | `invalid --batch-size argument '1K'` |
| `sort --batch-size=99999999999999999999999K` | `invalid suffix in --batch-size argument '…'` | `invalid --batch-size argument '…'` |
| `sort --parallel 1.0` | `invalid suffix in --parallel argument '1.0'` | `invalid --parallel argument '1.0'` |
| `sort -S 99999999999999999999999x` | `invalid suffix in -S argument '…'` | `-S argument '…' too large` |
| `sort -S 1Qb` | `invalid suffix in -S argument '1Qb'` | `-S argument '1Qb' too large` |
| `sort -S 10000000000000000000000%` | `invalid suffix in -S argument '…'` | `-S argument '…' too large` |

Unchanged where GNU agrees: `--batch-size=1`/`=0` keep `specify_nmerge`'s own two-line
message with `quote()` (‘1’), an overflowing number with a *valid* unit stays
"too large", and `--parallel` with an overflowing number stays `SIZE_MAX` (no error,
:1448's `return SIZE_MAX`).

Proofs: `tests/golden/errors.yaml` `sort-ord-*` (48 cases recorded from GNU: three
bad-value-before-getopt-error tails and one getopt-error-first per in-loop option,
one per post-loop check) and `sort-ord-k-name-*` + `sort-xstr-*` (10 more, round 2);
unit tests `options_cut_reports_in_loop_value_errors`,
`options_cut_skips_post_loop_checks`, `a_field_name_keydef_error_keeps_its_position`,
`the_keydef_check_precedes_every_read`, the new `buffer_sizes`/`usage_errors_match_gnu`
lines; `tests/tools/order-check.sh` (host GNU 9.4 vs the gvnix binary, bare and around
an operand, `order runs=153 differ=0`). A randomized option-order differential
over the same options (a reviewer's script, not shipped; 3000
argument-vectors per run, seeds 1, 2, 3, compared against `/usr/bin/sort` with
`LC_ALL=C.UTF-8`) prints `sortwalk runs=3000 differ=0` for all three seeds:

```
$ cd $(mktemp -d) && python3 -I sortwalk.py target/debug/gvnix 3000 1  # the script is not shipped
```

## A run is unnamed from creation, and the runs wait in levels (0.1.7 job 79, 0.1.8 job 95)

GNU holds its runs as names and opens one batch at a time: `merge` (sort.c:3866–3960)
loops over `sortfiles` and calls `mergefps` on at most `nmrg` of them; `open_input_files`
(:2986–3300) opens as many as the descriptors allow and `mergefps` merges with the fewer it
got, retrying on `EMFILE` (:3203–3260); `nmrg` itself is capped by `open_max` (:3890–3900),
whose value comes from `getdtablesize`/`ulimit -n` (:876, :1172–1200). That is the shape
0.1.7 copied, and it fixed the descriptor problem: a 109 KiB input at `-S 150b` is over a
thousand runs, 0.1.6 kept a handle per run, and the sort failed at the usual soft limit of
1024 (measured 1122 open descriptors at `-S 512b`). What it did not survive was a signal: a
name is removed by our code, and on `SIGINT`, `SIGTERM`, `SIGKILL` or the OOM killer none
of our code runs — the core's handler (`crates/gvnix-sys/src/children.rs:152-166`) forwards
the signal to the children gvnix started and takes the default action, which ends a linked
stage *by the signal* (`crates/gvnix-cli/tests/signals.rs:88-105`). Measured: `kill -INT` on
a `-n -S 512b` sort of that fixture left 439 files in the temporary directory.

0.1.8 goes back to 0.1.6's creation discipline — open, unnamed, read through the handle —
and adds what 0.1.6 did not have: a bound on how many runs may be waiting.

- `TmpFile { w: Option<WriteHandle>, r: Option<ReadHandle>, fs, named, name }`.
  `TmpDirs::create` opens the run for writing **and** for reading and then removes the name
  (`named` records the one platform where that is not allowed, and `Drop` is the cleanup for
  that case alone). The kernel removes the file when the last descriptor closes, so a run
  cannot outlive the process by any ending. `writer()`/`reader()` take the two handles once
  each; a merge reads through `reader()` (`engine::readers`, `rows::open_runs`,
  `run::open_ins`), never by name. The name is copied for a reader's messages, not moved out
  of the run — the `Drop` fallback needs it.
- `engine::Levels<T>` holds the waiting runs like the digits of a counter in base
  `nmerge`: level `i` keeps at most `k-1`, and the `k`-th arrival merges all `k` of them, in
  their order, into one run of level `i+1`. `into_runs()` yields the rest oldest first and
  `reduce_batches`/`reduce_runs` merge that tail as 0.1.7's passes did. Merging whole levels
  in their order is what keeps the output identical, `-s` included.
- `engine::runs_open_bound(k, levels) = (k-1)×levels + k` is the most that can be open at
  once; `engine::levels_for(k, runs)` is the depth a cascade reaches (it over-estimates,
  which only lowers the batch). `run::merge_batch(nmerge, runs, ctx)` binary-searches the
  largest `k ≤ --batch-size` whose bound fits the free descriptors (`fd_room` less three for
  the input, the output and the run being written), floored at 2. `store::expected_runs`
  estimates `runs` from the input size (`bytes×4/budget + 16`), or `u64::MAX` when the size
  is unknown. A smaller `k` costs more passes and never a different output.
- The peak is a function of the limit, not of the input: for 1112 runs the bound is 76 at
  `k = 16`, 43 at 8, 25 at 4, 14 at 2, and `merge_batch` takes the largest that fits.
  Measured on this machine, `/proc/<pid>/fd` during `sort -n -S 512b` on that fixture: 1091
  (0.1.6), 25 (0.1.7 — its batch, the runs waited as names), **45** now, 36 of them runs;
  and nothing left in the directory at any ending. GNU 9.4 succeeds at a soft limit of 6 for
  that command, we at 32 (`tests/fd_limit.rs`): that gap is the handles of the runs, the
  accepted price of a cleanup no signal can skip.
- What the levels cost in bytes, measured (`/proc/<pid>/io` and the inodes the process's
  descriptors name, TMPDIR on disk). A shape that reaches `k+1` runs or more moves exactly
  what 0.1.6 moved: 1 GiB at `-S 64M` (17 runs against batch 16) is 2 773 734 820 bytes
  written and 1 700 048 896 to storage on both, and GNU moves more (3 068 113 465); the
  level's one merge is the pass 0.1.6's final `reduce_batches` does there, and GNU's does
  (it holds 16 inputs plus its output, so its batch is 16 as well). The exception is a run
  count of exactly `k`: 6 150 000 bytes at `-S 1500k --batch-size 7` costs 0.1.6 7 runs and
  6 164 480 bytes and this 8 and 12 316 672 — the full level merged although the last merge
  could have read it. Making the merge lazy (only when one more run would pass the bound)
  would fix that and raise the peak to `k×levels + k`; left as it is.
- Not changed: the run byte format, `-m`'s `avoid_trashing_input` copy, the order of the
  passes, or any output. Nothing in `crates/` was touched.

## Deliberate deviations (approved by Claude)

- `--parallel=N` (0.1.1): the number of threads that sort a buffer (default: the
  processors available, at most 8, as GNU; never more than `ctx.workers()`, which
  `GVNIX_THREADS` sets). As GNU, a thread gets at least some lines (GNU's
  `SUBTHREAD_LINES_HEURISTIC`; gvnix uses 32 Ki lines, measured: a spilled buffer is
  re-read through the chunk merge, so more parallel sort beats a deeper merge);
  unlike GNU, merging runs is single-threaded. The output
  does not depend on the thread count.
- Rows (`-k NAME`): equal keys keep their input order; there is no last-resort comparison
  of rows (a row has no single text). The producer's side rows (`ls`'s headers and totals)
  are dropped. The sorted rows print with the producer's formatter (the core does this
  for rows passed through unchanged, since CONTRACT_REQUEST.md §5 was answered).

## Memory: the default budget

GNU sizes its buffer from the inputs (about 1.5–4 line structs per input byte, capped by
the physical and resource limits), which for a 1 GiB file is a buffer of gigabytes. gvnix
caps the budget at **32 MiB** without `-S` (`run::DEFAULT_BUDGET`): the lines' bytes plus
16 bytes of bookkeeping per line. Above it, sorted runs go to temporary files and are
merged, `--batch-size` (16) at a time, through 128 KiB read buffers. A run is unnamed and
open from its creation, and the runs that wait are merged away by `engine::Levels`, so the
number of open descriptors is bounded by the limit rather than by the number of runs, and
`-S` may be as small as GNU allows (0.1.8). `-S SIZE` (bytes, `%` of physical memory) replaces
the budget, never less than GNU's minimum. The G7 case `sort-bounded-mem` sorts 1 GiB
through a pipeline within 64 MiB of growth.

## Pluggable stores and runs

Owner's decisions (2026-11-14), so that other backends can come later without touching the
comparison or the output:

- **Stores** (`src/store.rs`): `trait RunStore { push(line); finish() -> sorted source }`
  holds the lines and gives them back in comparator order. `MemStore` (inputs known to
  fit) and `SpillStore` (bounded buffer, sorted runs, k-way merge) are the two
  implementations; `pick_store(args, ctx, …)` is the one place that chooses (a SQLite-shard
  store would be added there). Every store's output is identical. (Rows mode, `rows.rs`,
  still has its own spill path; it can move behind the same trait with a row record.)
- **Runs** (`src/engine.rs`): the merge (`Merger`) takes `Vec<Box<dyn SortedRun>>` and the
  comparator, and knows nothing of where a run comes from (a temporary file, a buffer, an
  input operand with `-m`, another merge). `SortedRun` is a lending cursor
  (`current()`/`advance()`) rather than an iterator of owned records, so merging copies no
  line. A run on disk is one self-describing byte stream written by `write_run`/`RunWriter`
  and read by `RunReader` from any `Read`: a version byte (`RUN_VERSION` = 1), then each
  record as a LEB128 length and its bytes. A run is held as a `TmpFile` — open and unnamed
  from its creation, read through that handle — and the runs that wait are bounded by
  `engine::Levels` (see "A run is unnamed from creation" below).
- **Comparator** (`Cmp::from_args`): built from the parsed arguments, the locale
  variables and (for `-R`) the 16-byte salt; it holds nothing from the input, so another
  worker given the same three orders the same way.
- **Test hook** `GVNIX_TEST_SORT_SPILL=1` (stage environment, read through `ctx.env`):
  `pick_store` takes the spill store with a 4 KiB buffer (unless `-S` says more) and spills
  even the last buffer, so tiny inputs go through runs and the merge. The unit test
  `spill_store_matches_in_memory_store` compares both paths; the text and error golden
  suites were run once with the hook added to every case (36 + 29 passed), and the
  randomized GNU comparison was run with it too.

## Other notes

- Every input is checked before anything is read (GNU's `check_inputs`), and nothing is
  written before all input is read, so an error never follows partial output.
- `-o FILE` is opened (not truncated) before reading and truncated just before writing, so
  it may name an input; with `-m` such an input is copied to a run first.
- Temporary files: created `0600` in `-T DIR` (round robin) or the run's temporary
  directory, kept **by name with nothing open**, and unlinked when a merge opens the run
  or when the run is dropped (CONTRACT_REQUEST.md §3, 0.1.7).
- `-m` opens its inputs a batch at a time, the batch no larger than `--batch-size` and no
  larger than the descriptors free now (`run::merge_batch`), so merging more files than
  the descriptor limit works. A merged batch joins the rest as a name, not as an open
  file.
- `-g` emulates x86 `strtold` into an 80-bit `long double` (64-bit significand, round to
  nearest even, denormals, overflow to infinity), so numbers GNU cannot tell apart are equal
  here too and the last-resort comparison decides, as in GNU (`test_g_arbitrary`'s input
  gives GNU's order).
- Messages quote as GNU's `quote()` does: ‘x’ in a UTF-8 locale, 'x' otherwise; `--debug`
  measures widths in characters in UTF-8 locales and in bytes otherwise.

## Open questions for review

- The rows extension and GNU's KEYDEF check: on a **rows** edge `-k size` is a field
  name, so with a later option error (`ls d | sort -k size -t ab`) this round prints
  GNU's `invalid number at field start: … ‘size’` although the key is valid there. The
  alternative is to keep such an error out of the option loop and accept that a text
  run then reports the *later* option first (the measured GNU difference). Which do you
  want for rows?
- The structured key syntax is just `-k NAME` (inheriting the global options). Should
  per-key options on names (`-k size:r`) exist?
- Rows mode drops the producer's side rows; should they pass through (before or after the
  sorted rows)?
