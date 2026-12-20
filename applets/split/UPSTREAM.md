# `split` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/split` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/split`)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain`, `split` (the strategy dispatcher) | `split.rs:34,1376` | fresh (GNU-port) | `applets/split/src/run.rs::run` follows the reference's `main`/`split()` dispatch (`split.c:1895`, `1576-1669`). Upstream's is a clap rewrite and does not reproduce the reference's obsolete `-N` handling, its buffer spooling, or its refusal of `--io-blksize`; nothing transfers. |
| `handle_obsolete`, `filter_args`, `should_extract_obs_lines`, `handle_preceding_options`, `Settings::from` | `split.rs:75-380` | fresh (GNU-port) | `args.rs` follows `decode_obs_lines_option` and the option loop in `main` (`split.c:1699-1876`). Measured difference that decides this: GNU 9.4 answers `-2fb` with `split: invalid option -- 'f'` and `-t` with `option requires an argument -- 't'`, which upstream's parser does not. |
| `SettingsError` and its messages | `split.rs:251-296` | adapted | upstream's wording is kept for the cases GNU has no wording for (`invalid number of chunks: …`, `multi-character separator …`, `invalid suffix …`), but rendered with the core's locale-style quoting (`gvnix-formats::quote_name`) because GNU 9.4 quotes every value that way — measured against `LC_ALL=C.UTF-8 /usr/bin/split`, and pinned by the `-l 0`, `-b x`, `-n x`, `-a x`, `-t ab` rows of `tests/gnu-diff.yaml`. The `invalid IO block size` variants are not ported: the flag is not GNU 9.4's. |
| `LinesWithSep`, `lines_with_sep` | `split.rs:1271-1305` | fresh | `Lines`/`Chunks` in `run.rs` are the reference's reader (`safe_read`, `fill_input_buffer`, `split.c:338-430`), including the "a separator inside a huge line is not lost" rule that upstream's `LinesWithSep` implements differently. |
| `line_bytes` | `split.rs:1307` | fresh + port deviation | see *Deviation: `-C` and an unterminated last line*. |
| `ByteChunkWriter`, `LineChunkWriter` | `split.rs:510,678` | fresh | the chunk accounting lives in `strat_bytes`/`strat_kth_of_n`/`strat_line_chunks`, one strategy per reference function, so the reference's `partial`/`remaining` arithmetic can be followed line for line. |
| `OutFile`, `OutFiles`, `print_creating_file` | `split.rs:780,813,1441` | adapted | the names come from the core's `gnu::SuffixGen` (api-0.89), not from upstream's `filenames.rs`. The `creating file %s` text and the order (message before the open) follow `split.c:297-299`; the descriptor handling follows `ofile_open` — see *Deviation: the round robin opens one file at a time*. |
| `n_chunks_by_byte` | `split.rs:938` | fresh | `strat_kth_of_n` is `chunk_split` (`split.c:1059-1103`) with `chunk_start`/`chunk_end`; `strat_first_full`/`strat_last_full` are `-p`/`-s`, which upstream does not have. |
| `n_chunks_by_line` | `split.rs:1066` | fresh | `strat_line_chunks`/`strat_line_kth` are `lines_chunks_split` (`split.c:1272-1367`) plus `chunk_start`/`chunk_end`/`nl_split_core` (`split.c:968-1112`). |
| `n_chunks_by_line_round_robin` | `split.rs:1210` | fresh + port deviation | `strat_rr` is `lines_rr`/`rr_split_core` (`split.c:1132-1270`); see *Deviation: the round robin opens one file at a time*. |
| `get_input_size`, `split_stdin` | `split.rs:437` | fresh | the input-size question only exists for `-n k`/`-p`/`-s`; the port uses `stat` and the size probe `input_size`/`strat_first_full` in `run.rs`, and never reports "cannot determine …": the reference spools instead (measured `split -s < fivelines.txt`). |
| `filenames.rs` (`Suffix`, `DEFAULT_PREFIX`, `SUFFIX_LENGTH`) | `filenames.rs` | adapted | the core's `gnu::SuffixGen`/`gnu::MAX_SUFFIX_LENGTH` (api-0.89) own the suffix rules; `run.rs` re-cites the same `split.c:211-296` line numbers. |
| `strategy.rs` (`Config`, `Strategy`, `NumberArg`, `RBArg`, `KTH_OF_N_USAGE`) | `strategy.rs` | adapted | wording only. The `kth of n usage: CHUNK_NUMBER/TOTAL_CHUNKS` and `unexpected unit …` texts are upstream's (the reference has no such message, so GNU offers nothing to copy); `KTH_OF_N_USAGE` is quoted from `strategy.rs:125`. The parsing is `parse_number_arg`/`parse_unit_count_arg` in `args.rs`, which is the reference's `decode_valid_number`. |
| `main.rs`, `cli.rs` | `main.rs`, `cli.rs` | not ported | the applet parses with `gvnix-args`; upstream's clap parser cannot produce the reference's diagnostics (`-t`, `-2fb`, `---io-blksize`). |
| `--filter=COMMAND` support (`filter_args`, the `CommandPipe` writers) | `split.rs:96,813` | not ported | out of the pilot's scope (spec card §3). |
| `tests/by-util/test_split.rs` | tests | adapted | every test in scope is ported under its own name into `applets/split/tests/uutils.rs`; the ports assert what GNU 9.4 answers, which is upstream's text for most cases and different in the ones listed under *Deviation*. See *Excluded upstream tests* for the rest. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_filter` | `--filter=COMMAND` is out of the pilot's scope (spec card §3) |
| `test_filter_with_env_var_set` | `--filter=COMMAND` is out of the pilot's scope (spec card §3) |
| `test_filter_command_fails` | `--filter=COMMAND` is out of the pilot's scope (spec card §3) |
| `test_filter_broken_pipe` | `--filter=COMMAND` is out of the pilot's scope (spec card §3) |
| `test_filter_with_kth_chunk` | `--filter=COMMAND` is out of the pilot's scope (spec card §3) |
| `test_snippet_points_at_the_unknown_unit` | gated by uutils' internal `feat_diagnostics` feature (snippet rendering of errors); the applet crate has no such feature, so the module does not compile here. The plain message it checks is asserted in the golden `errors` cases instead |
| `test_snippet_points_inside_a_line_bytes_value` | same `feat_diagnostics` feature (see above) |
| `test_snippet_underlines_a_count_with_no_number` | same `feat_diagnostics` feature (see above) |
| `test_plain_message_when_stderr_is_a_pipe` | same `feat_diagnostics` feature (see above); plain (non-snippet) error text is covered by the golden `errors` cases |
| `test_split_number_with_io_blksize` | drives `---io-blksize` (upstream spells it with three dashes), a flag GNU 9.4 does not have. Measured: `LC_ALL=C.UTF-8 /usr/bin/split --io-blksize 1024 threebytes.txt` and the three-dash spelling both answer `split: unrecognized option '--io-blksize'` + the `Try` line, exit 1 — which is what gvnix answers too, and the `--io-blksize 1024` row of `tests/gnu-diff.yaml` pins that refusal. The strategy it drives (`-n 5`) is covered by the ported `test_split_number_chunks` and the `-n` rows of the matrix |
| `test_split_default_with_io_blksize` | same `---io-blksize`: not a GNU 9.4 flag (measured, see the row above). The default strategy over a 2000-line file is covered by the ported `test_split_default*` cases and the matrix's no-flag rows |
| `test_split_invalid_io_blksize` | same `---io-blksize`: it asserts `invalid IO block size: '…'`, a message the reference never writes because it refuses the option (measured above); the refusal is pinned by the `--io-blksize 1024` matrix row |
| `test_split_number_oversized_stdin` | kept, adapted: only the `---io-blksize=600` flag is dropped from its argv (see above), so `--number=3` over a stdin larger than one piece is still tested — the reference writes three 217-byte pieces, exit 0 (measured byte-identical to gvnix), it does not answer `cannot determine input size` |
| `test_dev_zero` | `-n 3 /dev/zero`. Neither side answers, so there is nothing to pin: measured on GNU 9.4, `timeout 10 /usr/bin/split -n 3 /dev/zero` is still consuming `/dev/zero` when the timeout fires (exit 124), and gvnix does the same. uutils' `split: /dev/zero: cannot determine file size` is its own implementation's message, not the reference's. The strategy is covered by the `/dev/null` and stdin rows of the matrix and the ported `test_elide_dev_null_*` cases |
| `test_number_by_bytes_dev_zero` | same `-n 3 /dev/zero`, same reason (measured above) |

