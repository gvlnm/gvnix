# `head` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/head` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/head`)

Every item below was read from that tree (`cargo xtask upstream head --tests`). No
`uucore`/`uu_*` dependency was added (04 §1): the code is copied into `src/upstream/` and
the I/O is rewritten. The tests come from `tests/by-util/test_head.rs` and the fixtures
from `tests/fixtures/head/`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Mode` (the four cases) and its `Default` (10 lines) | `src/uu/head/src/head.rs` | verbatim | pure; only `Mode::from(&ArgMatches)` is left out, because the counts are read by the option replay in `args.rs` (04 §2) |
| `parse_obsolete`, `process_num_block` | `src/uu/head/src/parse.rs` | adapted → `upstream::parse::parse_obsolete` | keeps upstream's shape (expand the argument into the options it stands for, which the option loop then reads) with four changes to the reference: `l` is accepted, a multiplier survives an `l`, nothing is saturated, and the letters are matched on bytes. Each is marked `// gvnix: fix` and measured below |
| `parse_num` | `src/uu/head/src/parse.rs` | not needed | it is `parse_gnu_count` from the prelude, which is the same gnulib `xstrtoumax` with the `head` suffix set (`SIZE_SUFFIXES_HEAD`) — the core's copy, not ours |
| `arg_iterate` | `src/uu/head/src/head.rs` | adapted → `args::parse` (the first-argument expansion) | upstream rewrites argv before clap; the core runs clap before `parse()`, so the expansion happens inside `parse()` and feeds our own option loop. Same rule as GNU: only the first argument, and only when its second byte is a digit |
| `HeadOptions` / `Mode::from` | `src/uu/head/src/head.rs` | adapted → `args::scan` | the same values, read in glibc's order, because GNU's messages, quoting and exit status are not clap's (see `NOTES.md`, "The option loop") |
| `uu_app()` | `src/uu/head/src/cli.rs` | adapted → `args::command` | starts from upstream's definitions; the long options are declared in GNU's `long_options` order so an ambiguous abbreviation lists the candidates in the reference's order; GNU's optstring `c:n:qvz0123456789` is declared too (the digit options are hidden — they exist so `head f -1` is the reference's error and not `invalid option`); `--help`/`--version` are long-only because `head -h` is an invalid option; no `default_value("-")` on the operands, because `StageIo::open_operands` already reads the stage input when there are none and `head -1 -` must know that `-` is that input |
| `take_lines` / `TakeLines::read` | `src/uu/head/src/take.rs` | adapted → `upstream::take::take_lines` | the same separator count per buffer; instead of wrapping a `Read`, the bytes through the `n`th separator are written as they are found and the read stops there, exactly like GNU's `head_lines`, and the rest of the chunk is given back to the input (`ChunkIter::unread`, api-0.14 — what GNU's `lseek … SEEK_CUR` is) |
| `print_n_bytes` | `src/uu/head/src/head.rs` | adapted → `upstream::take::take_bytes` | the same loop, and the same bound on the read: `head_bytes` reads `MIN (bytes_remaining, size)`, so the input is asked for no more than the count left (`ChunkIter::next_chunk_max`, api-0.14). The Linux `splice` fast path (`uucore::pipes::send_n_bytes`) is not available through the contract |
| `TakeAllBuffer` (`fill_buffer`, `write_*`, `remaining_*`, `is_empty`) | `src/uu/head/src/take.rs` | adapted | `fill_buffer` read one block from a `Read`; here one stage chunk fills one buffer (the algorithm never assumes a chunk size), and the writes go to `Output` |
| `copy_all_but_n_bytes` | `src/uu/head/src/take.rs` | adapted (I/O, and one step of the copy) | the queue/hold-back algorithm and its bound are unchanged, buffer pool and `checked_add` guards included; the reader and writer are the stage's. One step differs: the part of a chunk that is not held back is written from the chunk instead of being copied into a buffer first, so `min(n, chunk)` bytes per chunk are copied where upstream copies `chunk`. Measured in "One algorithm per mode" below; the bytes written and the memory bound are the same. At the end of the input the held-back bytes are given back to the input (`unread`), as GNU's backwards path leaves them to the next reader of the descriptor; upstream's returned byte count only fed its own stdin bookkeeping, so the return stays `Result<(), TakeError>` |
| `TakeAllLinesBuffer`, `BytesAndLines`, `copy_all_but_n_lines` | `src/uu/head/src/take.rs` | adapted (I/O, and the put-back) | same; `n == 0` is handled by the caller exactly as upstream's `print_but_last_n_lines` does. The two `assert!`s became a `debug_assert!` and a total fallback (a panic in a shipped applet fails G9). The bytes the buffers still hold at the end of the input are given back with `unread`, as in the byte form |
| `catch_too_large_numbers_in_backwards_bytes_or_lines` | `src/uu/head/src/head.rs` | verbatim → `run::all_but_bytes` / `run::all_but_lines` | a count that does not fit a machine word holds nothing back, so nothing is printed |
| `head_file`, `head()`, `print_headers`, `write_header` | `src/uu/head/src/head.rs` | adapted → `run::run` | upstream opens with `std::fs::File`, writes to process stdout and collects errors; gvnix opens through `StageIo::open_operands` (authorized, lazy), writes through `io.out()`, and reports each operand's error as it happens, in GNU's order (header only after a successful open, `cannot open … for reading` / `error reading …`). `-` is renamed `standard input` for every message, as `head_file` does |
| `find_nth_line_from_end`, `head_backwards_*`, `is_seekable`, `sane_blksize` | `src/uu/head/src/head.rs` | not needed | the seek-based path over a regular file. The contract's input has no seek (`Input` exposes `meta` only), so the streaming path — which the reference also uses for pipes and for `---presume-input-pipe`, and which produces the same bytes — is the only one. Upstream keeps both; the difference is memory and speed, not output, and G7 measures it |
| `print_n_lines`, `print_but_last_n_*`, `wrap_in_stdout_error` | `src/uu/head/src/head.rs` | not needed | they are the `BufWriter`/stdout plumbing around the same algorithms; the core owns the output buffering and reports a failed stdout write (04 §4) |
| `SizeError`, `HeadError`, `uucore::diagnostics` snippets | `src/uu/head/src/head.rs` | fresh (small) → `args::refused` | the message text is built where GNU builds it (`xdectoumax` → `invalid number of bytes: ‘…’`, plus the errno text for `LONGINT_OVERFLOW`); the snippet rendering behind uutils' `feat_diagnostics` has no GNU equivalent |
| `Chunks` (chunk source with cancellation) | — | fresh (small) | pulls the stage's chunks and checks for cancellation on every pull; it no longer carries unused bytes (see "Why the put-back is the contract's, not the applet's" below) |
| unit tests in `parse.rs` (`test_parse_numbers_obsolete`, `test_parse_errors_obsolete`, `test_parse_obsolete_no_match`, overflow rows) | `src/uu/head/src/parse.rs` | adapted | same tables; the rows whose expectation the reference contradicts carry the reference's answer, with the command that measured it in the comment |
| `tests/by-util/test_head.rs` (71 tests) | `tests/by-util/test_head.rs` | ported (68) | see the two lists below |

