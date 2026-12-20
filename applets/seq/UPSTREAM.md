# `seq` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/seq` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/seq`)

The number value model (`ExtendedBigDecimal`, `BigDecimal`, `BigUint` in `uucore`) and the
output formatter (`uucore::format`) live behind crates an applet may not depend on, so
`seq`'s numbers are our own exact decimals (`src/dec.rs`, `src/num.rs`) and its `printf`
is our own (`src/numfmt.rs`). Everything that is *algorithm* rather than arithmetic is
copied: the operand grammar, the precision/width derivation, the stop condition, the
sequence loop, and the integer fast path.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `fast_inc`, `fast_inc_one` | `src/uucore/src/lib/features/fast_inc.rs` | verbatim | pure string arithmetic, no I/O, no dependencies; only the test module's `use` lines changed, and upstream's two doc examples are `ignore`d code blocks instead of doctests because `crate::upstream` is private to this applet (their calls are covered verbatim by `test_fast_inc_*`) |
| `PreciseNumber` (struct, `new`, `one`, `is_zero`) | `src/uu/seq/src/number.rs` | adapted | the struct and its documentation are upstream's; `ExtendedBigDecimal` (which is `bigdecimal`-based) becomes our [`Num`](src/num.rs) and `num_traits::Zero` a plain method |
| `compute_num_digits` | `src/uu/seq/src/numberparse.rs` | adapted | it works on the operand *text* — that is what decides the default precision (spec card §7.2) and the `-w` width — so no value type is involved beyond the argument. One added rule: an infinite operand answers 0 integral and 0 fractional digits, which is what GNU does; see "Upstream bugs found" |
| `parse_operand` (upstream's `impl FromStr for PreciseNumber`) | `src/uu/seq/src/numberparse.rs` | adapted | same entry point, same error type (`ParseNumberError`), same "the whole operand must match" rule |
| `extended_parse`, `parse_digits`, `parse_exponent`, `parse_special_value`, `construct_extended_big_decimal` | `src/uucore/src/lib/features/parser/num_parser.rs` | fresh, same grammar | upstream's is generic over `BigDecimal`/`BigInt`; ours builds [`Dec`](src/dec.rs). Kept the accept/reject set and the C99 hex-float rule (a `p` exponent counts powers of **2**, each fractional hex digit 2⁻⁴ — upstream's `// Confusingly, exponent is in base 2` comment). `HUGE_EXP10`/`LDBL_MAX_*` reproduce what GNU's `strtold` accepts: see `long_double_range_matches_gnu` |
| `select_precision` | `src/uu/seq/src/seq.rs` | verbatim | pure |
| the `-w` padding block of `uumain` → `equal_width_padding` | `src/uu/seq/src/seq.rs` | **adapted** | the width is `MAX (first, last)` only, not of all three operands — see "Upstream bugs found" 5. Kept the saturating add that upstream added for astronomical exponents, and the increment's argument (unused, marked `_increment`) because the block is handed all three: what the increment contributes is its *precision*, which arrives through `select_precision` |
| `done_printing` | `src/uu/seq/src/seq.rs` | adapted | same condition; `PartialOrd`/`Zero` from `num_traits` become [`Num::cmp_num`](src/num.rs) / [`Num::zero`] |
| the loop of `print_seq` → `SeqValues` | `src/uu/seq/src/seq.rs` | adapted | the value iteration only. Writing (a `BufWriter` on `stdout`) stays in `src/run.rs`, where the separator is the text formatter's job and `Flow::Stop` / `ctx.cancelled()` can end the sequence (04 §9, spec card §7.7) |
| `fast_allowed` + its `to_biguint` test → `fast_path_range`, `fast_int` | `src/uu/seq/src/seq.rs` | adapted | same rule (precision 0, non-negative integers, increment in a machine word), expressed as a test on [`Num`](src/num.rs); `-0` keeps upstream's exclusion so its sign survives to the output (`test_preserve_negative_zero_start`) |
| `loop_cnt` in `fast_print_seq` → `fast_count` | `src/uu/seq/src/seq.rs` | adapted | `(last - first) / increment + 1` with the same saturation at `u64::MAX` |
| `BigUint` in `fast_print_seq` → `FastInt` | `src/uu/seq/src/seq.rs` | adapted | decimal digits held directly, which is what `fast_inc` works on |
| `SeqError::{NoArguments, ZeroIncrement, ParseError, FormatAndEqualWidth}` | `src/uu/seq/src/error.rs` | fresh (in `src/args.rs`) | the messages are GNU's, not upstream's, and they are produced where the core formats usage errors (04 §2) |
| `diagnostics.rs`, `split_short_args_with_value`, `main.rs` | `src/uu/seq/src/` | not used | `-f%q`-style diagnostics need upstream's diagnostic renderer; the short-arg splitting is a clap workaround (our `args.rs` splits them itself) and `main.rs` is the standalone binary's `main` |
| `uu_app()` | `src/uu/seq/src/seq.rs` | adapted (in `src/args.rs`) | 08 §1.1 approach 3 |
| `print_seq`, `fast_print_seq` (the writing) | `src/uu/seq/src/seq.rs` | adapted (in `src/run.rs`) | `stdout`/`BufWriter` → `io.out()`; the separator/terminator become the formatter's separators |
| `ExtendedBigDecimal`, `BigRational` arithmetic | `src/uucore/src/lib/features/extendedbigdecimal.rs` | fresh ([`src/num.rs`](src/num.rs), [`src/dec.rs`](src/dec.rs)) | built on `bigdecimal`/`num-bigint`/`num-traits`, which an applet may not take (04 §1, spec card §11). Ours is exact base-10 digit arithmetic over the same value set (finite decimals, ±inf, and a NaN that only arithmetic produces) |
| `Format<num_format::Float>` (`spec.rs`, `num_format.rs` in `uucore`) | `src/uucore/src/lib/features/format/` | fresh ([`src/numfmt.rs`](src/numfmt.rs)) | ~4000 lines generic over `ExtendedBigDecimal` and tied to `uucore`'s quoting/localization; ours implements the same `printf` rules (`f`/`e`/`g`/`a`, flags, width, precision, round-half-even) over exact decimals. Every rule pinned against GNU 9.4 in `numfmt.rs`'s tests and `tests/gnu-diff.yaml` |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_terminator_non_utf8` | `-t/--terminator` is not a GNU coreutils 9.4 option (its `--help` lists only `-f`, `-s`, `-w`), so it is out of scope for this applet (spec card §2/§3, NOTES.md). `seq -t ! 1 3` is `invalid option -- 't'` on both sides — golden case `seq-err-t-is-not-an-option`; the non-UTF-8 *separator* half of that idea is ported as `test_separator_non_utf8`. |
| `test_sigpipe_ignored_reports_write_error` | Upstream runs `seq` under `trap '' PIPE` and requires `seq: write error: Broken pipe` with exit 1 — what GNU does when the caller ignored SIGPIPE. The core reports a stdout whose reader went away as status 141 whatever the inherited disposition is (04 §9, `finish_run` in `gvnix-applet-api`), because a Rust process is not killed by SIGPIPE; that is one rule for every applet, not a `seq` one, and it is recorded in NOTES.md "Known differences from GNU" 3. What the test is really for — an endless sequence ending because the reader stopped — is covered in-process by `seq-early-close` and `seq-cancel` (pipeline suite) and by `test_infinite_sequence` below. |
| `test_snippet_points_at_the_failing_conversion` | Needs upstream's diagnostic renderer (`src/uu/seq/src/diagnostics.rs`, "not used" row above): the expected text is a boxed snippet with a `Help:` line, which only appears when stderr is a terminal. Our reports are the plain GNU lines; the ported `test_plain_message_when_stderr_is_a_pipe` pins them. |
| `test_snippet_points_inside_a_glued_short_option` | same — and the `-f%q` argv rewriting it exercises is what our `args.rs::scan` does itself, in option position only (NOTES.md, "The option front end is in the applet"). |
| `test_snippet_underlines_a_format_with_no_directive` | same |

All 73 remaining upstream tests in `tests/by-util/test_seq.rs` are ported to
`tests/uutils.rs` with their upstream names and pass (`cargo xtask uutils-tests seq` →
"78 upstream tests, 73 ported, 5 excluded, 0 unaccounted"). One of the 73,
`test_parse_valid_hexadecimal_float_format_issues`, stays `#[ignore]`d — upstream ignores
it too, and the reason is its own comment; see "Adapted upstream tests".

