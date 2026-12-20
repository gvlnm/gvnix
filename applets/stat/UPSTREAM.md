# `stat` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/stat` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/stat`)

The vendored tree is that commit; the reference for every behaviour is GNU coreutils 9.4,
whose source was read from the unpacked reference tree (`src/stat.c`, `lib/…`) and
measured with `cargo xtask gnu-run stat -- …`. Where the two disagree this applet follows
GNU and the difference is listed under "Upstream differences with GNU" below.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Flags` (the printf flag set) | `src/uu/stat/src/stat.rs` | verbatim | pure data |
| `Precision`, `Token` | same | verbatim (the literal becomes one byte) | pure data |
| `Out` (`OutputType`) | same | adapted | its `Str(String)`/`OsStr(&OsString)` become one `Bytes(Vec<u8>)`: a row's `Path`/`Str` value is bytes and is never lossy-converted (04 §7) |
| `format_code_offset` + the flag/width/precision scan (`split_prefix`) | `Stater::process_flags`, `Stater::handle_percent_case` | adapted | scans **bytes**, as GNU's `format_code_offset`/`strspn` does (stat.c:1112-1123); upstream scans `char`s, which shifts the byte offsets GNU reports for a bad directive after a multibyte character and truncates `%<precision>s` by characters. The measurements are under "Upstream differences with GNU" |
| `generate_tokens` | `Stater::generate_tokens` | adapted | same structure; the trailing newline follows GNU's `trailing_delim` (see the bug list), the `\x` escape needs a hex digit to be an escape (stat.c:1216-1241), and an octal escape starts at its first digit (stat.c:1198-1207) |
| `escape_warnings` | `handle_escape_sequences`' `show_warning!` calls | fresh | upstream warns while printing; a row-rendering stage must be able to put the warnings on the error port before the record, so they are collected in one pass over the format. Same messages GNU gives |
| `pad_and_write`, `write_repeat` | `pad_and_write`, `write_padded_bytes`, `write_padding` | adapted | writes to any `W: Write` (the core's `TextWriter`, a `Vec<u8>`) instead of the process's stdout; padding counted in display columns with the core's `mbswidth`, as glibc's printf counts in a UTF-8 locale (measured: `stat -c '[%10n]'` on a 7-character, 8-byte name adds 3 spaces) |
| `print_out`, `pad_number`, `pad_seconds`, `Conv::allowed` | `print_it`, `determine_padding_char`, `print_str`, `print_integer`, `print_unsigned`, `print_unsigned_oct`, `print_unsigned_hex`, `print_timestamp` | adapted | the per-conversion flag set is GNU's `make_format` `allowed_flags` (stat.c:684-712): `%+d` gets no sign and `%010s` pads with spaces because those flags are dropped for that conversion, which upstream models by simply ignoring them. The field is written as head (sign, `#` prefix), precision zeros, digits instead of one string built by `format!` and padded: a width or a precision is an argument, not a reason to allocate (differences 8 and 9) |
| `numeric`, `pad_number`, `pad_seconds`, `sign_prefix`, `group_num` | `print_integer`, `print_unsigned`, `pad_char` (`determine_padding_char`), `group_num` | adapted | printf's `[sign][prefix][zeros][digits]` order with flags and a precision (C99 7.21.6.1); `group_num` is kept verbatim but never runs: gvnix is in the C locale, where glibc's `%'` grouping inserts nothing (measured `stat -c "%'%i"` → no separator) |
| `epoch_sec_text` | `format_timestamp`, `format_scaled_decimal` | fresh (follows GNU) | upstream's `.1X` of a time before the epoch gives `-0.9`, GNU gives `-0.8`; this is `out_epoch_sec`'s arithmetic (stat.c:727-828). It returns the text and, separately, the number of zeros a precision deeper than nanoseconds asks for, so those are written rather than built (see the differences list) |
| `default_format` | `Stater::default_format` | verbatim (the English of the `_()` strings, from GNU's `stat.c:1661-1742` and the `fmt_terse_*` at 186-189) | same strings; ours are read from GNU's source rather than through uucore's i18n |
| `display_permissions_unix`, the `S_I*` constants, `get_file_display` | `src/uucore/src/lib/features/fs.rs` (`mode`, `display_permissions_unix`, `get_file_display`) | verbatim | pure; GNU's side is gnulib `filemodestring` via `human_access` (stat.c:634-640) and they agree |
| `file_type_text` | `pretty_filetype` (`src/uucore/src/lib/features/fsext/mod.rs:769-788`) | adapted | keyed on the row's `kind` name (the formatter sees rows, not mode bits) and, for anything outside the seven types, GNU's bare `"weird file"` (`lib/c-file-type.c:110`); upstream adds an octal number |
| `major`, `minor` | `uucore::fs::{major, minor}` (not in the vendored subset) | not this applet's any more | the split is the **core's**: `gvnix_applet_api::{dev_major, dev_minor}` (`crates/gvnix-sys/src/lib.rs:311-322`, the glibc `gnu_dev_major`/`gnu_dev_minor` of the `major()`/`minor()` macros GNU calls in `system.h`), answered by CONTRACT_REQUEST.md §3 in api-0.65. `src/upstream/mode.rs` no longer carries a copy; `text.rs::the_device_split_is_the_cores` keeps the check against what GNU prints on this machine, and the ported `test_correct_metadata` against `std`'s `MetadataExt` numbers |
| `type_bits` | — | fresh | the row keeps the permission bits in `mode` (the meaning of the shared field name, 04 §3.1) and the type in `kind`; `%f` puts them back together |
| `ScanUtil::scan_num`, `scan_char`, `check_bound`, `char_index_to_byte_index` | `stat.rs` | not used | the byte-based scanner of `format_code_offset` replaces them: the char-index conversions exist only to work around upstream's char scanning |
| `Stater` (`new`, `exec`, `do_stat`, `process_token_files`, `process_token_filesystem`, `find_mount_point`, `populate_mount_list`, `raise_format_error`) | `stat.rs` | adapted (spread over `src/run.rs`, `src/text.rs`, `src/plan.rs`) | the split the contract requires: `run()` fills rows (through `ctx.fs()`/`RunCtx`), `text.rs` renders them, `plan.rs` decides which fields the directives reference. The `Metadata`/`std::fs`/`println!`/`exit` in upstream's versions are all I/O the contract puts in the core |
| `quote_file_name`, `get_quoted_file_name`, `QuotingStyle`, `warn_invalid_quoting_style` | `stat.rs` | fresh (port of gnulib) | quoting is `src/quote.rs`, copied from `applets/ls/src/quote.rs` (gvnix's port of `quotearg_buffer_restyled`): uutils keeps its quoting in `uucore`, a dependency an applet may not take, and the API's `quote_name` has only the message styles. The `QUOTING_STYLE` name list is gnulib's `quoting_style_args` (lib/quotearg.c:77-89) with `ARGMATCH`'s exact-then-prefix matching (measured: `QUOTING_STYLE=c` selects `c`, `shell-es` is ambiguous and warns) |
| `command()` | `uu_app()` | adapted (approach 3) | same option names, help text and order; `--cached` (GNU's, absent upstream) is declared so `--help` lists it and refused by `parse()`; the operands are not `required(true)`, so the missing-operand message is GNU's (`stat: missing operand`) rather than clap's |
| `uumain`, `main.rs` | `stat.rs`, `src/uu/stat/src/main.rs` | not used | the core runs the applet |
| upstream's `#[cfg(test)] mod tests` (`test_scanners`, `test_group_num`, `normal_format`, `printf_format`, `test_format_timestamp`, `test_write_padded_bytes`, `test_print_padding`, `test_quote_file_name`) | `stat.rs` | adapted where ported | these are upstream's unit tests, not `tests/by-util/test_stat.rs`; the equivalents live in `src/upstream/format.rs` / `src/quote.rs` where the code is the same, and were dropped where the code was replaced (the char-based scanner, `format_timestamp`'s rounding) |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_stat_selinux` | `%C` is out of scope (spec card §3) and gvnix has no SELinux support; the golden case `stat-err-percent-c` pins what gvnix answers for a format that names it |
| `test_snippet_points_at_the_failing_directive` | upstream's terminal caret diagnostics (its `feat_diagnostics` feature); GNU writes one line and so do we. The bytes are pinned by the golden cases `stat-bad-directive` and `stat-bad-directive-number` |
| `test_snippet_points_inside_a_printf_format` | same |

`test_terse_fs_format` and `test_fs_format` are ported, but only the fields the core can
supply are asserted (see the `// gvnix:` notes in `tests/uutils.rs` and CONTRACT_REQUEST.md).
`test_plain_message_when_stderr_is_a_pipe` is ported out of upstream's `diagnostics` module
because its assertion is the plain message any non-terminal stderr gets.

## Upstream differences with GNU

Kept as measurements, not from reading upstream's behaviour. GNU 9.4 is both the reference
of the spec card and the tool `--record-from-gnu` records from.

1. **An empty format.** `Stater::new` treats an empty `-c ''`/`--printf ''` as "no format"
   and prints the default block (`stat.rs`, `if format_str.is_empty()`). GNU keeps the
   empty format: `stat -c '' f` prints one newline, `stat --printf '' f` prints nothing
   (`stat.c:1911-1914` sets `format = optarg` and `trailing_delim` unconditionally).
   Measured: `cargo xtask gnu-run stat -- -c '' f` → `\n`.
2. **The newline after a `-c` format.** upstream appends one only when the format does not
   end with a newline. GNU's `print_it` always writes `trailing_delim` (stat.c:1251), so
   `stat -c $'%n\n' f` prints `f\n\n`. Measured.
3. **A `.PRECISION` on a time before the epoch.** `format_timestamp` divides with
   `div_euclid`, which rounds the fraction up: `%.1X` of `1969-12-31 23:59:59.123456789`
   gives `-0.9`. GNU truncates toward zero and prints `-0.8`, `-0.876` for `%.3X`
   (`out_epoch_sec`, stat.c:800-816). Measured with `cargo xtask gnu-run stat -- -c
   '%.1X %.3X %.9X' n`; upstream's own `test_timestamp_format_before_epoch` expects `-0.9`.
4. **The incomplete hex escape.** upstream warns `incomplete hex escape` and prints `x`;
   GNU has no such message: with no hex digit after `\x` the whole `\x` is an ordinary
   escape and `print_esc_char` warns `unrecognized escape '\x'` (stat.c:1216-1241).
5. **An unknown file type in `%F`.** upstream prints `weird file (0170000)`; GNU prints
   `weird file` (`lib/c-file-type.c:110`, reached only for a type the seven macros miss).
6. **A multibyte character before a bad directive.** upstream's char-based scanning can
   shift where it thinks the directive starts; byte-based scanning (GNU's) names the
   directive exactly, which `test_invalid_directive_after_multibyte_char` asserts.
7. **The marks of the `locale`/`clocale` styles, and the quoting of a value in a
   message.** GNU takes them from the run's locale (gnulib's `gettext_quote`,
   lib/quotearg.c:197-231): in a UTF-8 locale the typographic pair, and in a single-byte
   one `'` for `locale` and `"` for `clocale`. upstream uses the typographic pair for both
   styles whatever the locale — which is why its own `test_quoting_style_locale` expects
   `'\''` (the C-locale answer) while its source produces the other one.
8. **A width or precision above `INT_MAX`.** glibc's `read_int` stops counting there and
   the conversion writes nothing; upstream keeps the number and pads. Measured: `stat -c
   'x%2147483648n y' f` → `x y`, `stat -c '[%02147483650d]' f` → `[]`, `stat -c
   '%.99999999999999999999s' f` → nothing, while `%2147483647n` pads to that width. A
   directive stat does not know still prints `?` (`%2147483648q`), because that `?` is
   written by stat and not by printf.
9. **A precision on an integer, and a value of 0.** C99 7.21.6.1: the precision is a
   minimum digit count, and a precision of nothing on a value of 0 prints no digits —
   measured `stat -c '[%.0t] [%.t]' f` → `[] []` for a regular file's major number 0,
   where upstream prints `0`. And a precision makes the `0` flag pad the field with spaces
   (`stat -c '[%08.3D] [%08.6D]' f` → `[   10305] [  010305]`), while with no precision
   the zeros come after the `#` prefix (`%#08D` → `0x010305`, not upstream's `00x10305`).
