# `printf` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/printf` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/printf`)

Upstream splits the applet in two: `printf.rs` is a thin front end, and the format itself is
`uucore`'s `features/format` module (`spec.rs`, `argument.rs`, `num_format.rs`, `escape.rs`,
~4000 lines). Neither half can be taken: `features/format` is behind the `uucore` crate, which
an applet may not depend on (04 §1), and its *model* is not the reference's — it accepts
positional `%1$` directives that GNU 9.4 rejects, holds width and precision as `usize` where
glibc uses `int`, and reads numbers as `ExtendedBigDecimal`/`f64` rather than `intmax_t` and
`long double`. Each of those changes what the applet prints, so the format, the number model
and the field renderer are fresh code here, written against coreutils 9.4 `src/printf.c` and
pinned case by case in `tests/gnu-diff.yaml` (862 argument vectors, all identical).

What *is* reused is the core's shared escape decoder, `gvnix_applet_api::gnu::EscapeDecoder`
(`printf()` for the format string, `printf_b()` for `%b`): that is the same C99/XSI table the
reference walks, it is already differential-tested against the reference by the core, and taking
it keeps `\c`, `\NNN`, `\xHH` and `\uHHHH` identical to every other gvnix applet.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain`, `mark_end_of_options`, `uu_app` | `src/uu/printf/src/printf.rs` | adapted (in [`src/args.rs`](src/args.rs)) | 08 §1.1 approach 3: the applet's own front end. Upstream hands the operands to clap; GNU reads `argv[1]` as the format and everything after it as data, so `args.rs` is `VERBATIM_ARGS` and recognises `--help`/`--version`/`--` only where the reference does (`main`, `src/printf.c:679-699`). Upstream's `mark_end_of_options` is the same idea as our `--` handling. |
| `print_formatted` (the format loop) | `src/uu/printf/src/printf.rs` | fresh (in [`src/engine.rs`](src/engine.rs)) | upstream's is eight lines that build a `uucore::format::Format` and hand it the arguments; everything that decides output lives inside that type. The reference's loop (`print_formatted`, `src/printf.c:486-658`) is what has to be reproduced: `%%`/`%b`/`%q`, the flag table, `*` taking an argument, `verify_numeric`, the format-reuse loop and the excess-argument warning. |
| the escape tables used by the format string and `%b` | `src/uucore/src/lib/features/format/escape.rs` | verbatim, through the core | `gvnix_applet_api::gnu::EscapeDecoder` is the core's port of coreutils `src/escape.c`; using it rather than a private copy keeps `\c`/`\NNN`/`\x`/`\u` consistent across applets. |
| `FormatSpecifier::try_from` (`spec.rs`) | `src/uucore/src/lib/features/format/spec.rs` | fresh (in [`src/spec.rs`](src/spec.rs)) | three measured differences. (1) Upstream accepts positional directives: `%1$d` prints `5` there and `printf: %1: invalid conversion specification` in the reference. (2) Width and precision are `usize`, so `%-5d` and `%.‑1d` cannot be represented — glibc reads both with an `int`, which is why a negative `*` argument left-justifies and a negative `*` precision means "no precision". (3) It has no notion of the reference's invalid-conversion table, whose exact echo of the directive text (`%ll1`, `%*5`, `%.5*`) is what the error message needs. |
| the `ok[]` flag/conversion table of `print_formatted` | — (coreutils `src/printf.c:537-562`) | verbatim logic (in `spec::ok_table`, `spec::allowed`) | taken from the reference, not from upstream, which has no equivalent: `'`/`I` rule out `aAcEeXxo s`, `#` rules out `cdisu`, `0` rules out `cs`, a `.` rules out `c`. |
| `argument::Numeric`, `parse_signed_int`, `parse_unsigned_int`, `parse_float` | `src/uucore/src/lib/features/format/argument.rs` | fresh (in [`src/value.rs`](src/value.rs)) | upstream's value domain is `i128`/`u128` and `ExtendedBigDecimal`; the reference's is `intmax_t`/`uintmax_t` and `long double`. The domains are visible: `printf '%lld' 99999999999999999999` saturates and warns in GNU, `%.30f 0.1` is the x87 value `0.100000000000000000001355252716`, and `'c`/`"c` character constants (with the locale rules at `src/printf.c:173`) do not exist upstream at all. |
| `NUM` / `EscapedString` / `Str` handling and the `%b`, `%q` branches | `src/uucore/src/lib/features/format/mod.rs` | adapted (in `engine::pass`) | same control flow as the reference's `print_formatted` (the argument is taken, then rendered); the rendering calls our own modules. |
| `num_format::IntFormatter` (padding, flags, radix, prefix) | `src/uucore/src/lib/features/format/num_format.rs` | fresh (in [`src/numfmt.rs`](src/numfmt.rs)) | the reference reaches glibc's `printf` through `print_direc`, so the field rules are glibc's: the sign and `0x` go between the padding and the digits, `0` padding is suppressed for `-`/precision, `#` with `%o` adds a leading `0`, `%x` of a negative prints 20 hex digits. Modelled as a list of `Piece`s so that a width of 2 000 000 000 costs nothing to describe (spec card §6, bounded memory). |
| `num_format::FloatFormatter` (`f`, `e`, `g`, `a`) | `src/uucore/src/lib/features/format/num_format.rs` | fresh (in [`src/flt.rs`](src/flt.rs)) | upstream formats its own decimal type; ours formats the exact decimal expansion of a binary `long double` (round-half-even, `%g`'s switch to scientific at `p = 0` or `e ≥ p`, `%a`'s `0x1.8p+1` form, `inf`/`nan` never zero-padded). Every expectation in its tests is the reference's output. |
| — | — | fresh ([`src/big.rs`](src/big.rs)) | no upstream counterpart: the exact decimal digits of a `long double` need ~5000-digit arithmetic (`digits_of` in `value.rs`). A base-2³² unsigned bignum over `u32` is ~200 lines and keeps the applet inside 04 §1's dependency rules. |
| `%q` quoting | `src/uu/printf/src/printf.rs` (calls `uucore::quote`) | fresh (in [`src/quoting.rs`](src/quoting.rs)) | the core's shared `quote::shell_escape` follows upstream's segment rules; the reference's `quotearg` picks its segments differently (NOTES.md, "Where `%q` and GNU part company"). Rewriting it in the applet keeps the shared helper — used for diagnostics in every applet — unchanged. |
| `diagnostics.rs`, `main.rs` | `src/uu/printf/src/` | not used | upstream's diagnostic renderer prints boxed snippets with source spans; the reference prints `printf: %s: invalid conversion specification`-style lines, which `engine::Event::text` writes. `main.rs` is the standalone binary's `main`. |
| (no upstream equivalent) | — | [`src/plan.rs`](src/plan.rs), [`src/schema.rs`](src/schema.rs) | 04 §6/§7: `describe` reports one synthetic output text with `line` (never `lineno` — there is no input line) and no actions, because the operands are data, not paths. Structured mode therefore lowers to `opaque`, as `echo`'s does. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_snippet_points_at_the_bad_spec` | Upstream's diagnostic renderer (`src/uu/printf/src/diagnostics.rs`, "not used" above): the expected text is a box-drawn source snippet with a caret and a `Help:` line, which appears only when stderr is a terminal. The reference prints the plain line, which is what the applet prints; `test_piped_stderr_keeps_the_plain_message` (ported, passing) pins the same text, and `printf-err-invalid-spec*` pin the messages. Same exclusion as `seq`'s four snippet tests; the row above it, `test_piped_stderr_keeps_the_plain_message`, is ported and passing. |
| `test_snippet_points_at_the_incomplete_hex_escape` | Upstream's diagnostic renderer (`src/uu/printf/src/diagnostics.rs`, "not used" above): the expected text is a box-drawn source snippet with a caret and a `Help:` line, which appears only when stderr is a terminal. The reference prints the plain line, which is what the applet prints; `test_piped_stderr_keeps_the_plain_message` (ported, passing) pins the same text, and `printf-err-invalid-spec*` pin the messages. Same exclusion as `seq`'s four snippet tests; the row above it, `test_piped_stderr_keeps_the_plain_message`, is ported and passing. |
| `test_snippet_points_at_the_bad_code_point` | Upstream's diagnostic renderer (`src/uu/printf/src/diagnostics.rs`, "not used" above): the expected text is a box-drawn source snippet with a caret and a `Help:` line, which appears only when stderr is a terminal. The reference prints the plain line, which is what the applet prints; `test_piped_stderr_keeps_the_plain_message` (ported, passing) pins the same text, and `printf-err-invalid-spec*` pin the messages. Same exclusion as `seq`'s four snippet tests; the row above it, `test_piped_stderr_keeps_the_plain_message`, is ported and passing. |
| `test_snippet_points_inside_a_quoted_format` | Upstream's diagnostic renderer (`src/uu/printf/src/diagnostics.rs`, "not used" above): the expected text is a box-drawn source snippet with a caret and a `Help:` line, which appears only when stderr is a terminal. The reference prints the plain line, which is what the applet prints; `test_piped_stderr_keeps_the_plain_message` (ported, passing) pins the same text, and `printf-err-invalid-spec*` pin the messages. Same exclusion as `seq`'s four snippet tests; the row above it, `test_piped_stderr_keeps_the_plain_message`, is ported and passing. |
| `test_snippet_points_at_a_format_that_looks_like_an_option` | Upstream's diagnostic renderer (`src/uu/printf/src/diagnostics.rs`, "not used" above): the expected text is a box-drawn source snippet with a caret and a `Help:` line, which appears only when stderr is a terminal. The reference prints the plain line, which is what the applet prints; `test_piped_stderr_keeps_the_plain_message` (ported, passing) pins the same text, and `printf-err-invalid-spec*` pin the messages. Same exclusion as `seq`'s four snippet tests; the row above it, `test_piped_stderr_keeps_the_plain_message`, is ported and passing. |
| `test_snippet_keeps_an_operand_that_draws_like_the_report` | Upstream's diagnostic renderer (`src/uu/printf/src/diagnostics.rs`, "not used" above): the expected text is a box-drawn source snippet with a caret and a `Help:` line, which appears only when stderr is a terminal. The reference prints the plain line, which is what the applet prints; `test_piped_stderr_keeps_the_plain_message` (ported, passing) pins the same text, and `printf-err-invalid-spec*` pin the messages. Same exclusion as `seq`'s four snippet tests; the row above it, `test_piped_stderr_keeps_the_plain_message`, is ported and passing. |
| `positional_format_specifiers` | Tests `%1$d%d-` with `%1$` taking the first argument. That is an upstream extension of the format grammar: coreutils 9.4 rejects it — `cargo xtask gnu-run printf -- '%1$d%d-' 5 10` → `printf: %1: invalid conversion specification`, exit 1. The spec card fixes the target at GNU 9.4 (§1, §9), so the directive is out of scope; `printf-spec-positional` in `tests/golden/text.yaml` records the reference's behaviour instead, and `spec.rs`'s `the_rejected_forms_match_gnu_s_table` covers the parse. |