## Adapted upstream tests

Ported tests whose text or attributes changed; each change is marked `// gvnix:` in the file.

| Test | Change | Why |
|---|---|---|
| `test_format_extreme_exponent_does_not_overflow`, `test_equal_width_huge_exponent_does_not_overflow`, `test_hex_rejects_sign_after_identifier`, `test_hex_identifier_in_wrong_place`, `test_rejects_nan`, `test_rejects_non_floats`, `test_invalid_float`, `test_width_invalid_float`, `test_trailing_whitespace_error`, `test_parse_error_float`, `test_parse_error_hex`, `test_invalid_float_point_fail_properly`, `test_invalid_zero_increment_value`, `test_invalid_format`, `test_plain_message_when_stderr_is_a_pipe` | `'x'` → `‘x’` in the expected message | GNU coreutils 9.4 quotes an operand with U+2018/U+2019 in a UTF-8 locale (recorded with `cargo xtask gnu-run seq -- …` and in `tests/golden/errors.yaml`); upstream's tests carry ASCII quotes — the same difference as in `sleep`'s ports |
| `test_separator_and_terminator`, `test_separator_and_terminator_floats` | the `-t` cases and the `-t` part of the expected text are dropped; the `-s` cases are kept unchanged | GNU 9.4 has no `--terminator` (see "Excluded upstream tests") |
| `test_infinite_sequence` | `#[rstest] #[case…]` table → explicit loop; `signal_name_is("PIPE")` → `code_is(141)` on unix | no `rstest` dev-dependency (04 §1); the core exits with 141 itself instead of dying of the signal (04 §9). Same exit status, and the expected first bytes are unchanged |
| `test_format_precision_too_large` | `stderr_contains("invalid precision")` → `stderr_contains("write error: Value too large for defined data type")` | GNU parses `%.18446744073709551615e` and only fails at print time, where glibc answers `EOVERFLOW` for a field width above `INT_MAX`; the report is a write error, exit 1, no output ("Upstream bugs found" 2; the same message is recorded for `%.2147483648f` in the golden case `seq-err-format-field-too-large`) |
| `test_plain_message_when_stderr_is_a_pipe` | `stderr_is("seq: %5.2c: invalid conversion specification")` → `stderr_only("seq: format ‘%5.2c’ has unknown %c directive")` | upstream's wording is its own; GNU's is this one (recorded: `cargo xtask gnu-run seq -- -f %5.2c 1 3`). The test's point — no snippet or colour when stderr is not a terminal — is unchanged |
| `test_hex_big_number` | kept **upstream's** expectation, which is also ours, with a comment naming GNU's answer | the one ported test where GNU is the imprecise side: `strtold` rounds 2^128-1 to 2^128, so GNU prints a single line. NOTES.md "Known differences from GNU" 1 |
| `test_parse_valid_hexadecimal_float_format_issues` | stays `#[ignore = ""]`, with our reason added to upstream's | same root cause: GNU adds 1 in a `long double`, which rounds `0xa.a9p-30 + 1` to exactly 1 and so prints a second row; the exact decimal stops at the bound. Upstream's own file ignores this test |

