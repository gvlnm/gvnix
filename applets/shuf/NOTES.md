# `shuf` notes

## Known differences from GNU

None. With `--random-source=FILE` the two sides read the same bytes and print the same
bytes: 1140 matrix rows of `tests/gnu-diff.yaml` (10 corpus inputs × every argument
vector × stdin and FILE operand) are byte-identical in stdout, normalized stderr and exit
code. Without it, the permutation comes from the core's seed channel (`RunCtx::rng()`,
seeded by `--seed`/`GVNIX_SEED`) rather than from GNU's `getrandom` state; spec card §7.1
says exact output is comparable only under `--random-source` or a fixed seed, so those runs
are pinned as `skip_gnu` goldens (seeded runs reproducible across runs), never as gnu-diff
rows.

One capability limit, in the reference's own shape: a permutation bigger than
`randperm::PERM_BUDGET` — 128 MiB, which is `MAX_DENSE` = 2^24 elements of the dense array
or `MAX_SPARSE` = 2^22 drawn values of the sparse map — is answered with `xalloc_die`'s own
`memory exhausted` before it is asked for. The reference's limit is the machine's, and it is
higher: on `-i 99-90229499` (90,229,401 values) it prints all of them in 707 MB and 7 s,
where this port stops. No case in the matrix, the goldens or the benches is anywhere near
the bound (the largest range a case names is `1-1000`, and `shuf-err-memory-exhausted` is
the far-above case both sides answer the same way), and the numbers behind the bound are
below.

## Deliberate deviations (approved by Claude)

None.

## The reference's paths, and what pins each

