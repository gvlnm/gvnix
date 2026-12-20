# `numfmt` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 7) |
| Kind | Transform |
| Input | Either (the NUMBER operands, else standard input) |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/numfmt` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/numfmt`, vendored 2026-12-06) |
| Platforms | portable |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin, read only when no NUMBER is given) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Convert numbers to and from human-readable form (`1500000` ↔ `1.5M`, `1048576` ↔ `1.0Mi`),
in the NUMBER operands or in chosen fields of each input line, leaving the rest of the line
as it is: `df -B1 | numfmt --header --field 2-4 --to=si`. A line filter: one line in, one
line out, streamed.

Template: `applets/cut` (merged; a line filter with cut-style field ranges — reuse its
`upstream/ranges.rs` form for `--field` — and `-d`/`-z`). The size suffix tables are GNU's
own (`K M G T P E Z Y R Q`, pitfall 3), not `gnu::parse_gnu_size` (whose suffix rules are
`head`'s/`du`'s).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/numfmt/`. Reuse is the first choice:
  `options.rs` (the argument model, `--format` parsing), `units.rs`, `format.rs` (suffix
  parsing, scaling, rounding, padding), `errors.rs`; adapt the I/O of `numfmt.rs`. Where it
  differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
  Upstream computes in `f64`; GNU in `long double` (64-bit mantissa): integers up to
  `9999999999999999999` and 19 significant digits print exactly in GNU (pitfall 9), which
  `f64` cannot. Keep the value exact (an integer mantissa + a decimal exponent, `i128`, or
  `num-bigint`) wherever GNU is exact, and reproduce GNU's thresholds and messages.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_numfmt.rs` and
  `tests/fixtures/numfmt/` (GNU's `gnutest_*` and `df_*` files): port every test or exclude
  it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `NUMBER…` | each converted, one per output line; none: read standard input (pitfall 10) |
| `--from=UNIT` | `none` (default), `auto`, `si`, `iec`, `iec-i` (pitfall 3) |
| `--from-unit=N` | the input unit size (a number or a suffix: `1024`, `K`, `Ki`) |
| `--to=UNIT` | `none`, `si`, `iec`, `iec-i` (not `auto`, pitfall 3) |
| `--to-unit=N` | the output unit size |
| `--round=METHOD` | `up`, `down`, `from-zero` (default), `towards-zero`, `nearest` |
| `--suffix=SUFFIX` | appended to output numbers, accepted (optional) on input |
| `--padding=N` | right-align to N (`-N`: left-align); default: automatic (pitfall 6) |
| `--format=FORMAT` | `%[0]['][-][N][.N]f` with literal text around it, `%%` (pitfall 7) |
| `--grouping` | the locale's digit grouping: none in `C`/`POSIX`/`C.UTF-8` (pitfall 7) |
| `--field=FIELDS` | cut-style `N`, `N-`, `N-M`, `-M`, `-`, comma lists (default `1`) |
| `-d, --delimiter=X` | one character instead of whitespace |
| `--header[=N]` | pass the first N lines (default 1) through unconverted |
| `--invalid=MODE` | `abort` (default), `fail`, `warn`, `ignore` (pitfall 8) |
| `-z, --zero-terminated` | NUL ends a line, not newline |
| `--debug` | GNU's warnings on stderr (pitfall 11) |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope. (`--grouping` and `%'f` in a locale
with a thousands separator: gvnix's locales are `C`/`POSIX`/`C.UTF-8`, where GNU groups
nothing either; record it in `NOTES.md`.)

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line, lineno |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `numfmt.convert` | Read | Stdin when no NUMBER is given, else None |

## 6. Platform notes

Portable: text in, text out.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-06)

1. **`--to` output:** one decimal below 10, none from 10: `--to=si 1000 1500 999 9999 99999
   999999 123456789` → `1.0K 1.5K 999 10K 100K 1.0M 124M`; `--to=iec 1024 1536 1000 10239
   1048575` → `1.0K 1.5K 1000 10K 1.0M`; `--to=iec-i 1023 1024` → `1023 1.0Ki`. Rounding
   (default `from-zero`) happens **before** the unit is chosen: `999.4` → `1.0K`, `999999` →
   `1.0M`. `--round`: `up 1001` → `1.1K`, `down 1999` → `1.9K`, `-- -1999` with
   `towards-zero` → `-1.9K`, `up -- -1001` → `-1.0K`, `down -- -1001` → `-1.1K`, `nearest
   1050 1150 1250` → `1.1K 1.2K 1.3K`.
2. **`--to` on a value below the base prints an integer**, rounded twice (GNU's
   `double_to_human`: below 10 it rounds to one decimal with `--round`, then prints `%.0Lf`,
   which rounds half to even): `--to=si 0.4 0.5 0.6 1.4 1.5 2.5 10.5 1.0000001` → `0 0 1 1 2 2
   11 1`; `-- -0.5` → `-0`, `-- -0.4` → `-0`; `--round=up 0.1` → `0`; `--round=nearest 0.5 1.5
   2.5` → `0 2 2`. Without `--to` the input's precision is kept: `1.5 1.55 1.555 1.50 1.500` →
   `1.5 1.55 1.555 1.50 1.500`; `--round` alone changes nothing (`--round=up 1.25` →
   `1.25`).
3. **Suffixes:** `K M G T P E Z Y R Q` (upper case only; `1k` → `numfmt: invalid suffix in
   input: ‘1k’`). `--from=si` 1000s, `--from=iec` 1024s (`1Ki` → `numfmt: invalid suffix in
   input ‘1Ki’: ‘i’`), `--from=iec-i` needs the `i` (`1K` → `numfmt: missing 'i' suffix in
   input: ‘1K’ (e.g Ki/Mi/Gi)`), `--from=auto` takes both (`1K` 1000, `1Ki` 1024). No
   `--from`: `numfmt: rejecting suffix in input: ‘1K’ (consider using --from)` (also with
   only `--to`). `--to=auto` is invalid: `numfmt: invalid argument ‘auto’ for ‘--to’` +
   `Valid arguments are:` + `  - ‘none’` … `  - ‘iec-i’` + `Try 'numfmt --help' for more
   information.`, exit 1 (the same form for `--from`, `--round`, `--invalid`). Fractional
   input with a suffix: `--from=si 1.5M` → `1500000`, `0.5K` → `500`; `--from=si 1.5` →
   `1.5`.
4. **Number syntax:** an optional `-`, digits, an optional `.` and digits: `+5` → `numfmt:
   invalid number: ‘+5’`; `5.` and `1.` → `invalid number: ‘5.’`; `.5` is fine; `1e3` →
   `invalid suffix in input: ‘1e3’`; `1x` → `invalid suffix in input: ‘1x’`; `abc` →
   `invalid number: ‘abc’`; `-` and `--` (after `--`) → `invalid number`. A leading `-` is an
   option: `numfmt -5` → `numfmt: invalid option -- '5'`, exit 1; use `--`. Operands keep
   their surrounding text: `' 1000'` → ` 1000`, `'1000 '` → `1000 `, `'1 000'` → `1 000` (the
   operand is a line: field 1 is `1`).
5. **`--suffix`:** `--suffix=B --to=si 1000` → `1.0KB`; `--suffix=B --from=si 1KB` → `1000B`;
   `--suffix=B 1000B` → `1000B`; `1000Bx` → `invalid suffix in input: ‘1000Bx’`; the suffix
   may contain spaces (`--suffix=' B'` → `1000 B`); it counts in the padding width (`--to=si
   --suffix=X --padding=8 1234` → `   1.3KX`).
6. **Padding:** `--padding=10 1000` → `      1000`, `--padding=-10` → `1000      `; `0` or
   not a number → `numfmt: invalid padding value ‘0’`, exit 1; a wider value is not cut
   (`--padding=3 123456`). **Automatic padding** (no `--padding`): when the line has leading
   whitespace before the field, the converted field keeps the original field width
   including that whitespace (`'  1000 x'` → `'  1.0K x'`, `'   2000 y'` → `'   2.0K y'`);
   other fields and the delimiters are copied unchanged (`'a    1000   b'` with `--field=2`
   → `'a    1.0K   b'`). Left padding is kept even at the end of the line (`--padding=-6
   --field=2` on `1000 2000` → `1000 2.0K  `) and before the next separator (`--field=1` on
   `1000 2000 3000` → `1.0K   2000 3000`).
7. **`--format`:** `%10f` (pad), `%-10f`, `%010f` (`0000000012`), `%.2f` (`1.5` → `1.50`;
   `--to=si 1500` → `1.50K`; `--to=iec %.3f 1000000` → `976.563K`; `%.0f --to=si 1500` →
   `2K`), `%'f` (grouping: nothing in C.UTF-8), text around it (`%%%f%%` → `%1000%%`: `%%` is
   `%`, and text after the directive is copied as is). Errors, exit 1: `numfmt: format ‘abc’
   has no % directive`, `format ‘%f%f’ has too many % directives`, `format ‘%’ ends in %`,
   `invalid format ‘%d’, directive must be %[0]['][-][N][.][N]f` (also `%.1`). `--format`
   and `--padding` together: the format's width wins when given (`%5f --padding=8 1000` →
   ` 1000`).
