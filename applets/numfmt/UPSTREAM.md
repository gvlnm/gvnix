# `numfmt` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/numfmt` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/numfmt`, vendored 2026-12-06)

## GNU-derived code

The port translates GNU coreutils 9.4 `src/numfmt.c` directly (docs/08 §2):
`src/ld.rs`, `src/convert.rs`, `src/run.rs`, `src/args.rs` and `src/unit.rs`
carry the header `// Derived from GNU coreutils 9.4 src/numfmt.c, Copyright (C)
Free Software Foundation, Inc., GPL-3.0-or-later.` and the `numfmt.c:NNN` line
references are to that file. The whole applet is GPL-3.0-or-later (as every
gvnix applet is), as GNU's code requires.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| Option table (`--to`, `--from`, `--from-unit`, `--to-unit`, `--round`, `--padding`, `--suffix`, `--grouping`, `-d/--delimiter`, `--field`, `--header`, `--format`, `--invalid`, `-z/--zero-terminated`, `-v/--version`, `-h/--help`, `--debug`) | `src/uu/numfmt/numfmt.rs` (`parse_options` via clap) | fresh | gvnix replays raw argv with a hand-rolled glibc `getopt_long` so validation order, quoting (`‘…’`) and error wording match GNU 9.4, not clap's; `applets/cut/src/args.rs` is the layout template |
| `get_scale_factor`, `get_suffix`, `unit_from_suffix`, `unit_to_umax`, `parse_human_number`, `simple_strtod_float`, `simple_strtod_int`, `simple_round`, `prepare_number` | same file, conversion half | adapted | same digit-accumulation scheme, but the value is carried in a binary x87 80-bit emulation (`crate::ld::Ld`: 64-bit significand, power-of-two exponent) because uutils' `f64` loses the low digits of 19-digit numbers (`999999999999999999` → `1e18` in uutils, exact in GNU's `long double`); rounding happens once per operation, ties to even, as the x87 `FADD`/`FMUL` do |
| `double_to_human`, `human_to_float` | same | adapted | GNU 9.4 prints through a `long double` (18 exact digits); uutils prints through `f64` and drifts on 19-digit inputs. Suffix tables and the `--to-unit` division follow GNU `numfmt.c:733` |
| Field selection (`--field`), `--delimiter` handling | same, plus uutils `uucore` | adapted | GNU's `next_field`/`include_field` semantics (`numfmt.c:1336`), with `field_sep` = `isblank \|\| '\n'` (`system.h:163`) |
| `--format` parsing | same | fresh | GNU's directive grammar (`[0][-][N][.][N][']f`), including `strtol` width overflow and the C `printf` width semantics, is written from `numfmt.c:1053`; uutils' own parser differs in error text and in treating `%.Nf` with `N > 16` as clamped instead of an error |
| Tests | `tests/by-util/test_numfmt.rs` | adapted | 150 of 192 fns ported under their upstream names into `tests/uutils.rs`; where a uutils expectation encodes uutils' own behaviour (f64 precision, clap errors, diagnostics snippets) the GNU 9.4 expectation is asserted instead with a `// gvnix:` note, or the test is excluded below |

## Excluded upstream tests

Each row names the measurement that excludes it (`numfmt` is the container's GNU
coreutils 9.4, run with `LC_ALL=C.UTF-8`, the gvnix-test default locale).