## Upstream bugs found

1. `line_bytes` (`split.rs:1307`) treats an unterminated last line as one byte shorter
   than the reference does. `printf '3\n4' | split -C 3` must give `xaa` = `3\n` and `xab`
   = `4` (measured against GNU 9.4); upstream's arithmetic compares the line length against
   the spare bytes of the piece and puts the last line one piece early. Upstream's own
   `test_line_bytes_no_eof` does not catch it: its input ends with a newline, and the two
   answers only differ for an unterminated last line. See *Deviation: `-C` and an
   unterminated last line*.
2. `n_chunks_by_line_round_robin` (`split.rs:1210`) keeps one open writer per piece
   (`OutFiles::init`), where the reference opens a piece, writes one line and closes it
   (`split.c:1163-1183`). Upstream's `test_round_robin_limited_file_descriptors` asserts
   success under `NOFILE=9,9` and passes, because `util` builds the same number of
   descriptors as a Rust process does anywhere; against GNU's five it is a real difference
   (measured with `ulimit -n 9`, see *Deviation: the round robin opens one file at a
   time*).

## Deviation: `-a N` too large is answered where a name is asked for

Upstream rejects it while parsing (`invalid suffix length: '66542562175252'`). The reference
allocates the suffix in `make_name` (`split.c:211-296`), so it fails only in a run that
reaches a name:

