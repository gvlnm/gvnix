# `du` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/du` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/du`)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| Option ids (`mod options`) | `src/uu/du/src/du.rs:65-81` | verbatim → `src/upstream/options.rs` | Pure constants. `VERBOSE` dropped and `HELP`/`VERSION` added: see the two rows below. |
| `uu_app()` → `args::command()` | `du.rs:1329-1584` | adapted (approach 3) | Same ids, short/long names and help text. Two removals: upstream's `-A` (alias of `--apparent-size`) and `-v/--verbose` — GNU 9.4 has neither (`du -v` → `invalid option -- 'v'`, `du -A` → `invalid option -- 'A'`, measured), and 08 §2 says an option we do not implement must be refused, not invented. Option *order* follows GNU's `long_options` (`du.c:215-241`), because the core prints glibc's ambiguity list in that order (the `du-err-ambiguous` case). |
| `safe_du` / `du_regular` (the walk) | `du.rs:353-805` | fresh → `src/run.rs` | Upstream recurses per directory and returns a `Vec` of results, then prints; the card requires streaming rows with `Flow::Stop` and GNU's exact behaviour: the post-order print *during* the walk (`du.c:614-656`), the per-level `ent`/`sub` accumulators that `-S` subtracts, the `(dev,inode)` table filled only when an entry could repeat (`du.c:527-535`, `1043`, `1048`), `FTS_TIGHT_CYCLE_CHECK` and its warning, `-x`, and the `FTS_DNR`/`FTS_ERR` diagnostics. Re-implemented from `src/du.c` and `lib/fts.c` (9.4, unpacked under `target/scratch` while working — the same pair `lib/xfts.c` is generated from): the walk keeps one `DirHandle` per level as `fts` keeps one `FTSENT` chain, and the citations in `run.rs` are to those two files line by line. |
| `Stat`, `get_file_info`, `get_blocks` | `du.rs:121-300` | fresh | They read `std::fs::Metadata` per platform; the core's `FileMeta` already carries `st_blocks`, `nlink`, `dev`/`ino` and `btime` (04 §6, api-0.23/api-0.65), and `run()` must stat through `ctx.fs()` for authorization. |
| `read_block_size` | `du.rs:305-337` | fresh → `src/numbers.rs`, `args::humblock` | Upstream uses `uucore::parse_size`, which reads base 10 only. `-B` goes through gnulib `xstrtoumax (…, 0, …)`: base 0 means `010` is 8, `0x10` is 16 and `0b10100` is 20 (xstrtol.c:76-110), a bad suffix keeps the value, and a zero block size is reported as `invalid -B argument` whatever the suffix said (human.c:439-456). All three are covered by the ported `test_du_binary_block_size`, `test_du_invalid_size` and `test_du_blocksize_zero_do_not_panic`. |
| `parse_size_format` / `SizeFormat` | `du.rs:1000-1055` | fresh → `args::{BlockFormat, Human}` | Upstream's model is "which size flag came last" plus its own diagnostic snippets; GNU keeps `human_output_opts` bits and `output_block_size` (human.h:38-70), which is what `-B K` printing `48K` and `--inodes` resetting the block size to 1 depend on. |
| `parse_threshold`, `Threshold::should_exclude` | `du.rs:1585-1610` | fresh → `args::threshold`, `run::keeps` | `uucore::parse_size` again (base 10, and it accepts `-t '  -1K'`, which upstream then rejects); GNU uses `xstrtoimax (…, "kKmMGTPEZYRQ0")` — a different suffix list from `-B`'s (`-t 1g` is refused while `-B 1g` is read, measured) — and rejects `-0` itself (`du.c:841-851`). |
| `build_exclude_patterns` | `du.rs:817-845` | fresh → `src/exclude.rs` | Upstream compiles the patterns with the `glob` crate, which the card's §11 does not allow as a dependency and which does not do what GNU does: `glob`'s `*` never crosses `/` (so `--exclude='*.log'` misses `d/sub/x.log` in one step) and it rejects a pattern with an unterminated `[` (GNU accepts it and matches nothing). `exclude.rs` follows `lib/exclude.c:139-166`, `353-372`, `404-478`, `493-560` and `lib/fnmatch_loop.c`. |
| `read_files_from` | `du.rs:948-1000` | fresh (core helper) | Upstream reads the whole `--files0-from` list into a `Vec<PathBuf>`; the card says `bounded_memory: true`, so `run.rs` streams it through the core's `gnu::Files0From` and reports the same `F:N: invalid zero-length file name` positions (`du.c:1055-1096`). |
| `parse_time_style` | `du.rs:1281-1320` | fresh → `args::resolve_time_style` | GNU's `--time=WORD`/`--time-style=STYLE` are `argmatch`s (`du.c:348-371`, `884-899`): unambiguous prefixes are accepted, an empty value is *ambiguous*, `TIME_STYLE` in the environment is read, with the `posix-` prefix, the newline cut and the `locale` fallback. |
| `parse_depth` | `du.rs:1320-1329` | fresh → `args` (`MAX_DEPTH` step) | `xstrtoimax (…, "")`: no suffixes, base 0, and the `-s`/`-d` pair produces GNU's two different messages (`du.c:810-830`). |
| `StatPrinter::{choose_size, convert_size, print_stat}` | `du.rs:850-948` | fresh → `src/text.rs`, `src/numbers.rs` | The row is GNU's: `print_only_size`/`print_size` (`du.c:417-450`) with `human_readable` (human.c:155-385), including `Infinity` for `UINTMAX_MAX`, the ceiling rounding of `-h`/`-B`, and the suffix a `-B K`/`-B KiB` block size prints. The formatting itself is the core's `human_size`, the one `ls -lh` and `df` use. |
| `uumain` (the option loop) | `du.rs:1056-1280` | adapted in shape → `args::parse` + `Step` | Upstream asks clap for the final value of each flag. GNU's `getopt_long` loop applies the flags in command-line order and *prints while it reads* — `-X` files are read between the options, its errors and the `-d`/`-t` ones interleave, and `if (!ok) usage (EXIT_FAILURE)` comes at the end (`du.c:755-912`). `parse()` replays that loop and hands the ordered side effects to `run()` as `Step`s. |
| `format_error_message` | `du.rs:1611-1633` | fresh → `args::size_msg` | xstrtol-error.c:62-73 names the option **as it was written** (`-B` for `-B x`, `--block-size` for `--block-size=x`) and quotes the value with plain `'`; upstream always says the long name. |
| upstream tests | `tests/by-util/test_du.rs` | ported, 109 of 120 | See `tests/uutils.rs`. The port keeps upstream's Linux branch (the gates run on Linux; G1 only compiles the other targets) and, where upstream's expectation differs from GNU 9.4, GNU's — each marked `// gvnix:`. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_du_exclude_invalid_syntax` | Expects `du: Invalid exclude syntax` for `--exclude='a[ze'` — the `glob` crate's compile error. GNU 9.4 accepts the pattern, matches nothing, and prints the tree (measured: `du --exclude='a[ze' d` exits 0). The GNU behaviour is covered by `exclude::tests::literal_and_glob_patterns` and the `du-exclude-*` golden cases. |
| `test_du_threshold_error_handling` | Expects clap's `a value is required for '--threshold <SIZE>' but none was supplied` plus `For more information, try '--help'.`. GNU writes `du: option '--threshold' requires an argument` and the `Try 'du --help' …` line (`errors.yaml`, `du-err-missing-arg`, recorded from GNU). |
| `test_du_threshold_no_suggested_values` | Asserts that upstream's clap error does not list `[possible values: …]`. There is no clap error in this path: `--threshold` with no value is the core's glibc-style message (the case above). Nothing about our behaviour can be checked by it. |
| `test_du_repeated_apparent_size` | Uses `-A` (`du -s -A -A`), which is uutils' alias for `--apparent-size`; GNU 9.4 has no `-A` (`du -A` → `invalid option -- 'A'`, measured). The repeated-flag behaviour it covers (`--apparent-size` twice) is ported as `test_du_repeated_b`/`test_du_repeated_a`, and the `-A` refusal is a matrix row. |
| `test_du_repeated_v` | Uses `-v`, uutils' `--verbose`. GNU 9.4 has no `-v` for `du` (`du -v` → `invalid option -- 'v'`, measured), so `args.rs` does not declare it (recorded in the table above). |
| `test_du_h_locale_decimal_separator` | Expects `8,4K` under `LC_ALL=fr_FR.UTF-8`. No locale but C/C.utf8 is installed on the reference host or in the reference image (`locale -a`), and 06 §2 fixes `LC_ALL=C.UTF-8` for every test; gvnix formats sizes with the C rules (the `Human::group` bit is set by `-B "'1000` but there is no locale data to consult). The C half of the test duplicates `test_du_h_precision`, which is ported. |
| `test_snippet_points_at_the_unknown_unit_of_block_size` | Upstream's `feat_diagnostics` snippet rendering (a `╭─[` caret block, `terminal_sim_stderr`, `stderr_as_displayed`). gvnix writes GNU's single-line diagnostic (08 §2: match GNU); the same input's message is in `errors.yaml` and in the ported `test_plain_message_when_stderr_is_a_pipe`. |
| `test_snippet_points_inside_an_attached_block_size` | Same: it asserts a caret column (`caret_column()`) in the snippet. No snippet exists here. |
| `test_snippet_underlines_a_zero_block_size` | Same. Its message half — `invalid --block-size argument '0'` — is ported as `test_du_blocksize_zero_do_not_panic` and `du-err-block-size-zero`. |
| `test_snippet_underlines_the_sign_of_a_rejected_threshold` | Same. The message itself is ported in `test_du_invalid_threshold` / `test_du_threshold_with_leading_whitespace`. |
| `test_snippet_skips_the_sign_of_a_threshold_with_an_unknown_unit` | Same. |

## Upstream bugs found

Differences between the pinned upstream and GNU coreutils 9.4, each measured in the reference
container; the port keeps GNU's answer and marks the line `// gvnix:`.

| Where | Upstream | GNU 9.4 |
|---|---|---|
| `--threshold=  -1K` (`test_du_threshold_with_leading_whitespace`) | `invalid --threshold argument '  -1K'`, exit 1 | accepted: `strtoumax` skips the leading blanks, so it is a threshold of `-1024` |
| `-B0b`, `-B0B`, `-B0`, `-B00` (`test_du_binary_edge_cases`, `test_du_blocksize_zero_do_not_panic`) | `invalid --block-size argument '…'` | `invalid -B argument '…'` — xstrtol-error.c names the option as it was written |
| `-B 1fb` (`test_plain_message_when_stderr_is_a_pipe`) | `invalid suffix in --block-size argument '1fb'` | `invalid suffix in -B argument '1fb'` |
| `--exclude-from=missing` (`test_du_exclude_from_nonexistent_file`) | `du: No such file or directory` | `du: missing: No such file or directory` + `Try 'du --help' …` (`du.c:870`) |
| `--time=birth` (`test_du_time`) | accepted where the file system has a birth time | `invalid argument 'birth' for '--time'`; the words are atime/access/use/ctime/status (`du.c:348-352`) |
| `--time-style=` / `TIME_STYLE=posix-` (`test_du_time_style_empty`) | `invalid argument '' for 'time style'` | `ambiguous argument '' for 'time style'` with the list (`argmatch`) |
| `--files0-from=-` with a `-` name (`test_du_files0_from_stdin_with_stdin_as_input`) | `when reading file names from standard input, no file name of '-' allowed` | `… from stdin, …` (`du.c:1000-1002`) |
| `du -a -s` (`test_all_summarize`) | clap's "cannot be used with" pair message | `cannot both summarize and show all entries` + `Try 'du --help' …` (`du.c:918-920`) |
| `--exclude='a[ze'` (`test_du_exclude_invalid_syntax`) | `Invalid exclude syntax`, exit 1 | accepted; matches nothing (`lib/fnmatch.c`) |
| flags `-A`, `-v` | accepted | `invalid option` — they are not GNU options |
