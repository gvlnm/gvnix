# `uniq` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/uniq` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/uniq`)

Everything copied is marked in the file it lives in (`// upstream: <path> (<item>), …` or
`// gvnix: …` for fresh code). The rule is 08 §1.1: pure code verbatim, only the I/O
adapted, and a written reason for anything fresh.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `enum Delimiters` | `src/uu/uniq/src/uniq.rs` | verbatim | the same five states; which names each option accepts is argmatch, not this type |
| `struct Keys` (upstream's `skip_fields`/`skip_chars`/`check_chars`/`ignore_case` fields of `Uniq`) | `src/uu/uniq/src/uniq.rs` | adapted | upstream keeps them in a struct with the stream; here they are one value `parse()` settles and `run`/the formatter pass to the comparison. `check_chars` is `Option<usize>` rather than upstream's `usize` sentinel, so no comparison can overflow it |
| `struct Meta` (`key_start`, `key_end`) | `src/uu/uniq/src/uniq.rs` (`LineMeta`) | verbatim | the key bounds cached for the line held |
| `build_meta`, `key_bounds`, `skip_fields_offset`, `key_end_index` | `src/uu/uniq/src/uniq.rs` | adapted | merged into `key_range` (one function, no `Uniq` receiver) and the blank test is GNU's — see `field_sep` and "Upstream bugs found" |
| `field_sep` | `src/uu/uniq/src/uniq.rs` (`u8::is_ascii_whitespace`) | **not used** | GNU's is `isblank (ch) \|\| ch == '\n'` (`src/system.h:159-163`); the difference is measured below ("Upstream bugs found") |
| `char_prefix_len`, `is_c_locale` | `src/uu/uniq/src/uniq.rs` | **not used** | GNU counts BYTES for `-w`/`-s` (`find_field`, uniq.c:255-279; `different`, uniq.c:283-288), so there is no character counting and no locale question. Measured pair in NOTES.md |
| `keys_are_equal` | `src/uu/uniq/src/uniq.rs` | verbatim (caller passes `Keys`; the final `return` dropped for G2's clippy) | the length test first is GNU's (`different`, uniq.c:281-296); `-i` is `memcasecmp` (lib/memcasecmp.c:29-45), which in the reference's locales folds ASCII only = `eq_ignore_ascii_case` |
| `should_print_delimiter` | `src/uu/uniq/src/uniq.rs` | verbatim (leading `return` dropped for G2) | it is GNU's rule for both option families (uniq.c:431-445, 344-360) |
| `prints_trailing_delimiter` | `src/uu/uniq/src/uniq.rs` (`write_uniq`'s tail) | fresh (split out) | so `run` and the text formatter ask one question; GNU's condition is the same in both its branches (uniq.c:364-366, 464-466) |
| `build_count_prefix`, `COUNT_PREFIX_WIDTH`, `COUNT_PREFIX_BUF_SIZE` | `src/uu/uniq/src/uniq.rs` | verbatim | GNU's is `printf ("%7" PRIuMAX " ", linecount + 1)` (uniq.c:309-310) — the same bytes |
| `struct Which`, `DEFAULT_WHICH`, `prints_group_end` | — | fresh | the names are GNU's three flags `output_unique`/`output_first_repeated`/`output_later_repeated` (uniq.c:74-79, set at 497-505, consulted at 303-307 and 318-324); upstream folds the same decision into its group-end test. Fresh because the reference's division is what `run` needs in two places (spec card pitfalls 3 and 5) |
| `uu_app()` → `args::command()` | `src/uu/uniq/src/uniq.rs` | adapted | long options in GNU's `long_options` order (uniq.c:140-152) so an ambiguous abbreviation lists the candidates as glibc does; GNU's short set including the ten digit options and a value-less `-D` (uniq.c:515); GNU's English help text (uniq.c:156-215) instead of uucore's localized strings; `--help`/`--version` long-only (GNU's optstring has no `-h`/`-V`); operands unbounded so a third one is GNU's `extra operand`, not clap's error; no `ShortcutValueParser` (argmatch's prefix matching and its diagnostic are the reference's, not clap's) |
| upstream's `handle_obsolete` argument pre-filter | `src/uu/uniq/src/uniq.rs` | **not used** | it concatenates the digit options in the wrong order and never resets after a documented `-f`; `args::scan` replays uniq.c:547-566 instead (measured: `uniq -1 -0` skips ten fields, `uniq -f5 -2` skips two) |
| upstream's `Uniq` struct, its `write_uniq`/`uniq` I/O loop | `src/uu/uniq/src/uniq.rs` | not used | the I/O is the contract's (`StageIo`, `Output`, `TextFormatter`); `run.rs` follows GNU's `check_file` (uniq.c:399-462) with one line held |
| `tests/fixtures/uniq/*` | `tests/fixtures/uniq/` | copied verbatim | the fixtures the ported tests read (`sorted.txt`, `skip-*.txt`, `sorted-zero-terminated.txt`, `locale-fr-schar.txt`, `not-utf8-sequence.txt` and the `.expected` files) |

## Excluded upstream tests

`cargo xtask uutils-tests uniq` counts 37 upstream tests: 35 are ported into
`tests/uutils.rs` under their upstream names, 2 are excluded here.

| Test | Reason |
|---|---|
| `test_stdin_w1_multibyte` | upstream-vs-GNU difference, proven. It asserts that `-w1` in `en_US.UTF-8` keeps both `à` and `á`, i.e. that `-w` counts CHARACTERS. GNU counts bytes (`find_field` adds `MIN (skip_chars, size - i)` to a `char *`, uniq.c:255-279; `different` truncates both lengths to `check_chars` bytes, uniq.c:283-288), and the reference answers `à` alone — measured pair in NOTES.md. Our port follows the reference, so this test's expectation is wrong for us; the same behaviour in the C locale is ported as `test_c_locale_counts_bytes`, and `-w` over the UTF-8 corpus is in the gnu-diff matrix (`utf8-multibyte`, `invalid-utf8`) |
| `test_stdin_skip_invalid_fields_obsolete` | upstream-vs-GNU difference, proven. It asserts clap's `error: unexpected argument '-q' found` for `-5q`; the reference reads `-5` as the obsolete skip-fields and then `q` as an option, answering `uniq: invalid option -- 'q'` + the `Try` line, exit 1 (measured, `cargo xtask gnu-run uniq -- -5q`). Pinned instead as a golden: `uniq-err-usage` covers the unknown option, and the digit path itself is ported (`test_stdin_skip_2_fields_obsolete`, `test_stdin_skip_21_fields_obsolete`) plus unit-tested (`args::tests::the_obsolete_digit`) |

## Upstream bugs found

1. **The field separator.** `src/uu/uniq/src/uniq.rs` treats a field separator as
   `u8::is_ascii_whitespace`, which includes `\r`, `\v` and `\f`. GNU's `field_sep`
   (`src/system.h:159-163`) is `isblank (ch) || ch == '\n'` — a blank is a space or a TAB,
   plus the newline. Measured with the reference: `printf 'a b c\na\vb c\n' | uniq -f1`
   prints BOTH lines — with GNU's rule the second line's first field is `a\vb`, so its key
   is ` c` while the first line's key is ` b c`. With upstream's rule `\v` would end the
   first field there too, the two keys would be equal, and one line would be printed. The
   port uses GNU's test (`upstream/mod.rs`, `field_sep`), and the unit test
   `upstream::tests::a_newline_separates_fields_under_dash_z` pins it.
2. **`-w` counts characters in a UTF-8 locale.** Same measurement as the excluded test
   above: `printf 'à\ná\n' | uniq -w1` prints `à` alone (the two lines share their first
   BYTE), while upstream's `char_prefix_len` would keep both. The port counts bytes, as
   `uniq.c` does.