8. **`--invalid`** (an invalid number or suffix): `abort` (default) prints the message and
   **stops** at once, exit 2 — the rest of the input is not read, and the part of the current
   line before the bad field **is already written** (`'a    1000   b'` with `--field=3` →
   stdout `a    1000 ` with no newline, stderr `numfmt: invalid number: ‘b’`); `fail`
   prints each message, copies the bad text unchanged, goes on, exit 2; `warn` the same with
   exit 0; `ignore` copies silently, exit 0. An empty line is an invalid number `‘’`. A field
   number beyond the line's fields is not an error (`--field=5` on `1000 2000` copies the
   line; `--field=3 --invalid=fail` on `a 1000` → `a 1000`, exit 0).
9. **Range:** without `--to`, values up to `9999999999999999999` print exactly; from 10^19
   up: `numfmt: value too large to be printed: '1e+20' (consider using --to)` (exit 2, the
   value in `%Lg`, ASCII quotes: `'1.84467e+19'` for `--from=si 18446744073709551616`, `'1e+30'`
   for `--from=si 1Q`). A fraction with too many digits: `1.0000000000000000001` →
   `numfmt: value/precision too large to be printed: '1/19' (consider using --to)`. With `--to`:
   up to `999Q` (`--to=si 99999999999999999999999999999` → `100R`, `10^30` → `1.0Q`); `10^33 -
   1` → `numfmt: value too large to be printed: '1e+33' (cannot handle values > 999Q)`; 34+
   digits → `numfmt: value too large to be converted: ‘1000000000000000000000000000000000’`.
   Big exact inputs: `--to=si 12345678901234567890` → `13E`.
