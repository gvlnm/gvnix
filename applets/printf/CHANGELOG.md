# `printf` changelog

## 0.1.0 — unreleased

- First implementation (M2). Formats text the way GNU coreutils 9.4 does: the operand
  grammar (`VERBATIM_ARGS`, `--help`/`--version` only where the reference looks for them,
  `--`, a missing operand as a usage error), the format string's own escapes (`\a \b \e \f
  \n \r \t \v \\`, `\NNN`, `\xHH`, `\uHHHH`/`\UHHHHHHHH`, `\<newline>`, and `\c` ending the
  whole run), the format reused over the remaining arguments, `%s`, `%c`, `%%`, `%b` and
  `%q`, and the conversions `%d %i %o %u %x %X` over `intmax_t`/`uintmax_t` and `%a %e %f
  %g` and their uppercase forms over `long double` — flags `-`, `+`, space, `0`, `#`, `'`,
  `I`, `*` widths and precisions taken from arguments, length modifiers read and discarded,
  precision rules, round-half-even, and the invalid-conversion table, whose message echoes
  the directive as far as it parsed (`%ll1`, `%*5`, `%.5*`, `%+b`).
- The numeric model is ours and it is x87 80-bit (`src/value.rs`, `src/big.rs`), because
  that is what `strtold` and `%Lf` mean on the reference: `%.30f 0.1` prints the binary
  value (`0.100000000000000000001355252716`), `one is %f 0.9999995` prints `0.999999`, and
  `1e20000` is `inf` with a range report. Exact decimal expansion of a binary value (a
  base-2³² bignum) is also what makes `%a` exact and `%g`'s shortest form reachable.
  Upstream's `uucore::format` is not a reusable dependency here (04 §1) and models none of
  this — per item: `UPSTREAM.md`.
- Fields are described as pieces (`src/numfmt.rs`: bytes, or "this character, n more
  times"), never built in memory, so a width of two billion costs a dozen bytes; the glibc
  limit at which the reference starts failing is reproduced exactly (`MAX_FIELD =
  2_147_483_645`, measured on both sides of it).
- `%q` is the reference's `quotearg` segment model (`src/quoting.rs`) rather than the core's
  shared shell-escape helper, whose rules (upstream's) differ around a single quote next to
  a character that needs `$'…'`. Measured rules for when the double-quote form is used,
  including `#`/`~`/`{`/`}` position sensitivity, are in `NOTES.md`; one shape, where GNU's
  own output does not read back as its argument, is recorded as a known difference.
- Tests: 36 unit tests across the modules; 889 argument vectors in `tests/gnu-diff.yaml`,
  all identical to the reference; 66 golden cases across text/errors/pipeline/structured,
  recorded from GNU; and 150 of upstream's 151 tests in `tests/by-util/test_printf.rs`
  ported under their own names, all passing (upstream's one `#[ignore]` is not ignored
  here, because its reason — "requires long double" — does not apply). The excluded test is
  `positional_format_specifiers`: `%1$` is an upstream extension GNU 9.4 rejects, and
  `printf-spec-positional` records the reference's answer instead.