## Upstream bugs found

Differences between the vendored upstream and the pinned GNU coreutils 9.4, each proven by
running GNU (`cargo xtask gnu-run seq -- …`). Nothing here is a bug in *our* copy: we
follow GNU.

1. `compute_num_digits` counts the *letters* of an infinite operand: `"inf"` comes out with
   three integral digits, so `seq -w 1 inf` prints `001`, `002`… where GNU prints `1`, `2`…
   (GNU's `compute_min_width`/`num_fractional_digits` answer 0 for anything that is not a
   fixed-point decimal). Pinned by the golden case `seq-w-infinite-increment`; our copy
   returns zeros for `Num::Infinity` before the text counting, and the `inf` cases added to
   `test_num_integral_digits`/`test_num_fractional_digits` in `src/upstream/numberparse.rs`
   keep the rule.
2. **A field width above `INT_MAX` is an invalid format, not a write error.** Upstream
   rejects `%.18446744073709551615e` while parsing the format string
   (`invalid precision`); GNU parses it, and `printf`-ing into it fails with
   `EOVERFLOW`, so GNU writes `seq: write error: Value too large for defined data type`
   and exits 1. Same exit code and no output on either side, different words. We match
   GNU (the field-width limit is `MAX_PRINTF_FIELD` in `src/numfmt.rs`, reported through
   the error port in `src/run.rs`); golden `seq-err-format-field-too-large`, ported test
   `test_format_precision_too_large`.
