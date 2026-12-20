# `shuf` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/shuf` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/shuf`)

Everything copied is marked in the file it lives in (`// upstream: <path> (<item>), …` or
`// gvnix: …` for fresh code). The rule is 08 §1.1: pure code verbatim, only the I/O
adapted, and a written reason for anything fresh.

What upstream's `shuf` is *not* is a port of GNU's algorithm. It loads the input and
shuffles a `Vec` with `rand` (`src/uu/shuf/src/shuf.rs`), has no `-i` path, and draws
from its own RNG; the one piece of GNU's arithmetic it does carry is
`compat_random_source.rs`, a reverse-engineered `randread` + `randint_genmax`. So most of
what makes `gvnix shuf` answer like the reference is a fresh port of the reference's C
(`src/shuf.c`, `lib/randread.c`, `lib/randint.c`, `lib/randperm.c`), recorded row by row
below, and the reuse is concentrated in the byte consumer, the line split and the argument
surface.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `struct RandomSourceAdapter`, `new`, `generate_at_most`, `choose_from_range` | `src/uu/shuf/src/compat_random_source.rs` | verbatim, except as marked in `src/upstream/randread.rs` | upstream's own port of the reference's byte consumer (`randread.c:232-250` + `randint.c:114-174`) — the only piece of GNU's arithmetic upstream has, so 08 §1.1 approach 2 applies: keep it, adapt the I/O (the bytes come from the core's authorized `ReadHandle` through a `BufRead`) and the error type (the two `uucore` constructors become the reference's two messages, `RandErr`; an applet returns an error, it does not print and exit). Upstream's tail-recursive retry becomes the `while (1)` loop the reference has (`randint.c:120`), because one rejected byte per frame would be one stack frame per random byte |
| upstream's `choose_from_slice`, `shuffle` | `src/uu/shuf/src/compat_random_source.rs` | **not used** | the applet draws through one `Rand` trait (`src/rand.rs`) so that the `--random-source` bytes and `ctx.rng()` feed the same permutation code; the swap order is the reference's (`randperm.c`), not `rand`'s `shuffle` |
| `split_seps` | `src/uu/shuf/src/shuf.rs` | verbatim | pure code with no I/O (approach 1), and its two rules are the reference's: `read_input` (shuf.c:257-290) appends the delimiter if the data does not end with it and then counts separators, so a single trailing separator is not a line of its own and an unterminated last line is one |
| upstream's four `mod test_split_seps` unit tests | `src/uu/shuf/src/shuf.rs` | verbatim, same names | they test the copied function (`src/upstream/split.rs`) |
| `args::command()`, `help_text()`, `version_text()` | `src/uu/shuf/src/shuf.rs` (`uu_app`) | adapted | the surface is the reference's, not uutils': GNU's optstring `-eij:n:o:r` and its `long_opts` (shuf.c:98-110), so `--random-seed` is *not* offered (GNU 9.4 has no such option: `unrecognized option '--random-seed=x'`) and uutils' `-h` is not either (GNU's optstring has no `-h`); operands unbounded so the second one is the reference's `extra operand`, not clap's error. `args.rs:108` carries the marker |
| upstream's argument parsing after `uu_app` (clap `ArgMatches` → options) | `src/uu/shuf/src/shuf.rs` | not used | `args.rs` replays GNU's option loop instead (`getopt_long` + `X_INTEND`-style range grammar, the duplicate-option messages of shuf.c:412-467), because the reference's diagnostics are what G5 pins; see the card §7.2 |
| upstream's `Shuf` struct, `exec`, `read`, `write`, its `random`/`SplitLine` helpers | `src/uu/shuf/src/shuf.rs` | not used | the I/O is the contract's (`StageIo`, `Output`, `TextFormatter`, `StageIo`'s authorized open); reading and printing follow the reference's `read_input`/`write_output` (shuf.c:240-330) |
| upstream's `NonrepeatingIterator` | `src/uu/shuf/src/nonrepeating_iterator.rs` | not used | it is a `HashSet` of what was already drawn. The reference keeps an array, or a `hash` map with a self-swap (`randperm.c:75-113`, `:166-243`); the sequence of draws differs, and with `--random-source` the sequence is the output. `src/randperm.rs` is a port of that C |
| upstream's `random_seed.rs` (`--random-seed`, the seed → `SmallRng` mapping) | `src/uu/shuf/src/random_seed.rs` | not used | `--random-seed` is uutils' own flag. The seed channel here is the core's: `RunCtx::rng()` (api-0.37), seeded by `--seed N`/`GVNIX_SEED` (04 §7). The five upstream tests of it are excluded below |
| `randperm_bound`, `rand_perm`, `sparse_path`, `randperm`, `dense`, `sparse`, `draw` (`src/randperm.rs`) | — | fresh (port of the reference) | lib/randperm.c:30-243 (GNU 9.4): `randperm_new`'s bound, its two paths, the `i`-th draw over `h-i+1`, the swap order, and the sparse path's self-swap. No uutils equivalent (see `randperm.rs`'s header) |
| `prepare`, `read_whole`, `fill_reservoir`, `Lines`, `Source`, `Slots`, `Writer` (`src/run.rs`) | — | fresh (port of the reference) | `src/shuf.c:643-734`: the path decision (whole input vs the reservoir of `-n k`, `:711-726`), `-e`, `-i`, `-r` (`randint_choose` per row), `-o` opened only when the input is readable (`:570-586`), and the reference's messages in the words it uses (`notes` in `NOTES.md`) |
| `text.rs`, `plan.rs`, `actions.rs`, `schema.rs` | — | fresh | the contract's side: mask, `describe`, actions, the text formatter (04 §2, §9) |
| `tests/fixtures/shuf/file_input.txt` | `tests/fixtures/shuf/file_input.txt` | copied verbatim | the fixture the ported `test_file_input` reads |
| `tests/fixtures/shuf/rs.bin`, `rs-8k.bin` | — | fresh (generated) | fixed `--random-source` bytes for the goldens, the matrix's `rs.bin` rows and the unit tests; `rs.bin`'s first 16 bytes are the ones upstream itself records as GNU's (`test_gnu_compat_args_no_repeat`), which is what makes the golden rows comparable to the reference |

## Ported upstream tests

`cargo xtask uutils-tests shuf` counts 77 upstream tests: 72 are ported into
`tests/uutils.rs` under their upstream names (the whole file except the five
`test_seed_*` tests below), 5 are excluded there. `test_gnu_compat_limited_from_stdin`,
which upstream leaves `#[ignore]`d, is ported and runs.

Where the pinned upstream expects something the reference does not do, the port keeps the
*name* and the *shape* of the test and asserts the reference's answer, marked `// gvnix:`
with the measurement. They are these, and each was measured in the reference container
with `cargo xtask gnu-run shuf`:

| Test | upstream expects | the reference (and so gvnix) |
|---|---|---|
| `test_shuf_invalid_input_range_one/two/three` | clap: `error: invalid value '0' for '--input-range <LO-HI>'` | `shuf: invalid input range: ‘0’` (`shuf.c:440`, `quoteef`), exit 1 |
| `test_range_empty_minus_one`, `test_range_repeat_empty_minus_one` | clap: `invalid value '5-3' … start exceeds end`, and exit 1 with no output for `-n1 -ri5-3` | `shuf: invalid input range: ‘5-3’`; `hi - lo + 1` wraps to 18446744073709551614, so the range is refused, not empty (`shuf.c:437-443`). Only `hi = lo - 1` (`-i5-4`, `-i4-3`) is the empty input those tests pin, and `test_range_empty`/`test_empty_range_no_repeat` keep it |
| `test_shuf_multiple_input_ranges` | accepted, because clap overrides the earlier value | `shuf: multiple -i options specified` (`shuf.c:412`), whatever the two ranges are |
| `test_shuf_multiple_outputs` | accepted | `shuf: multiple output files specified` (`shuf.c:421-426`) |
| `test_shuf_two_input_files`, `test_shuf_three_input_files` | clap's `unexpected argument` | `shuf: extra operand ‘file_b’` + the `Try` line (`shuf.c:493-497`) |
| `test_shuf_invalid_input_line_count` | clap's | `shuf: invalid line count: ‘a’` (`shuf.c:471-476`) |
| `test_shuf_echo_and_input_range_not_allowed`, `test_shuf_input_range_and_file_not_allowed` | clap's `argument cannot be used with …` | `cannot combine -e and -i options`, `extra operand ‘file’` (`shuf.c:487-497`) |
| `write_errors_are_reported` | `shuf: write failed: No space left on device` | `shuf: write error: No space left on device` (`shuf.c:631-637`) |
| `test_zero_head_count_file_touch_output_negative` | `shuf: failed to open … for writing: No such file or directory` | `shuf: /invalid/unwritable: No such file or directory` (`shuf.c:570`) |
| `test_head_count_does_not_overflow_args`, `test_head_count_does_not_overflow_range` | exit 2, no output | exit 0 with the one line: `-n 4294967296` is a valid count for `xstrtoumax`, so both print their input |
| `test_range_permute_no_overflow_0_max` | accepted, `-n1` prints one value | refused: `shuf: invalid input range: ‘0-18446744073709551615’`. GNU's own comment on this is in the test's name — the upstream test says `NOTE: This is different from GNU shuf!` |
| `test_gnu_compat_range_repeat` | 18 values, then `shuf: end of random source` | the same 18 values (16 bytes carry 18 draws of the 7 bits a value in `[1,99]` needs), then `shuf: ‘random_bytes.bin’: end of file` — the reference's message names the file (`shuf.c:607` with `quotef`) |
| `test_gnu_compat_limited_from_stdin` | `#[ignore]`d: upstream's own `-n` path from stdin disagrees with its other paths | runs, and pins the reference: `-n 7` over a 7-line input is the same whole permutation as the FILE operand, `7 1 2 5 3 4 6` |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_seed_args_repeat` | asserts uutils' `--random-seed` flag, which GNU 9.4 does not have: the reference answers `shuf: unrecognized option '--random-seed=x'` (measured; also pinned in `tests/golden/errors.yaml`). The behaviour the test is about — a fixed seed gives a fixed sequence — is gvnix's own seed channel (`RunCtx::rng()`, `GVNIX_SEED`) and is pinned by `seeded_runs_are_stable_and_differ_between_seeds` in `src/run.rs` and the `seed:` goldens in `tests/golden/` |
| `test_seed_args_no_repeat` | as above |
| `test_seed_range_repeat` | as above; the `-r` draw sequence over fixed bytes *is* pinned against the reference in `the_draws_of_a_byte_string_are_the_references_permutation` (`src/run.rs`, `-r -n 5` rows) and in the matrix's `-r` rows |
| `test_seed_range_no_repeat` | as above; the same sequence over `--random-source` is pinned by the `DRAWS` table's `-i 1-10` row and by `test_gnu_compat_range_no_repeat` (ported) |
| `test_seed_long_range_no_repeat` | as above; the sparse path (a large `n`, a small `k`) is pinned by the `DRAWS` table's `-n 2` rows over a 10-line input, by `randperm.rs`'s own tests, and by `-i 1-20 -n 5` in the matrix |

## Checked by generation, not by hand

`src/upstream/randread.rs` keeps upstream's note that its reverse-engineering "might not
match up in all edge cases". It was checked against the reference rather than trusted: for
each range size `N` in {3, 4, 6, 8, 11, 101, 256, 257, 1001, 2000000000} (the last one is
past `randperm_bound`, so it takes the sparse path), 200 random 200-byte sources were
drawn and both sides were run over the *same* file in one reference container, twice per
source — `-n 12 -i 1-N` (`randperm`'s draw sequence) and `-r -n 12 -i 1-N`
(`randint_choose`): **4000 pairs, 0 differences** (stdout, stderr and exit code compared).
The script is `/tmp/drawcheck.sh` on this host; the subset that stays in the repository is
the `DRAWS` table in `src/run.rs` (byte strings, not random ones), the
`--random-source=input` rows of `tests/gnu-diff.yaml` and — since api-0.96 gave the matrix a
`files:` key (`NOTES.md`) — its 40 `--random-source=rs.bin` rows, one per `/dev/zero` shape,
and the `rs.bin` goldens.

## Upstream bugs found

None in the copied code — `split_seps` and `RandomSourceAdapter` behave as the reference
does, and the differences above are all in code this applet does not use or in expectations
upstream states for its own surface. The `--random-seed` section and the `#[ignore]` on
`test_gnu_compat_limited_from_stdin` are upstream's own record of the second kind.
