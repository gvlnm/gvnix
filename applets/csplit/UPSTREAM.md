# `csplit` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/csplit` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/csplit`, vendored 2026-12-07)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain`, `uu_app` | `csplit.rs:634,677` | adapted | The clap declaration is ported into `args.rs::command()` with GNU's `long_options` order and optstring `f:b:kn:sqz` (`csplit.c:186-199`) in place of uucore's; the marker sits at `args.rs:373`. `uumain` itself is not ported: `args.rs::parse` replays the reference's option loop (`csplit.c:1296-1400`) because upstream's clap parse cannot produce the reference's diagnostics (the `-b`/`-f`/`-n` messages, the missing-operand texts) — measured, see *Deviation* below. |
| `CsplitOptions::new` | `csplit.rs:47-74` | fresh (GNU-port) | `args.rs::CsplitArgs` is built from `csplit.c`'s post-getopt loop: `-b` validation at `max_out` (`csplit.c:1230-1294`), the `-` operand, and the defaults upstream folds into clap. |
| `LinesWithNewlines` | `csplit.rs:76-115` | not ported | `run.rs` reads through the core's `LineIter` over bytes; upstream's iterator reads into `String` and fails with `csplit-stream-not-utf8` on invalid UTF-8, which GNU has no wording for (measured: GNU splits a non-UTF-8 file byte-wise without complaint). Its keep-the-final-line-without-a-newline behaviour matches the reference, and gvnix does the same (`test_stdin_no_trailing_newline` passes). |
| `csplit`, `do_csplit` | `csplit.rs:117,167` | fresh (GNU-port) | `run.rs::run` is `split_file()` (`csplit.c:855-877`) plus the control loop, line for line: every control runs its repetitions in order, each repetition ends one piece, the rest is the last piece. Upstream's is a rewrite around its own `SplitWriter` with different `-z`/cleanup ordering; nothing transfers. |
| `SplitWriter` (`new_writer`, `writeln`, `finish_split`, `delete_all_splits`, `as_dev_null`) | `csplit.rs:237-366` | fresh (GNU-port) | `run.rs`'s `create_piece`/`save_line`/`close_piece`/`delete_all_files` follow `create_output_file`, `save_line_to_file`, `close_output_file`, `delete_all_files` (`csplit.c:900-1010`), including the error texts (`<quotef name>: <errno>` on open/close failure, `write error for <quoteaf name>` on a write failure) that upstream rewords. |
| `do_to_line`, `do_to_match` | `csplit.rs:368,420` | fresh (GNU-port) | `process_line_count`/`process_regexp` in `run.rs` are the reference's `process_line_count`/`process_regexp` (`csplit.c:490-853`): the context buffer for negative offsets, the `match not found` / `line number out of range` paths, the repetition warnings. Upstream's match loop uses the `regex` crate over `&str`; the card requires the core's GNU BRE (`gnu::posix_regex`), and the byte-level line handling differs. |
| `InputSplitter` (the rewind/peek buffer) | `csplit.rs:539-632` | fresh | The reference has no such buffer: it keeps `linebuf` and `current_line` (`csplit.c:60-70`) and `find_line` walks forward, which `run.rs` mirrors so `{*}` against end of input and `-z` elision land where the reference lands them. |
| `patterns.rs` (`Pattern`, the brace/repeat parsing) | `patterns.rs` | fresh (GNU-port) | `args.rs::parse_patterns`/`parse_repeat`/`parse_count` are `parse_patterns`/`parse_repeat_count`/`check_for_offset` (`csplit.c:1041-1182`), including the reference's in-place `}` truncation that its `%s}:` format quotes (measured: `csplit s 10 '{abc}'` prints `csplit: ‘{abc’}: integer required between '{' and '}'`). Upstream's `Pattern` parse is its own grammar and its messages differ (see *Deviation*). |
| `split_name.rs` (the file-name builder) | `split_name.rs` | fresh | `run.rs::make_filename` is `make_filename` (`csplit.c:906-941`) with the reference's `digits`/`-b` precedence (`-b` overrides `-n`, pitfall 5) and the `EOVERFLOW` branch; upstream's builder is a different type with different overflow handling. |
| `csplit_error.rs`, `diagnostics.rs` | `csplit_error.rs`, `diagnostics.rs` | not ported | Both render upstream's own error enum and diagnostic snippets; the reference's `error()`/`warn()` texts are ported verbatim into `args.rs`/`run.rs` instead (08 §2: the reference's output wins). |
| `main.rs` | `main.rs` | not ported | the applet links through `lib.rs`; there is no separate uumain binary. |
| `tests/by-util/test_csplit.rs` | tests | adapted | all 95 tests are ported under their own names into `tests/uutils.rs` (0 excluded); where upstream's expectation is not what GNU 9.4 answers the ports assert GNU's text, each with a `// gvnix:` comment (the quote style under `LC_ALL=C.UTF-8`, the two non-ASCII pattern messages, the directory-input `0`, the `/dev/full` write wording, and `test_line_num_range_with_up_to_match3`). |

## Excluded upstream tests

None: all 95 tests in `test_csplit.rs` are ported (`cargo xtask uutils-tests csplit`:
95 upstream tests, 95 ported, 0 excluded, 0 unaccounted).

## Deviations from upstream behaviour (the reference won; measured with `cargo xtask gnu-run csplit`)

1. **Quote style.** Upstream's straight `'…'` in error messages is GNU's C-locale style.
   The harness runs `LC_ALL=C.UTF-8`, where GNU's `quote()` wraps arguments in `‘…’`; every
   pattern message in the ports uses `‘…’` (e.g. `csplit: ‘100’: line number out of range`).
   The words are GNU's; only the quoting follows the locale, as the reference does.
2. **`{RE}`-style brace errors.** Upstream says `invalid pattern` for `'{𝟚}'` and
   `/9$/𝟚`; GNU's `parse_repeat_count` (`csplit.c:1054-1078`) prints
   `csplit: ‘{𝟚’}: integer required between '{' and '}'` (its format quotes the argument with
   the `}` truncated away, then adds a literal `}`), and `check_for_offset`
   (`csplit.c:1041-1046`) prints `csplit: ‘/9$/𝟚’: integer expected after delimiter`. gvnix
   prints the same bytes; the ports pin GNU.
3. **`-k` after a pattern.** GNU permutes options (glibc `getopt`), so
   `csplit numbers50.txt 10 /10/ -k` keeps `-k` and runs; upstream treats a trailing `-k`
   differently and its `test_line_num_range_with_up_to_match3` expects failure. gvnix matches
   GNU (measured) and the port pins GNU's `18\n0\n123`, exit 0.
4. **A directory as input.** GNU prints the empty first piece's count `0`, then
   `csplit: read error: Is a directory`, exit 1 (measured); the port asserts both streams.
5. **`/dev/full` as a piece.** GNU notices at `fclose` (its stdio buffer never flushed) and
   prints `xx01: No space left on device`; gvnix writes pieces unbuffered, notices at the
   write, and uses GNU's fwrite-failure wording `write error for 'xx01'`
   (`csplit.c:1005-1010`). Both then clean up the same way. The ports pin gvnix's wording and
   quote GNU's here.
6. **stdout write failure.** GNU's gnulib `close_stdout` (`csplit.c:1306`) is
   `error (EXIT_FAILURE, 0, "write error")` with the errno's text appended: measured against
   the host's GNU 9.4, `csplit: write error: No space left on device` for `/dev/full`
   stdout (G12 round 1; the earlier note here described the errno text alone, which is not
   what the reference prints). The port pins that text, and the golden `csplit-stdout-full`
   records it from the pinned container.

## Upstream bugs found

1. `test_line_num_range_with_up_to_match3` carries upstream's own NOTE that its output is
   "different than gnu's": the ported test pins GNU's behaviour instead (Deviation 3).