3. **An endless sequence and an ignored SIGPIPE.** GNU dies of SIGPIPE (141) in the normal
   case and prints `seq: write error: Broken pipe` (exit 1) when the caller ignored the
   signal; the core always gives 141. Excluded test
   `test_sigpipe_ignored_reports_write_error`, adapted `test_infinite_sequence`.
4. Not a difference, but the trap that decided two copies: upstream's `seq` path for
   hexadecimal operands keeps `num_fractional_digits = None` so precision falls back to
   `%g`, and GNU does the same (`test_precision_corner_cases`, `test_auto_precision`,
   `test_equalize_widths_corner_cases` all pass with our copy). The hexadecimal `p`
   exponent base, the `-0` fast-path exclusion, and the saturating add in the `-w`
   padding are all handled correctly upstream; our copies keep them.
5. **`-w` counts the increment's integer digits.** Upstream's padding block takes
   `first.num_integral_digits.max(increment.num_integral_digits).max(last…)`; GNU's
   `get_default_format` takes `MAX (first_width, last_width)` and lets the step raise only
   the precision (`int prec = MAX (first.precision, step.precision);`, then
   `size_t width = MAX (first_width, last_width);` — coreutils 9.4 `src/seq.c:367` and
   `src/seq.c:373-383`). Measured against the reference:

   | Arguments | GNU 9.4 | upstream's rule (and our copy before the fix) |
   |---|---|---|
   | `seq -w 1 124 11` | `01` | `001` |
   | `seq -w 8 -1 0` | `8 7 6 5 4 3 2 1 0` | `08 07 06 05 04 03 02 01 00` |
   | `seq -w 0 182 7` | `0` | `000` |
   | `seq -w 2.0 -18 -2` | `02.0` | `002.0` |
   | `seq -w -4 18446744073709551616 5.` | `-4` | `-0000000000000000004` |

   uutils 0.12.0 (the vendored tag) has the same rule, so this is a difference from the
   upstream copy rather than a mistake in our transcription of it. Fixed in
   `src/upstream/seq.rs::equal_width_padding`, marked `// gvnix:` at the line that changed and
   named in its doc comment with the two `seq.c` lines. The three `.`-adjustment lines of
   `get_default_format` (`src/seq.c:377-382`) need no counterpart in our copy:
   `num_integral_digits` never counts the point, and the width adds a point and the shared
   precision's digits exactly when that precision is non-zero. Three cases where those lines
   would have mattered, all read from the reference: `seq -w 1. 1 2` → `1 2` (a trailing
   point costs no column), `seq -w -- -.5 1 .5` → `-0.5 00.5` (a leading one gains the `0`
   GNU prints), `seq -w 1 0.0025 1.005` → `1.0000 1.0025 1.0050` (width 6 from first/last,
   precision 4 from the step). The first two are matrix rows; the third is not, because an
   accumulating non-dyadic step against its own bound is the rounding class that file's header
   excludes — its width is pinned in `equal_width_widens_to_first_and_last_only` instead.
   Pinned by 15 new rows in `tests/gnu-diff.yaml` (every one read from the reference, none
   written by hand), by `upstream::seq::tests::equal_width_widens_to_first_and_last_only` at
   the function, and by `run::tests::equal_width_pads_to_the_ends_not_to_the_step` through
   the whole stage.
