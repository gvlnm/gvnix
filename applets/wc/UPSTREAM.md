# `wc` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/wc` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/wc`), as listed by `cargo xtask upstream wc`.
Tests come from `vendor/uutils-coreutils/tests/by-util/test_wc.rs` and its fixtures from
`tests/fixtures/wc/` (copied to `applets/wc/tests/fixtures/wc/`).

No `uucore`/`uu_*` dependency was added (04 §1; spec card §11 allows none). Code is copied
into `src/upstream/` with its MIT header, and the I/O is rewritten. Where a copy answers
differently from upstream **and like the reference**, the change is marked `// gvnix:` in the
file and measured in `NOTES.md`.

The target is the reference (GNU coreutils 9.4 `src/wc.c`), not upstream, and `wc` is where
they differ most in this set: counting characters, words and columns in GNU means calling
`mbrtowc`, `iswprint`, `iswspace` and `wcwidth` from the libc under the reference's locale.
Rust's `char` methods and upstream's own tables answer differently for unassigned, reserved
and noncharacter code points, and upstream has a SIMD path with its own definition of a
word. The reuse below is therefore narrow and deliberate; the fresh modules each say why.

## Approach per item

| Item | Upstream file | Approach | Reason |
|---|---|---|---|
| `Settings` (which counts the flags ask for) and `number_enabled` | `src/uu/wc/src/wc.rs` | adapted → `upstream::wc::Show` | same fields and the same bit order for `number_enabled`, which the spec card §5 row order and the structured presence mask depend on; upstream's `Display`/`from_matches` left out because the flags are read by the option replay in `args.rs` (04 §2) |
| `TotalWhen` and when its row is visible | `src/uu/wc/src/wc.rs` | adapted → `upstream::wc::TotalWhen` | `is_row_visible(n_inputs)`/`shows_inputs()` verbatim; the *value* parsing (`argmatch`) is fresh because the wording for a bad, empty or ambiguous value is gnulib's, not clap's |
| `compute_number_width`, `MINIMUM_WIDTH` | `src/uu/wc/src/wc.rs` | adapted → `upstream::wc::compute_number_width` + `InputStatus` | same rule (the largest regular size among the inputs, 7 as the minimum once anything is not a regular file), but the *statuses* are collected by `run.rs` before any input is read, because that is the reference's order (`get_input_fstatus` runs first, and `wc` prints its first row only after stat'ing every operand). Two `// gvnix:` changes: `--total=only` is never padded (GNU: `number_width = 1`), and one count of one input is not padded either (the reference skips the stat there; upstream returns `MINIMUM_WIDTH` for stdin whatever the flags are). Measured by `test_file_bytes_dictate_width`, `test_space_padding_for_stdin`, `wc-stdin-width`, `wc-width-from-sizes` |
| `WordCount` (the five counters) | `src/uu/wc/src/word_count.rs` | verbatim → `upstream::word_count::WordCount` | a plain integer struct; its `serialize`/`Display` are left out because a row is built from the schema fields, not from a formatted string |
| `WordCounter`, `count_fast` (the SIMD word/byte/line counter) | `src/uu/wc/src/count_fast.rs`, `src/uu/wc/src/word_count.rs` | **not used** | upstream decides words from byte tables; the reference decides them from `iswspace`/`isprint` of the *decoded* character, plus the four non-breaking spaces `iswnbspace` accepts unless `POSIXLY_CORRECT`. Upstream's own tests record the difference (`test_ascii_control` expects 1 word for `\x01\n`, the reference 0; `test_utf8_words` expects 89 words in `UTF_8_weirdchars.txt`, the reference 87). G10 measures what that costs: we are *faster* than the reference for all five counts over 1 MiB of random bytes and about 1.1× for `-l` alone (`GATES.md`, and the numbers in NOTES) |
| `UTF8Buffer`, `decode`, `Processor` | `src/uu/wc/src/utf8/mod.rs` | adapted → `upstream::utf8` (`Item`, `decode`, `SEQ_MAX`) | the byte-lead table and the "carry a partial sequence" idea are upstream's; the *answer* is glibc's. Five changes, each marked `// gvnix:` and each measured against the reference (`SEQ_MAX` is 6, not 4, because of the last one): (1) a `F5`–`F7` lead starts a four-byte character (strict UTF-8 refuses it, `mbrtowc` in `C.UTF-8` does not) — golden `wc-f5-lead`; (2) an encoded surrogate is not a character — `wc-surrogate`; (3) an overlong form (`C0 80`) is refused byte by byte as glibc does; (4) `E0 80`/`F0 80` (a continuation below the lead's minimum) is refused; and (5) the old
   five- and six-byte forms that glibc still reads are characters — `F8` with a first
   continuation of at least `0x88`, `F9`–`FB`, `FC` with at least `0x84`, `FD` — so
   `\xf8\x88\x80\x80\x80` (U+200000) and `\xfd\xbf\xbf\xbf\xbf\xbf` (U+7FFFFFFF) are one
   character each, inert for `-w` and `-L` because they are above U+10FFFF (the class table
   already says that for the `F5`–`F7` range). `SEQ_MAX` is 6 for the carry window. Upstream's
   `str::from_utf8` makes all of these invalid *bytes*, which changes `-m`, `-w` and `-L`
   (review round 1, point 1). Pinned by the goldens `wc-old-5byte`, `wc-old-6byte`,
   `wc-old-overlong`, `wc-old-truncated`, `wc-old-in-word`, by unit tests in
   `upstream/utf8.rs` and `count.rs` (including a five- and a six-byte form split across
   chunks at every offset), and by 4307 byte-space cases in `tests/classcheck.sh` |
| the chunk driver `Scanner` (`UTF8Buffer::feed`) | `src/uu/wc/src/utf8/mod.rs` | kept for tests only | the applet's driver is `count::Counter::feed`, which decides one byte at a time and builds a window only for a byte ≥ 0x80 — the reference's `mbrtowc` for an ASCII byte is that byte, so the window is dead weight on the hot path (that change is what took G10's second row from 2.16× — a failure — to under 1×). `Scanner` is kept as the reference implementation of the carry and `count::tests::the_fast_path_and_the_scanner_agree` asserts the two agree on 400 random inputs fed in chunks of 1..9 bytes |
| `Inputs`/`Input` (file, stdin, files0-from) | `src/uu/wc/src/wc.rs` | not needed | `StageIo` owns opening operands, the stage input and authorization (04 §5). `run.rs` only walks the list and stats it (see the width row) |
| `uu_app()` option table | `src/uu/wc/src/wc.rs` | adapted → `args::command` / `args::table_command` | starts from upstream's definitions, then follows GNU's `long_options`: declaration order (so an ambiguous abbreviation lists the candidates in the reference's order), the `require_equals` spellings of `--total=`/`--files0-from=`, `--debug` (which coreutils 9.4 has even though its `--help` does not say so), `args_override_self(true)` (repeated options: the reference's last one wins, `test_args_override`), and `value_parser!(OsString)` on the operands (a name that is not valid UTF-8 is counted and printed, quoted, like the reference does — `test_non_unicode_names`) |
| the option loop (`getopt_long` in `wc.c`) | — | fresh → `args::scan` over the core's `OptTable` | upstream lets clap decide order and wording. The reference's argv order decides what is printed (`--help` before or after a bad value, a flag after an operand, `--total` with no value) and what is said. None of it is expressible in `ArgMatches`; every row of the table in NOTES ("The option loop") is a golden case |
| `argmatch` for `--total` (gnulib `argmatch.c`) | — | fresh → `args::argmatch` | "ambiguous argument 'a' for '--total'", "option '--total' requires an argument, but is not associated with one", the valid-values list in the option's own order — glibc/gnulib wording (`wc-err-total-*`) |
| the character classes (`iswprint`, `iswspace`, `iswnbspace`, `wcwidth`) | — | fresh → `charclass.rs` | nothing upstream or in Rust's `char` reproduces the pinned glibc's answer for reserved/unassigned/noncharacter code points. `tests/classcheck.sh` checks the tables against the reference's libc for every code point |
| the `-L` line column (tab stops, combining marks, wide characters) | `src/uu/wc/src/wc.rs` | fresh (the values) → `count::Counting::{on_byte, on_char_multi}` | upstream adds `char::width()`; the reference adds `wcwidth()` of the decoded character, with `\t` advancing to the next multiple of 8 and `\r`/`\f` resetting the column without adding to it |
| name quoting (`fputs_quote`/`quotef` in GNU's `quote.c`) | — | fresh → `text.rs` | two different styles in one program: shell-meta quoting in the count column (a tab and a non-UTF-8 byte are left as bytes; a newline forces `'…'$'\300\n''…'`) and full escaping in a diagnostic (`'…'$'\t''…`). Upstream has one style. Pinned by `wc-name-needs-quotes`, `wc-err-files0-name-needs-quotes`, `test_non_unicode_names` |
| `countable.rs` (`Countable` for `OsString`/path) | `src/uu/wc/src/countable.rs` | not needed | it is uucore's bytes shim; the contract's `Operand`/`PathRef` already carries bytes (`src/platform/` holds the one byte→`OsString` conversion the test paths need, because `OsStringExt` is unix-only and G1 builds for Windows targets) |
| `main.rs` (`uucore::main!`, `clap_app!`) | `src/uu/wc/src/main.rs` | not needed | process plumbing: exit, usage errors, and the help/version text are the core's (04 §4, §9) |
| upstream unit tests inside `src/uu/wc` | — | none exist | `grep -c '#\[test\]' vendor/uutils-coreutils/src/uu/wc/src/*.rs` is 0 for every file: upstream's tests for this applet are all in `tests/by-util/test_wc.rs` |
| `tests/by-util/test_wc.rs` (60 tests) | — | **59 ported** into `tests/uutils.rs`, 1 excluded below | `cargo xtask uutils-tests wc`: 60 upstream, 59 ported, 0 unaccounted |
| `tests/fixtures/wc/*` (15 files) | — | copied verbatim | the ported tests use them by name (`moby_dick.txt`, `lorem_ipsum.txt`, `files0_list*.txt`, the two UTF-8 fixtures, …) |

## Ported upstream tests whose expectation is the reference's, not upstream's

Each carries a `// gvnix:` comment in `tests/uutils.rs` with the measurement; in every case
the same answer is also recorded in the golden suite from GNU, so the two agree by
construction rather than by assertion.

| Test | Upstream expects | The reference (and we) | Why |
|---|---|---|---|
| `test_utf8` | 2178 words in `UTF_8_test.txt` | 2119 | `wc.c` counts a word only for a character that is printable in the locale |
| `test_utf8_words`, `test_utf8_all`, `test_utf8_chars_words`, `test_utf8_line_length_{words,chars_words,lines_words}`, `test_utf8_lines_words_chars` | 89 words in `UTF_8_weirdchars.txt` | 87 | same |
| `test_ascii_control` | 1 word for `\x01\n` | 0 | an ASCII control character is not printable, so it neither starts nor ends a word |
| `test_invalid_byte_sequence_word_count` | 3 words for `a \xff b\n` | 2 | an invalid byte is `p++` — a byte, not a character (`wc-invalid-utf8`) |
| `test_read_error_order_with_stderr_to_stdout` | the zero row, then `wc: ioerrdir: Is a directory` | the error first, then the row | the failed read is reported where it happens; counts are printed after the read loop (`wc ddir 2>&1`, `wc-err-directory-operand`) |
| `test_files0_from_with_stdin_try_read_from_stdin` | `when reading file names from standard input, no file name of '-' allowed` | `… from stdin, …` | the reference's string (`wc-err-files0-dash-name`) |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_simd_respects_glibc_tunables` | it asserts that `wc --debug` prints which SIMD path upstream chose (`using hardware support …` / `hardware support disabled`). There is no SIMD path here — the counter is one loop over the reference's decoder, see the row above — and the reference's `--debug` prints its own line (`wc: using avx2 hardware support`) only on its newline-only path, never upstream's words. What is kept is that `--debug` is accepted and changes nothing (unit test `debug_is_accepted_and_changes_nothing`), and that it *is* in the gnu-diff matrix for every other count (`--debug`, `--debug -c`, `-m`, `-w`, `-L`, `-lwmcL`, `--total=only`) because the reference prints nothing there. Approved as a deviation in review. |

## Upstream bugs found (for Claude to report upstream)

Both are behaviour differences from the pinned reference, proven with the reference:

1. `compute_number_width` returns `MINIMUM_WIDTH` (7) for standard input whatever the flags
   (`vendor/uutils-coreutils/src/uu/wc/src/wc.rs:728`). The reference does not stat when
   exactly one count is printed (`wc.c` `get_input_fstatus` + `if (! (print_lines || …))`
   and the single-number path), so `seq 9 | wc -l | cat -A` is `9$`, not `      9$`.
2. The word definition in `count_fast`/`word_count.rs` disagrees with the reference for
   ASCII control characters and for the four non-breaking spaces; upstream's own
   `test_ascii_control` (1 word for `\x01\n`) and the UTF-8 fixture counts above are the
   evidence. GNU's rule is `iswprint`/`iswspace`/`iswnbspace` of the decoded character.