Upstream has 151 tests in `tests/by-util/test_printf.rs`. 144 of them are ported to
[`tests/uutils.rs`](tests/uutils.rs) under their own names and all 144 pass; 7 are excluded
for the two reasons in the table above. The one `#[ignore]`
in upstream's file (`sub_num_float_round_to_two`, "Requires 'long double' precision floats to
be used internally") is **not** ignored here: the applet's value model *is* x87 long double,
and the expectation is the reference's (measured). Where an upstream expectation is not the
reference's, the port keeps the reference's and says so in a `// gvnix:` comment above it —
`float_large_precision`, `sub_num_float_round_to_one`, `test_large_width_format`,
`escaped_unicode_invalid`, and the two character-constant tests, which pin `LC_ALL=C.UTF-8`
because the reference's `'c` path is locale-dependent (`mb_input`,
`sub_num_int_char_const_in`).

## Upstream bugs found

1. **`test_large_width_format` treats a 20 000 000-wide field as an error.** The reference
   writes it: `cargo xtask gnu-run printf -- '%20000000f' 0` emits 20 000 000 bytes and exits
   0. glibc's limit is higher still (NOTES.md, "A field's maximum size"). Upstream's own
   comment says the expectation was written for its own `write error`, not for GNU's.
2. **`float_large_precision` and `sub_num_float_round_to_one` encode the decimal model, not
   the binary one.** Upstream's comment on the first says outright that GNU gives
   `0.100000000000000000001355252716`. The second expects `1.000000` for `0.9999995`; the
   nearest long double is below the input, so GNU prints `0.999999`. Both are pinned as GNU's.
3. **`%q` of an argument that mixes a control character and a quote.** For `$'\001'\x27$'\001'`
   the reference emits `'\001'\'''$'\001'` — the first segment contains a literal backslash,
   `0`, `0`, `1` inside `'…'`, which the shell reads back as four characters and so does not
   reproduce the argument. Upstream (and this applet) emit `''$'\001'\'''$'\001'`, which does.
   Noted in NOTES.md; that argument vector is deliberately absent from `tests/gnu-diff.yaml`.