10. **Lines and fields:** fields are split on runs of blanks by default (leading blanks
    belong to the first field); `-d:` splits on each `:` (`1000::2000` field 3 → `1000::2.0K`);
    `-d ab` → `numfmt: the delimiter must be a single character`, exit 1. `--field=0` →
    `numfmt: fields are numbered from 1` + `Try …`, exit 1; `--field=2-1` → `numfmt: invalid
    decreasing range`; `--field=a` → `numfmt: invalid field value ‘a’`. `--header=0` and
    `--header=x` → `numfmt: invalid header value ‘0’`. `--header` with operands is ignored.
    A last line without a newline is written without one (`printf 1000 | numfmt --to=si` →
    `1.0K`). `-z`: NUL-terminated records in and out. Standard input with no line: no
    output, exit 0.
11. **`--debug`** (stderr): `numfmt: no conversion option specified` when none of
    `--from`, `--to`, `--padding`, `--format`, `--grouping` is given (`--suffix`,
    `--from-unit`, `--round` alone still get it); `numfmt: grouping has no effect in this
    locale` (`--grouping` in C.UTF-8); `numfmt: --header ignored with command-line input`; `numfmt: large
    input value ‘1234567890123456789’: possible precision loss` (19 or more integer digits;
    18 digits and long fractions such as `1.23456789012345678` get none).
    Without `--debug` none of these is printed.
12. Units: `--from-unit=1024 1` → `1024`, `--from-unit=K 1` → `1000`, `--from-unit=Ki 1` →
    `1024`, `--to-unit=1024 1048576` → `1024`, `--from-unit=1K --to-unit=1M 5000` → `5`;
    `--from-unit=0` or `x` → `numfmt: invalid unit size: ‘0’`, exit 1. `--from=si --to=iec 1G`
    → `954M`; `--from=iec --to=si 1T` → `1.1T`.