| Test | Reason |
|---|---|
| `test_snippet_blames_the_suffix_not_the_zero_in_a_unit_size` | uutils' own diagnostic feature: the test sits under `#[cfg(all(feature = "feat_diagnostics", not(wasi_runner)))]` and asserts uutils' terminal-sim caret snippets (`╭─[ numfmt:1:18 ]`). GNU 9.4 has no diagnostic channel — `numfmt --from=0 1K` prints one plain line `invalid unit size: '0'`. The 21 `test_snippet_*` rows and the five `*plain_message*` rows below are all this feature |
| `test_snippet_ignores_an_option_value_with_the_number_text` | same feature gate |
| `test_snippet_ignores_another_option_with_the_same_value` | same feature gate |
| `test_snippet_leaves_the_suffix_out_of_the_bad_conversion` | same feature gate |
| `test_snippet_marks_a_format_without_a_directive` | same feature gate |
| `test_snippet_marks_an_input_that_is_not_a_number` | same feature gate |
| `test_snippet_marks_a_whitespace_only_number` | same feature gate |
| `test_snippet_names_no_conversion_when_the_format_has_none` | same feature gate |
| `test_snippet_points_at_the_bad_directive` | same feature gate |
| `test_snippet_points_at_the_i_a_unit_does_not_take` | same feature gate |
| `test_snippet_points_at_the_inverted_field_range` | same feature gate |
| `test_snippet_points_at_the_stray_percent` | same feature gate |
| `test_snippet_points_at_the_suffix_of_a_bad_number` | same feature gate |
| `test_snippet_points_at_the_zero_field` | same feature gate |
| `test_snippet_says_a_unit_size_cannot_be_zero` | same feature gate |
| `test_snippet_says_auto_belongs_to_from` | same feature gate |
| `test_snippet_says_nothing_about_suffixes_without_a_number` | same feature gate |
| `test_snippet_says_why_a_zero_padding_is_refused` | same feature gate |
| `test_snippet_underlines_a_header_count` | same feature gate |
| `test_snippet_underlines_an_unknown_unit` | same feature gate |
| `test_snippet_underlines_an_unknown_unit_size` | same feature gate |
| `test_snippet_underlines_the_oversized_precision` | same feature gate |
| `test_input_from_stdin_keeps_its_plain_message` | same feature gate |
| `test_a_line_of_fields_keeps_its_plain_message` | same feature gate |
| `test_other_option_errors_keep_their_plain_message` | same feature gate |
| `test_plain_message_when_stderr_is_a_pipe` (both occurrences) | same feature gate |
| `test_unit_separator` | `--unit-separator` is not a GNU 9.4 option: `numfmt --unit-separator=' ' --to=si 1000` answers `unrecognized option '--unit-separator= '`, exit 1 |
| `test_unit_separator_hyphen_leading_as_separate_arg` | same |
| `test_empty_delimiter_multi_char_unit_separator` | same option, plus the `-d ''` semantics below |
| `test_whitespace_mode_parses_custom_unit_separator_inputs` | same |
| `test_empty_delimiter_success` | GNU gives `-d ''` the NUL delimiter (`case 'd'`: empty optarg means NUL, `numfmt.c:1530`), not "no delimiter": `printf '4.0 K\n' \| numfmt -d '' --from=si` → `4000` because the whole line is one NUL-delimited field. Upstream implements a whitespace fallback that GNU does not have; `numfmt -d '' --from=auto '2  '` even reads past the operand (`invalid suffix in input '2  ': 'SHELL=/bin/bash'`) |
| `test_empty_delimiter_whitespace_rejection` | same |
| `test_from_iec_i_without_suffix_are_bytes` | GNU 9.4 refuses a suffixless value for `--from=iec-i`: `numfmt --from=iec-i 1024` → `missing 'i' suffix in input: '1024' (e.g Ki/Mi/Gi)`, exit 2. Upstream parses it as a byte count |
| `test_suffixes` | upstream accepts the lowercase si suffixes `k` and (reprints `K` as `k`); GNU 9.4 refuses them: `numfmt --from=si 1k` → `invalid suffix in input: '1k'`, exit 2 (`valid_suffix`, `numfmt.c:344`) |
| `test_float_precision_greater_than_16bits` | uutils clamps an oversized format precision; GNU 9.4 fails the record: `numfmt --to=iec --format=%.65536f 1` → `numfmt: failed to prepare value '1.000000' for printing`, exit 2 (`numfmt.c:757`) |
| `test_float_precision_greater_than_16bits_without_scaling` | same |
| `test_float_precision_greater_than_16bits_with_suffix` | same |
| `test_non_utf8_delimiter` | upstream accepts a multi-byte delimiter; GNU 9.4 refuses any delimiter longer than one byte: `numfmt --from=si --field=2 -d $'\xa2\xe3' $'1\xa2\xe32K'` → `numfmt: the delimiter must be a single character`, exit 1. A single 0xFF byte is accepted and is covered by the ported suite's sibling tests |
| `test_locale_fr_input_comma` | no French locale exists in the reference image: `locale -a` lists only `C`, `C.utf8`, `en_US.utf8`, `POSIX`. GNU 9.4 silently falls back to C: `LC_ALL=fr_FR.UTF-8 numfmt --to=si 1000` → `1.0K`, so the comma-decimal behaviour under test cannot be observed |
| `test_locale_fr_output` | same |
| `test_locale_fr_rejects_period` | same |

Accounting: 192 upstream `#[test]` fns = 150 ported + 42 excluded
(the duplicated `test_plain_message_when_stderr_is_a_pipe` makes 43 upstream
occurrences covered by 42 names).

## Upstream bugs found

- `src/uu/numfmt/numfmt.rs` rounds scaled conversions through `f64`, so inputs with
  17–19 significant digits lose the tail (`--to=si 999999999999999999` prints
  `1000P` in both, but `--from=none` round-trips are not exact). GNU 9.4 uses a
  `long double` and prints the input back exactly; gvnix follows GNU.
- Upstream's `--field` allows a multi-byte `-d` value; GNU 9.4 requires a single
  byte (see the excluded tests above).