`run.rs` follows `shuf.c:368-603` in order and names the reference's line at every branch.
What the job asked for — the same draws in the same order — is pinned at three levels: the
draw table (a fixed byte string → GNU's answer for that shape), the argument matrix (every
argument vector × every corpus input, with the case's own bytes as the source), and the
port of the byte consumer (checked by generation).

| The reference's path | Where it is ported | How a test pins it |
|---|---|---|
| `read_input` (`shuf.c:257-290`): read the whole input, add the missing terminator, count separators, `line[]` | `upstream/split.rs` (`split_seps`, upstream's verbatim copy — the cut an input over 4 GiB keeps) + `line_offsets`, `Line` and `Lines::spans` in `run.rs`, the same cut as offsets, which is what the array path indexes | `the_offsets_are_the_references_cut` (`line_offsets` held to `split_seps`, both terminators, the one-byte shapes included), `an_unterminated_last_line_is_a_line` (the terminator is added to the line, not the stream), `split_seps`' four upstream unit tests, and every whole-permutation row of `DRAWS` and of the matrix (the `empty`, `one-line`, `no-trailing-nl`, `crlf`, `nul-bytes` corpus items are all in the matrix) |
| The path decision: `-n 0` reads nothing (`shuf.c:500-504`); `-e` (`:505-514`); `-i` (`:515-518`); otherwise read whole unless `-n k` on an input larger than `RESERVOIR_MIN_INPUT` = 8 MiB or of unknown size (`:526-536`) | `prepare` + `Kind` in `run.rs` | `head_count_zero_reads_nothing`, `the_input_kind_follows_the_arguments` (a FILE ≤ 8 MiB with `-n` is the array; above it, or a pipe, is the reservoir), `shuf-reservoir-pipe` and `shuf-bounded-mem` in `tests/golden/pipeline.yaml` |
| `permute_input` → `randperm`: for `i` in `0..n`, draw `j` in `[i, n-1]`, swap | `randperm.rs` (`randperm`, `dense`, `draw`) | `the_dense_path_draws_n_minus_i_and_swaps` (a scripted `Rand` records which ranges were asked for and in what order), and the whole-permutation rows of `DRAWS`: `zeros` at 1, 2, 3 and 10 lines (the identity, which is what an all-zero source must produce), and 10 lines under `asc` (`1 2 4 3 5 8 7 6 9 10`), `hi` (the source ends) and `mix` (`10 2 8 7 3 9 6 5 1 4`, the same answer as upstream's `test_gnu_compat_from_*` for the same bytes) — stdin and FILE operand, `-z` included |
| `read_input_reservoir_sampling` (`shuf.c:176-235`): fill `k` slots, then for each further line draw `j` in `[0, i]` and replace slot `j` if `j < k` | `fill_reservoir` in `run.rs` | `a_permutation_of_the_input`, and the `-n 1`/`-n 2` stdin rows of `DRAWS`: `zeros` answers `j = 0` every time, so slot 0 ends as the *last* line — the answer `10\n2\n` on a pipe is distinguishable from the array path's `1\n2\n` for the same `-n 2` on a FILE, which the row pair next to it pins |
| The sparse path of `randperm_new` (`lib/randperm.c:30-61`, `:166-243`): `k` small against `n` → a `hash` map, drawn index defaults to `i`, and a drawn value that is already in the map is *not* swapped (the self-swap that makes a repeated index possible) | `randperm.rs` (`randperm_bound`, `sparse_path`, `sparse`) | `the_bound_is_the_bit_width_times_the_swaps_in_bytes` (the `MIN (4096, …)` bound), `a_dense_range_above_the_budget_is_refused_before_allocating`, `a_sparse_draw_above_the_budget_is_refused_before_drawing`, `the_sparse_path_swaps_index_entries`, `a_sparse_self_swap_repeats_an_index`, `dropping_the_dead_map_entry_changes_nothing` (a verbatim `sparse_swap` as the oracle: the map's content is not observable, the values are), and the `-i 1-1000 -n 40` rows of `DRAWS`; `-i 1-20 -n 5` in the matrix |
| `input_from_range` (`shuf.c:515-518`, `write_ints`): the numbers `LO`..`HI` become the lines; `n_values = HI - LO + 1` in wrapping `size_t` | `Kind::Range` + `LoHi`/`Slots::number` in `run.rs`, `args::parse_range` | `the_empty_and_single_value_ranges` (`-i 5-4` is empty and exits 0; `-i 0-0` is one value drawn without a byte), the `-i 18446744073709551615-…` matrix rows, and every `-i` row of `DRAWS` |
| `input_from_argv` (`shuf.c:505-514`): each `-e` operand is one line | `Kind::Args` | `echo_arguments_are_lines`, the `-e` rows of `DRAWS` (`-e a b c` under `zeros` and under `hi`, `-e 1..7` under `mix` — which answers what upstream records for the same bytes — and `-e a b c` under `-r -n 5` for `zeros` and `asc`), the `-e` matrix rows, upstream's `test_echo*` |
| `repeat` (`shuf.c:596-612`): draw one line per output row with `randint_choose` | `run.rs`'s repeat branch, `Slots::index` | `repeat_draws_the_count`, `repeat_with_no_input_names_it` (`no lines to repeat`, in the reference's words), `a_repeat_written_to_a_file_holds_the_count` (the same count reaching an `-o` file, which `fuzz_args` declines to run: §2 of `CONTRACT_REQUEST.md`), the `-r -n 5` rows of `DRAWS` over all four byte strings, the `-r` matrix rows (with `-n`, or with a source that ends the run), upstream's `test_gnu_compat_range_repeat` (18 values out of 16 bytes, then the reference's message naming the file) |
| `randread` + `randint_genmax` (`lib/randread.c:232-250`, `lib/randint.c:114-174`): how many bytes a draw takes, and the rejection rule | `upstream/randread.rs` (upstream's `RandomSourceAdapter`, verbatim but for the I/O and the messages) | the byte strings themselves: `zeros` (every draw takes its first value), `asc` (a draw takes the *bits* it needs, not a whole byte — a whole-byte consumption gives a different order), `hi` (nothing is acceptable → the run ends at the end of the source), `mix`; plus `a_random_source_file_is_the_reference_bytes`, `a_short_random_source_ends_the_run`, `the_random_source_is_opened_only_when_bytes_are_needed`, and the generated comparison recorded in `UPSTREAM.md` ("Checked by generation"): 4000 pairs over the same random 200-byte source, 0 differences |
| `-o` is opened only after the input was read, and after the permutation was asked for (`shuf.c:569-570`) | `run.rs`'s order: `prepare`, the draw, then the output port | upstream's `test_output_not_truncated_when_input_missing` and `test_output_not_truncated_when_random_source_missing` (ported), `output_file`, `the_output_file_holds_what_the_port_would_print`, `shuf-err-missing-outfile`; a refused permutation creates no file on either side, measured, and `-n 0 -o f` leaves an empty one on both |
| the option loop and its diagnostics (`shuf.c:394-497`, `getopt_long`, `xstrtoumax`, the duplicate-option and conflict messages) | `args.rs` (`scan`, `apply`, `xstrtoumax`, `parse_range`) | `tests/golden/errors.yaml` (44 cases, one per message, the order in both directions), and the ported upstream tests whose `// gvnix:` marks record the measurement (see `UPSTREAM.md`'s table) |

## In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

`src/lib.rs:50` sets `const OPTIONS_IN_ORDER: bool = true;`, because the reference checks its
option values *inside* the getopt loop (`shuf.c:401-482`) and its operand and conflict checks
only *after* it (`shuf.c:484-497`). `args::scan` replays the option table over the
arguments, and `args::parse` puts each check where `shuf.c` has it.

| Where | What the reference checks (`src/shuf.c`) | How the port answers, and which case pins it |
|---|---|---|
| in the loop, `error (EXIT_FAILURE, …)` | `multiple -i options specified` (`:411-412`); `invalid input range: ‘…’`, with `EOVERFLOW` when a value does not fit (`:439-441`, the `n_lines` arithmetic of `:437` included); `invalid line count: ‘…’` (`:452-454`); `multiple output files specified` (`:458-460`); `multiple random sources specified` (`:464-466`) | one line, no `Try` line, exit 1, and nothing is opened or read — so not a `UsageError`: `args::Stop::Refused(msg)` → `ShufArgs::error`, which `run.rs` emits as an error record. `shuf-err-bad-count*`, `shuf-err-bad-range*`, `shuf-err-reversed-range`, upstream's `test_shuf_multiple_input_ranges` and `test_shuf_multiple_outputs`, and `shuf-err-value-before-option` / `shuf-err-range-before-option` / `shuf-err-outfile-before-option` / `shuf-err-random-source-before-option` for the order |
| in the loop, glibc's own diagnostics | `default: usage (EXIT_FAILURE)` (`:480-481`) and getopt itself: an unknown short or long option, an option missing its value, an ambiguous abbreviation | the core's `OptTable` (`crates/gvnix-applet-api/src/getopt.rs`) answers with the glibc line plus `Try 'shuf --help' for more information.` and exit 1 (`UsageError::fatal`). `shuf-err-usage`, `shuf-err-missing-count`, `shuf-err-missing-count-long`, `shuf-err-missing-outfile`, `shuf-err-missing-random-source`, `shuf-err-ambiguous` |
| in the loop, an exit | `case_GETOPT_HELP_CHAR` / `case_GETOPT_VERSION_CHAR` (`:478-479`) | `ShufArgs::display` (`args::Display`): printed, exit 0, and option processing stops there — it wins over anything after it and loses to anything the loop already refused. `shuf-help-before-value`, `shuf-err-value-before-help` |
| after the loop, `error (0, 0, …); usage (EXIT_FAILURE)` | `cannot combine -e and -i options` (`:488-492`); `extra operand ‘…’` (`:493-497` — with `-i` any operand is extra, otherwise a second one) | a `UsageError`: the message, then the `Try` line, exit 1 (`args::parse`, `if !c.options_cut`). `shuf-err-e-and-i`, `shuf-err-i-with-operand`, upstream's `test_shuf_echo_and_input_range_not_allowed`, `test_shuf_input_range_and_file_not_allowed`, `test_shuf_two_input_files`, `test_shuf_three_input_files` |
| the cut | when the core's own table check fails at argument *k*, `parse` is called again with `ctx.options_cut` set (`crates/gvnix-applet-api/src/registry.rs:308-368`) | the arguments before *k* are still replayed, so an in-loop value error before *k* is reported (`Stop::Refused(msg) if c.options_cut => Err(UsageError::fatal(msg, 1))`, `args.rs:663`); the post-loop checks are skipped, so glibc's error answers instead of the `-e`/`-i` conflict. `shuf-err-option-before-value`, `shuf-err-option-before-combination` |

## Measured facts worth keeping

* `--random-source=/dev/stdin` with a FILE operand present draws from **the operand**, not
  from the stage input: the reference `freopen`s the operand onto `stdin`
  (`shuf.c:518-522`, "If an input file is specified, re-open it as stdin"), so `/dev/stdin`
  then names the operand. Measured in the reference container — it answers like
  `--random-source=input` and not like the stage's bytes — which is why the matrix uses
  `--random-source=input` for the FILE rows and never `/dev/stdin`: the latter would make the
  stdin half of those rows a second copy of the FILE half.
* What the matrix harness puts in a case directory: the corpus item as `input`, plus
  whatever the file's own top-level `files:` map names — `xtask/src/diff.rs`'s
  `Matrix::files`, api-0.96, the answer to `CONTRACT_REQUEST.md` §1. `shuf` names
  `tests/fixtures/shuf/rs.bin` under `rs.bin`, so it is there on both sides of every case
  and a row can name a fixture of its own; `input` is reserved (a `files:` key of that name
  is refused, the corpus item already uses it). Nothing else of the repository reaches the
  reference container: `exec::run_container` mounts the case root alone, plus the `gvnix`
  binary for the gvnix side. Before api-0.96 the choice of a shared random source was
  therefore `/dev/zero`, `/dev/null`, an unopenable path, or the case's own `input`.
* A `{ file: … }` path resolves **relative to the file that names it**, which is one rule
  and two directories: a golden (`tests/golden/text.yaml`) names
  `../fixtures/shuf/rs.bin`, the matrix (`tests/gnu-diff.yaml`) names `fixtures/shuf/rs.bin`,
  and both are `applets/shuf/tests/fixtures/shuf/rs.bin`. The `../` form in a matrix file
  fails the whole run rather than skipping rows (`xtask: reading
  …/applets/shuf/tests/../fixtures/shuf/rs.bin: No such file or directory`, checked with the
  path broken on purpose) — `CONTRACT_REQUEST.md` §1 asked for the `../` spelling because it
  described the key from the goldens' side.
* Every `gnu-diff` row must carry `--random-source`. Without it the two sides draw from
  their own sources and the row can match only by chance — that was the failure at
  `ae27744` (57 of 272 rows differed).
* `-i 5-4` (and `-i 4-3`) is an *empty input*, exit 0: `hi - lo + 1` wraps to 0, and that
  is exactly what `lo <= hi` means in the reference (`shuf.c:437-443`). `-i 5-3` and
  `-i 9-5` are not: their count wraps to a huge non-zero value, which `shuf.c:439` refuses.
* `-n` takes no suffixes (`xstrtoumax` with an empty suffix set), so `-n 1K` is
  `invalid line count: ‘1K’` — answered inside the option loop, before an unknown option
  that follows it.
* `-e` with no arguments and `-i 5-4` both produce a valid empty input, so `shuf -e` and
  `shuf -i 5-4` exit 0 printing nothing, while `shuf -r` with either is `no lines to
  repeat` — and with exactly one line available `-r` without `-n` prints forever, so no
  matrix row has that shape (the card §9 endless rule): it is pinned by
  `shuf-early-close-endless` and `shuf-cancel` in `pipeline.yaml` instead.
* `target/debug/gvnix` does not link applets; `cargo xtask gvnix-run shuf …` and
  `target/debug/gvnix-dev` do. Comparing against the reference by hand needs the latter.
* Two caps on what a fuzzed stage may write, both set by `xtask/src/tools.rs` and applied
  by the in-process runner. **Stdout**: 1 MiB (`GVNIX_TEST_MAX_OUTPUT_BYTES`, :268), a sink
  that answers `BrokenPipe` past the limit like a downstream that stopped reading
  (`testing::Shared`, `crates/gvnix-applet-api/src/testing.rs:25-47`, `output_cap` :350).
  **A file the stage opens through `ctx.fs()`**: 16 MiB (`GVNIX_TEST_MAX_FILE_BYTES`, :271,
  api-0.96), which `sandboxed`/`file_cap` (testing.rs:370-395) put on the process with
  `gvnix_sys::limit_file_size` — soft `RLIMIT_FSIZE`, `SIGXFSZ` ignored, so a past-the-cap
  write is `EFBIG` rather than a signal. Before api-0.96 only the first existed, and
  through this very target with the runner's environment `-r -n 5551555555555 -e a -o out`
  filled **245 MB** of the scratch tree in the 5 s one input may take and libFuzzer called
  it a timeout. With `-r` the length of the output is an argument (`shuf.c:596-612`: the
  repeat loop runs until the count is spent), so it is the harness that cannot watch the
  shape, not the applet that cannot stop it. Re-measured
  2026-11-29 with the cap, same target, same input, same environment: **10 runs in 5 s**
  (≈0.5 s a run, `slowest_unit_time_sec: 0`, `peak_rss 56 MB`, exit 0, no findings, the
  scratch tree holding three 16 MiB files — the input's `out` and two mutations of it,
  `mut` and `mur`, which is what bounds the tree: the names come from the vector, and each
  run truncates its own). The same shape at a 1 MiB cap takes **31 ms**.
  What shuf answers is its ordinary write error, `shuf: write error: File too large`
  (`write_error`, `closeout.c:116-129`, whose message carries no file name even here):
  pinned by `a_write_past_the_test_file_cap_is_the_ordinary_write_error`, which runs in a
  child because an rlimit cannot be undone. `fuzz_args`'s only skip is `unbounded()` again;
  `a_repeat_written_to_a_file_holds_the_count` still pins the uncapped shape's count.
* A permutation the port refuses leaves **no output file behind**, which is what the
  reference does (measured with the host's GNU 9.4, the version the container runs):
  `shuf -i 1-999999999999 -o f` answers `shuf: memory exhausted`, exit 1, and creates
  nothing — 0.001 s there, 0.003 s here. That holds here because the permutation is asked
  for before the name is opened (`run.rs:100-111`, then `:125`). A file *is* left by
  `-n 0 -o f`, empty, exit 0, on both sides: nothing is an error about not writing.
* What a whole permutation costs is the **walk over the line index**, not the reads and not
  the draws. G10's `shuf-1` (`--random-source=random-1mib-x100 numbers-1e6`) answered x1.64
  and, an hour later on the same machine, x1.95 wall against a 1.5 limit. The same million
  draws with `-i 1-1000000` — no lines held, only numbers formatted — run at 0.03 s against
  the reference's 0.04 s; the same million lines with `--random-source=/dev/zero`, which
  draws zeros so every swap is a self-swap and the order stays the input's, run at 0.04 s
  against its 0.03 s (best of 11, two CPUs, a loaded host: the shape of the difference, not
  its size). The array being walked was `read_input`' `line[]` as a `Vec<&[u8]>`: 16 bytes
  a line where the reference's `char *[]` is 8, and built twice — `prepare` called
  `split_seps` to count the lines and `run` called it again to write them. `line_offsets`
  cuts once into 8-byte offsets, `Lines::spans` indexes those, and an input over 4 GiB
  (`offsets_fit`) keeps the reference's cut because an offset would not fit. The same bench
  then answers x1.17 wall and 27,904 KiB to the reference's 23,808 (a second run of the same
  bench, recorded in `GATES.md`: x1.31 — the ratio is not a stable number on this host, the
  fact is that it sits under 1.5 where it sat over it twice before). A later change that
  re-inflates that array, or splits the buffer more than once, shows up there first.
* The cost of a permutation, both sides, measured here (release build, a loaded host,
  output stopped at 1 MiB as the fuzz harness stops it) — the numbers behind
  `randperm::PERM_BUDGET`, and behind `MAX_DENSE`/`MAX_SPARSE` being inside it:
  | the run | gvnix | the reference |
  |---|---|---|
  | `-i 1-16777216` (whole, `n = MAX_DENSE`) | 138 MB, 1.1 s | 130 MB, 1.6 s |
  | `-i 1-90229401` (whole: the 90,229,401 values the G9 finding asks for) | 715 MB, 3 s (measured before the bound) | 707 MB, 7 s |
  | `-i 1-4000000000 -n 4194304` (sparse, `h = MAX_SPARSE`) | 178 MB, 0.9 s | 514 MB, 3.7 s |
  | `-i 1-4000000000 -n 10000000` | 486 MB, 3.7 s (map not reserved) | 1.25 GB, 6.4 s |
  G9 gives one input 5 s and one allocation 256 MiB (`-timeout=5 -malloc_limit_mb=256`,
  `-rss_limit_mb=1024`: docs/05 §G9), and runs its targets in parallel, so the bound is
  half that allocation and about a second of work. The row that made CI red at
  `541d0697` was the second: `shuf -i99-90229499`, a 13-byte argument asking for 90M
  lines, `timeout-864f3902938f7977d1cd899934dee75350f4761d`. A *count* asks for the same
  kind of work through the map, which is why `MAX_SPARSE` exists next to `MAX_DENSE`. The
  reference's own answer above the bound is what `run` gives: `memory exhausted`, exit 1,
  no path (`shuf-err-memory-exhausted`), and no draw.
* A unit test must not ask for a bare `/name` when what it needs is *nothing there*. At
  `921992b2` CI's G3 failed at
  `the_random_source_is_opened_only_when_bytes_are_needed`, line 852 — the first assertion
  that reads from the source; the two before it, which never do, passed. That is the
  signature of `/nonexistent` existing there and being empty: with such a source `-r -e`
  answers `shuf: no lines to repeat` and `-e a` answers `a` (measured here, both sides).
  Nothing in this repository creates it — a matrix row's `/no-such` is read the same by both
  sides, and the goldens' `nope.txt` is a file of the case's own directory — so it belongs
  to another tenant of that host. The test asks for `/nonexistent-gvnix-shuf/no-such` now:
  no component of that name can be left behind, and the string the test records is the
  reference's answer for it (`cargo xtask gnu-run shuf -- -e a
  --random-source=/nonexistent-gvnix-shuf/no-such`).

## Open questions for review

* `CONTRACT_REQUEST.md` §1 and §2 are both answered (`api-0.96`) and used here — §1's rows, §2's
  removed skip — so neither is open any more. Three things their answers leave over, for the
  next round of this applet or of the harness:
  - The matrix doubled its vectors, and the twins do not all pull equal weight. Counted over a
    whole pair — both sources × the ten corpus items × stdin and operand, twenty runs, outputs,
    stderr, exit status and the *contents* of any file an `-o` wrote — **16 of the 40 pairs
    answer the same every time** (`-n 0`, `--head-count=0`, `-e` with no words, the `-i` ranges
    the grammar refuses or that hold one value, `-o a.txt -o b.txt`: rows whose run never opens
    the source, plus `-e`/`--echo` of two words, where the two draws agree); **2 differ every
    time** (`-e a b c`, `-r -n 20 -e a b`); **9 differ on sixteen of their twenty runs** (the
    plain permute rows — they agree only on the four runs whose input is empty or one line); **5
    differ only in their stdin half** (the `-i` rows, twenty values and nine, which the
    operand variant refuses as an extra operand — that is where the operand of an `-i` run is
    pinned); **8 differ on two runs out of twenty** (the `-z` rows, where only an item carrying
    NULs has anything to separate, and the two `-o` rows naming something unopenable). Measured
    at this tip with the built binary, not inferred. All 40 stay, because "does this shape read
    the source, and what does it print when it does not?" is exactly what the pair pins. If G5's
    cost ever needs trimming (1140 → 1940 cases; CI's fast stage is 145 s at this tip, gnu-diff
    the bulk of it), the 16 always-agree pairs are where to look, and the trimming should be
    argued row by row rather than by count.
  - `fuzz_args` may now *reach* an astronomical repeat into a file, but reaching one is up to
    mutation: the shape measured here (`-r -n 5551555555555 -e a -o out`) was fed by hand to the
    built target. `cargo xtask fuzz` keeps its corpus in `$UBOX_FUZZ_CORPUS/<applet>/<target>`
    (default `~/.cache/ubox-fuzz`), outside the repository, so an applet has nowhere committed to
    seed a target. Worth a decision (owner or core): whether a committed seed corpus per target
    is a thing, so that a shape this expensive to rediscover is in G9's first second instead of
    eventually.
  - The cap is an rlimit, so it and `a_write_past_the_test_file_cap_is_the_ordinary_write_error`
    are unix-only (`gvnix_sys::limit_file_size` does nothing elsewhere, which is right for
    production: 04 §11). On the Windows/macOS targets of G1 the past-the-cap write is therefore
    pinned only by the ordinary write-error paths. Say so if that is not the accepted price.