## Why the put-back is the contract's, not the applet's

GNU's `head_lines` seeks back past the last line it printed, `head_bytes` never reads past
its count, and the backwards forms seek back over what they held, so the *next* reader of
the same descriptor continues at that byte. Until api-0.13 the contract had no seek and no
unget (`ChunkIter::next_chunk` consumes what it hands out), so `upstream::Chunks` carried
the unused tail itself and `run.rs` handed it to the next `-` operand. That was
applet-side bookkeeping for something the core owns, which is what `CONTRACT_REQUEST.md`
§1 asked about; api-0.14 answered:

- `ChunkIter::next_chunk_max(max)` bounds the read, so a first-N-bytes copy takes exactly
  N bytes from an OS stream and leaves the rest of a pipe to the next reader.
- `ChunkIter::unread(n)` gives back consumed bytes by seeking. Only a shared seekable file
  (the stage's stdin when it is a regular file, or `< f`) can do that; a pipe, a plain
  operand file or an in-process edge returns 0 and changes nothing, which is exactly GNU's
  failed `lseek` over a pipe.
- At the end of a stage the core gives back what it read ahead, so
  `{ head -n 1; cat; } < f` starts at line 2.

The applet-side carry and its plumbing are gone. The behaviour is checked by the two ported
offset tests below, by the `- -` rows of `tests/gnu-diff.yaml` (928 cases, a file stdin on
both sides), and by `head-*-dash-twice-file` in the pipeline suite.

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_snippet_points_at_the_unknown_unit` | Upstream-only diagnostic: a code snippet with a caret under the unknown unit, behind uutils' `feat_diagnostics` feature. GNU coreutils 9.4 — what the spec card pins — prints one plain line, and the ported `test_plain_message_when_stderr_is_a_pipe` checks that line. |
| `test_snippet_underlines_a_size_with_no_number` | same |
| `test_snippet_preserves_obsolete_option_spelling` | same |

`test_validate_stdin_offset_lines` and `test_validate_stdin_offset_bytes` are **not** on
that list any more: api-0.14 gives back the bytes a run read and did not print, and they
are ported as upstream wrote them — with the large fixtures written as bytes rather than
run through `seq` (as for the other large-input tests, see the table above) and without
upstream's `wasi_runner` attribute, since gvnix has no WASI target.

Three tests in `tests/uutils.rs` are not upstream's: `test_all_but_last_bytes_beyond_one_chunk`
(the copy step described in the `copy_all_but_n_bytes` row above: a 1.3 MB input to a pipe
and as a file operand, `n` from 1 to 131072), and `test_dash_twice_from_a_pipe_lines` /
`test_dash_twice_from_a_pipe_bytes` (the other half of the offset behaviour: a stdin that
is a *pipe*, filled with its bytes before the command starts so that there is no race,
where read-ahead cannot be given back). All three are marked `// gvnix:` there, and
`cargo xtask uutils-tests head` accounts for the 71 upstream names separately from them.

## Adapted assertions in the ported tests

Six ported tests assert something the pinned upstream does, which the reference does not;
they are marked `// gvnix:` in `tests/uutils.rs` and the reference's answer is what we
assert. Measured with `cargo xtask gnu-run head -- …`.

| Test | What the reference does |
|---|---|
| `test_head_invalid_num` | `-c 1024R`, `-c 1Y`, `-n 1Y` are refused (`…: ‘1Y’: Value too large for defined data type`, exit 1), not accepted with a saturated count; the bad argument is quoted with ‘…' |
| `test_value_too_large` | `-n 184467440737095516160` is refused, exit 1 |
| `test_all_but_last_lines_huge_count_does_not_panic` | `-n=-116265256266241262252526` is refused (`invalid number of lines: ‘=-…’`), exit 1; upstream succeeds with no output |
| `test_all_but_last_bytes_huge_count_does_not_panic` | same for `-c=` |
| `test_accepted_multiplier_suffixes` | `1Z`, `1Y`, `1R`, `1Q` are overflow errors, not accepted sizes; the rest (`b k m K M G T P E kB KiB kD MiB GB`) succeed |
| `test_head_invalid_num`, `test_lowercase_multiplier_suffixes_rejected`, `test_invalid_count_keeps_its_leading_zeros`, `test_plain_message_when_stderr_is_a_pipe` | GNU quotes the argument as `‘…’` (its `quote()` in a UTF-8 locale), not `'…'` |
| `test_write_to_dev_full`, `test_verbose_header_write_error_long_filename` | the *core* reports a failed stdout write (04 §4) as `head: write error: <strerror>`, status 1; the port asserts the status and the errno text, which are the reference's, not uutils' wording |
| `test_all_but_last_bytes_large_file_piped`, `test_all_but_last_lines_large_file`, `test_validate_stdin_offset_*` (the fixtures) | `TestScenario::cmd` runs an external program and there is no `seq` beside the test binary, so the same `seq` bytes are written directly |

## Upstream bugs found

All four are in the pinned 0.12.0 tree and are fixed in our copy, marked `// gvnix: fix` in
`src/upstream/parse.rs`. Evidence: `cargo xtask gnu-run head -- <args>` against the pinned
GNU 9.4 container, and the source of `head.c` in coreutils 9.4.

| # | Upstream behaviour | GNU 9.4, and our copy |
|---|---|---|
| 1 | `head -5l` fails: `parse_obsolete` has no `l` case, so it becomes `head: bad argument format: '-5l'` | five lines, exit 0 (`head.c` has `case 'l': count_lines = true;`) |
| 2 | `head -1mmk`-style multipliers are computed as a plain multiplication, so the number never goes through the size parser | `head.c` writes the multiplier letter back into the digit string and re-parses it, which is observable in the error text: `head -1000000000000000m` says `invalid number of bytes: ‘1000000000000000m’: Value too large …` |
| 3 | A count above `uintmax_t` saturates (`parse_signed_num_max`, `usize::MAX`) and the run succeeds | `xdectoumax` reports `Value too large for defined data type` and exits 1 (`head -10000000000000000000000`, `-n 1Y`, `-c 1Q`) |
| 4 | A bad obsolete argument is reported as `bad argument format: '<arg>'`, and a non-UTF-8 first argument is treated as a file | `head.c` reports `invalid trailing option -- <char>` followed by the `Try 'head --help'` line, exit 1 (for bytes ≥ 0x80 our message is the C-escaped byte — see `NOTES.md`) |
| 5 | `---presume-input-pipe` is declared as `--presume-input-pipe` with `-presume-input-pipe` as an alias, so GNU's *bare* form is accepted too | GNU's `long_options` entry is literally `-presume-input-pipe`: `head --presume-input-pipe` is `unrecognized option` (exit 1) and only `---presume-input-pipe` (and its prefix `---p`) is accepted. clap cannot spell a long name starting with `-`, so the alias form stays in `command()` and `args::scan` answers GNU's error for the bare one |

Nothing else in `src/uu/head` was found to differ from the reference; the byte-for-byte
comparison of 928 argument/input combinations in `cargo xtask gnu-diff head` (see
`tests/gnu-diff.yaml`) is green.