```
LC_ALL=C.UTF-8 TZ=UTC split -a 66542562175252 </dev/null   # no output, exit 0
printf 'one\n' | LC_ALL=C.UTF-8 TZ=UTC split -a 66542562175252
                                              # split: memory exhausted, exit 1
```

The port answers both halves through the core's `SuffixGen`/`SuffixError` (api-0.89).
Pinned by the goldens `split-huge-a-no-input`, `split-huge-a-input`, the bounded-memory
pipeline case `split-huge-a-bounded-mem`, the gnu-diff rows `-a 66542562175252` and
`-a 300`, and the ported `test_large_suffix_length_is_rejected`.

## Deviation: `-C` and an unterminated last line

The reference counts a last line without its terminator as though it had one (`split.c:1207-1218`
compares `bytes_read == len_of_line_including_separator - 1`), so it is not squeezed into the
previous piece:

```
printf '3\n4' | LC_ALL=C.UTF-8 TZ=UTC split -C 3     # xaa = 3\n, xab = 4
```

`strat_line_bytes` adds the phantom terminator to the length it compares for that line only
(`counted_len`). Pinned by the golden `split-C-line-tail`, the gnu-diff row `-C 3` over the
unterminated fixtures (`twohundredfortyonebytes.txt`, `threebytes.txt`), and the ported
`test_line_bytes_no_eof`.

## Deviation: the round robin opens one file at a time

`strat_rr` keeps the generated *names*, not the descriptors, and reopens a piece in append
mode for its next line. The reference does the same, which is why it writes 40 pieces with
five descriptors available:

```
ulimit -n 9; LC_ALL=C.UTF-8 TZ=UTC split -n r/40 onehundredlines.txt   # 40 files, exit 0
strace -e trace=openat …                              # xaa opened once per line it gets
```

Upstream's version holds all 40 writers open and would answer `Too many open files`. The
ported `test_round_robin_limited_file_descriptors` raises the limit to 12 rather than 9:
a Rust process starts with ten descriptors because its runtime duplicates the three standard
ones, and the reference needs five.

## Deviation: what the reference's messages quote

GNU 9.4 puts every value in a message through `quotef`, which in `C.UTF-8` renders as
`‘…’`; upstream writes `'…'` and clap's own text. The port uses the core's `quote_name`, so
`-l 0`, `-b x`, `-n x`, `-a x`, `-t ab`, `--additional-suffix a/b`, `-C 0` and `-t` answer
as the reference does, byte for byte, and the ports of `test_split_lines_number`,
`test_split_invalid_input`, `test_split_invalid_bytes_size`, `test_invalid_suffix_length`,
`test_split_separator_no_value`, `test_split_separator_invalid_usage`,
`test_additional_suffix_dir_separator` and `test_split_obs_lines_*` assert that rather than
upstream's text. Two consequences worth naming, both measured: `-C 0` and `--line-bytes
-x200a4` are reported as a *line* count (the reference decodes that value as an obsolete
`-N`), and a bare `-0` is a usage error carrying the `Try 'split --help'` line while
`--lines 0` is not. A separator value containing a newline is escaped the same way
(`split: multi-character separator ‘'\n'’`).

## Deviation: a chunk count over `UINTMAX_MAX` is not an error

```
LC_ALL=C.UTF-8 TZ=UTC split --number=9223372036854775807/18446744073709551616 asciilowercase.txt
                                              # no output, exit 0
LC_ALL=C.UTF-8 TZ=UTC split --number=r/9223372036854775807/18446744073709551616 fivelines.txt
                                              # no output, exit 0
```

Upstream rejects both with `invalid number of chunks: '…'`. The reference's `xstrtoumax`
clamps and the run writes nothing; the ports of `test_number_kth_of_n` and
`test_number_kth_of_n_round_robin` assert the reference's answer. The last piece of a valid
`k/N` pair is still rejected, and `test_split_chunks_by_line_or_round_robin_zero_chunks`
pins `l/0`/`r/0`.

## Deviation: the ignore attribute

Upstream gates `test_elide_empty_files_b_chunks`, `test_number_by_bytes_elision`,
`test_number_by_bytes_writing_past_chunk_bounds`, `test_number_by_bytes_chunks_not_written`,
`test_elide_empty_files_t_chunks` and `test_two_bytes_dev_null` behind `#[ignore]` because of
uutils' `-e` (elide-empty) gap. They are ported and run: the harness is invoked with
`--run-ignored all`. All six pass.

## Additions over upstream

Two cases upstream does not have, both from the reference's own behaviour:

1. `test_split_no_error_on_stdin_rewind` — upstream asserts an error on a seek-back
   failure; the reference never seeks a pipe, and the port asserts the reference's answer.
2. `test_number_by_lines_fewer_bytes_than_chunks_elide` and
   `test_number_by_lines_kth_huge_number_of_chunks` (`-e -n l/3` on a 1-byte input, and
   `-n l/1/9999999999`) — with a chunk count this large the chunk arithmetic must not
   overflow or read input it will never write. Pinned as the goldens
   `split-n-l-kth-huge-chunk-count` and by `test_number_by_lines_kth_huge_number_of_chunks`.