13. Option errors (`numfmt: unrecognized option '--unknown'`, getopt's ASCII quotes) exit
    1; conversion errors exit 2. A write error: `numfmt: write error: No space left on
    device`, exit 1.

When in doubt: `cargo xtask gnu-run numfmt -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `numfmt-to-si` | pitfall 1, `--to=si` row | text |
| `numfmt-to-iec` | `--to=iec` and `--to=iec-i` rows | text |
| `numfmt-round` | every `--round` case of pitfall 1 | text |
| `numfmt-small-values` | pitfall 2 (below the base, with and without `--to`) | text |
| `numfmt-from` | `--from=si`, `iec`, `iec-i`, `auto`, fractions (pitfall 3) | text |
| `numfmt-from-to` | `--from=si --to=iec 1G`, `--from=iec --to=si 1T`, `--from=si --to=si 1500K` | text |
| `numfmt-suffix` | pitfall 5 | text |
| `numfmt-padding` | `--padding=10`, `-10`, too narrow (pitfall 6) | text |
| `numfmt-auto-padding` | stdin with leading blanks (pitfall 6) | text |
| `numfmt-format` | every valid `--format` of pitfall 7 | text |
| `numfmt-field` | `--field` forms `2`, `2-`, `1,3`, `-2`, `-`, beyond the line (pitfall 10) | text |
| `numfmt-delimiter` | `-d:` and an empty field | text |
| `numfmt-header` | `--header`, `--header=2` on stdin | text |
| `numfmt-zero-terminated` | `-z` | text |
| `numfmt-units` | pitfall 12 | text |
| `numfmt-big` | the exact 19-digit value and the `--to=si` big values of pitfall 9 | text |
| `numfmt-invalid-abort` | default mode, mid-line stop (pitfall 8) | errors |
| `numfmt-invalid-fail` | `--invalid=fail` | errors |
| `numfmt-invalid-warn` | `--invalid=warn`, `--invalid=ignore` | text |
| `numfmt-bad-suffix` | every suffix message of pitfall 3 | errors |
| `numfmt-bad-number` | `+5`, `5.`, `1e3`, `abc`, empty line (pitfall 4) | errors |
| `numfmt-too-large` | every message of pitfall 9 | errors |
| `numfmt-bad-format` | every format message of pitfall 7 | errors |
| `numfmt-bad-args` | `--to=auto`, `--round=bogus`, `--padding=0`, `--field=0`, `--field=2-1`, `-d ab`, `--header=0`, `--from-unit=0` | errors |
| `numfmt-debug` | pitfall 11 | errors |
| `numfmt-negative-option` | `-5` and `-- -5` | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff numfmt` runs the golden set, plus:

- `--to=si|iec|iec-i` × every `--round` × the values 0, ±0.05…±9.95 (step 0.05), 9…1100,
  999…1001 × 1000^k (k ≤ 10), 1023…1025 × 1024^k, 10^19 − 1, 10^19
- `--from=si|iec|iec-i|auto` × every suffix × the mantissas 1, 1.5, 0.5, 999, 1023
- `--format` widths/precisions × `--padding` × `--to`
- GNU's own test inputs in `tests/fixtures/numfmt/`

Also run the ported upstream tests (`cargo xtask uutils-tests numfmt`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

Each row is numfmt alone on a generated corpus on stdin (`stdin: "{corpus:…}"`), not a
pipeline: every extra gvnix stage of a pipeline pays the ~7 MB per-process start-up again
(LIMITATIONS §4, F20), which the summed-RSS limit does not allow for (job 242, Claude
2026-12-07). The inputs are the lines the earlier pipelines produced.

- `numfmt --to=iec < numbers-1e6` (1M lines, `seq 1000000`; GNU 0.23 s)
- `numfmt --to=si --padding=8 < numbers-1e6`
- `numfmt --field=1,3 --to=iec-i < numbers-fields-1e6` (fields; lines `N x 2048`)
- `numfmt --from=si < numbers-si-1e6` (lines `NK`)

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU & uutils compatibility (all upstream tests ported or excluded) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
