# `expr` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 7) |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/expr` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/expr`, vendored 2026-12-06) |
| Platforms | portable |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Evaluate the expression given as operands and print its value; the **exit status** says
whether the value is null (pitfall 1). Operands only, nothing read, one line written.
Shell scripts depend on it exactly (`while expr "$i" \< 10 >/dev/null`, `n=$(expr "$n" + 1)`,
`expr "$x" : '\(.*\)\.c$'`, `if expr "$a" = "$b"`): the exit status and the integer/string
rules matter as much as the output, and `gvnix sh` scripts will call it.

Template: `applets/printf` (merged; an operand-only computation, `Kind = Source`, one output,
GNU's getopt quirks of a command whose operands look like options). Integers are
arbitrary-precision (`num-bigint`, as upstream; pitfall 3). Regular expressions are the core's
`gnu::posix_regex` (`Dialect::Basic`, `utf8` from `locale::Codeset`, api-0.43/0.71): GNU's
BRE with POSIX leftmost-longest matching.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/expr/`. Reuse is the first choice: the parser
  and evaluator in `syntax_tree.rs` (`Parser`, `AstNode`, `NumOrStr`, the precedence table,
  `is_truthy`) and the error texts in `expr.rs`/`locales/en-US.ftl`. Where it differs from
  GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
  Regex: upstream transpiles BRE to `fancy-regex` (leftmost-first). Use the core's
  `PosixRegex` (leftmost-longest: `expr ab : 'a\|ab'` is `2`, pitfall 7) for every pattern
  without a back-reference; for a pattern **with** `\1`…`\9` (which the core refuses,
  `PosixRegexError::BackReference`), use upstream's `transpile_bre_to_ere` + `fancy-regex`.
  Upstream's `locale_aware.rs` (character vs byte counting) is approach 2: the codeset comes
  from the core (`locale::Codeset::current()` inside the run, `CodesetScope::for_run(ctx)`), not
  from the process.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_expr.rs` (no fixtures): port every
  test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `EXPRESSION…` | the operands, one token each: `\|`, `&`, `<`, `<=`, `=`, `==`, `!=`, `>=`, `>`, `+`, `-`, `*`, `/`, `%`, `:`, `match STRING REGEX`, `substr STRING POS LENGTH`, `index STRING CHARS`, `length STRING`, `+ TOKEN`, `(`, `)` |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2), only as the **sole** operand (pitfall 9) |
| `--` | a first operand `--` is dropped (pitfall 9) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

One row: the value (empty string included). No row after an error.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `expr.eval` | Read | None |

## 6. Platform notes

Portable. Character counting (`length`, `substr`, `index`, `match`/`:` and `.` in a regex)
follows the locale's codeset: characters in a UTF-8 locale (the reference image runs
`LC_ALL=C.UTF-8`), bytes in `C`/`POSIX` (pitfall 11).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-06)

1. **Exit status:** 0 when the value is neither empty nor a number equal to 0; **1** when it
   is (`expr 0`, `expr 00`, `expr -0`, `expr ''`, `expr 1 - 1`, `expr abc : x` → `0`; the value
   is still printed, then a newline: `expr ''` prints an empty line); **2** for a syntax or
   argument error (`syntax error: …`, `non-integer argument`, `division by zero`, every regex
   error, `missing operand`); **3** for any other error (`expr 1 > /dev/full` → `expr: write
   error: No space left on device`, exit 3). Null test: `00` and `-0` are null (integers equal to 0), `' 0'` is not
   (`expr ' 0'` prints ` 0`, exit 0).
2. **Messages** (all exit 2), quoted ‘’: `expr: syntax error: missing argument after ‘+’`
   (`1 +`), `expr: syntax error: unexpected argument ‘3’` (`1 + 2 3`), `expr: syntax error:
   expecting ')' after ‘2’` (`( 1 + 2`; the `)` in ASCII quotes), `expr: syntax error:
   unexpected ')'` (`( )` and `)`), `expr: syntax error: missing argument after ‘(’` (`(`),
   `expr: non-integer argument`, `expr: division by zero` (`/` and `%`). No operand: `expr:
   missing operand` + `Try 'expr --help' for more information.`
3. **Integers are unbounded** (GNU 9.4 is built with GMP): `9223372036854775807 + 1` →
   `9223372036854775808`; `-9223372036854775808 - 1` → `-9223372036854775809`;
   `123456789012345678901234567890 \* 123456789012345678901234567890` →
   `15241578753238836750495351562536198787501905199875019052100`. There is **no** overflow
   message (`integer is too large` exists only in a non-GMP build). Division truncates toward
   0, `%` takes the dividend's sign: `-7 / 2` → `-3`, `-7 % 2` → `-1`, `7 % -2` → `1`.
4. **What is an integer:** an optional `-`, then decimal digits, nothing else: `010 + 1` →
   `11` (not octal), `1 + 001` → `2`; `+1`, `' 1'`, `0x10`, `1.5` are non-integers (`expr: non-integer
   argument` in arithmetic). A result is printed canonically (`0 - 0` → `0`, `-0 + 0` → `0`),
   but a lone operand is printed as given (`expr 00` → `00`, `expr -0` → `-0`).
5. **Comparisons** (`< <= = == != >= >`) give `1` or `0`: numerically when **both** sides are
   integers (`10 \< 9` → `0`, `01 = 1` → `1`), else as strings in the locale's collation (`10
   \< 9a` → `1`, `10 \< 9.0` → `1`, `a \< B` → `0` in C.UTF-8 (byte order), `"" = 0` → `0`, `a
   \> ""` → `1`). They chain left to right: `1 = 1 = 1` → `1`, `2 \> 1 = 1` → `1`.
6. **`|` and `&`:** `A | B` is A unless A is null, then B if B is not null, else `0` (`'' \|
   ''` → `0`, exit 1; `0 \| b` → `b`); `A & B` is A when neither is null, else `0` (`a \& ''`
   → `0`). The unused side is not evaluated: `3 \| 1 / 0` → `3`, `0 \& 1 / 0` → `0` (no
   division error).
7. **`STRING : REGEX`** (and `match STRING REGEX`): a BRE anchored at the start (an implicit
   `^`; a leading `^` is also an anchor, `expr '^a' : '^a'` → `0`); without `\(…\)` the value
   is the number of characters matched (`abc : ab` → `2`, `abc : b` → `0`, `abcabc : '.*'` →
   `6`); with one, the first group's text (`abc : 'a\(b\)'` → `b`; no match → the empty string,
   exit 1; `abc : '\(a\)\(b\)'` → `a`, the first group only; a group that took part in no
   match → empty). POSIX leftmost-longest: `ab : 'a\|ab'` → `2`, `ab : '\(a\|ab\)'` → `ab`.
   GNU extensions work: `\+` (`ab : 'a\+'` → `1`), `\?`, `\|`, `\{2\}`, `[[:alpha:]]`;
   back-references work (`aa : '\(a\)\1'` → `a`). `$` anchors at the end of the string only:
   `'a\nb' : 'a$'` → `0`, and `.` matches a newline (`'a\nb' : 'a.b'` → `3`). A leading `*` is
   literal (`'*a' : '*a'` → `2`); `a**` is valid.
8. **Regex errors** (exit 2, glibc's texts, no quoting): `expr: Unmatched ( or \(`, `expr:
   Unmatched ) or \)`, `expr: Invalid regular expression` (`[`), `expr: Unmatched \{`,
   `expr: Invalid content of \{\}` (`a\{1,0\}`), `expr: Regular expression too big`
   (`a\{70000\}`), `expr: Invalid back reference` (`\(a\)\2`), `expr: Invalid character class
   name` (`[[:foo:]]`). The core's `PosixRegexError` has these texts.
9. **Options:** only a **single** operand `--help` or `--version` is an option; `expr --help
   x` → `expr: syntax error: unexpected argument ‘x’`; a first `--` is dropped (`expr -- 1` →
   `1`, `expr -- --help` → `--help`, `expr --` → `missing operand`, `expr -- --` → `--`);
   anything else starting with `-` is an operand (`expr -x` → `-x`, `expr --x` → `--x`, `expr
   -1 + 1` → `0`, `expr -` → `-`). No getopt messages: never `invalid option`.
10. **Precedence**, lowest to highest: `|`; `&`; comparisons (`< <= = == != >= >`; `==` is `=`); `+ -`; `* / %`; `:`; then the
    keywords and `+ TOKEN` and `( )`. `1 + 2 \* 3` → `7`; `2 \* 3 : 6` → `0` (`:` first);
    `5 % 3 \* 2` → `4`; `3 - 2 - 1` → `0` (left-assoc). Keywords take **single tokens** and
    bind tighter than any operator: `length 12 + 1` → `3`, `1 + substr 23 1 1` → `3`,
    `length + 1` → `1` (`+` quotes the next token: `length` of `1`), `length abc def` →
    `syntax error: unexpected argument ‘def’`, `length length` → `missing argument after
    ‘length’`. `+ length` → `length`, `+ match` → `match` (the GNU way to use a keyword as a
    string). `substr abc 1 1 + 1` → `non-integer argument` (`a + 1`).
11. **`substr`, `index`, `length`:** positions count from 1; `substr hello 2 3` → `ell`;
    `substr hello 2 100` → `ello`; a position or length that is 0, negative, beyond the end
    or not an integer gives the empty string, exit 1 (`substr hello 0 3`, `2 -1`, `9 1`,
    `1 x`, `+1 2`), never an error. `index hello lo` → `3` (the first position of **any** of
    the characters), `index hello z` → `0`. Characters in a UTF-8 locale: `length é` → `1`
    (C.UTF-8), `2` (`LC_ALL=C`); `substr héllo 2 2` → `él`; `index héllo l` → `3`;
    `LC_ALL=C expr é : '.*'` → `2`.

When in doubt: `cargo xtask gnu-run expr -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `expr-add` | `1 + 2` | text |
| `expr-null-exit` | `0`, `''`, `00`, `-0`, `1 - 1` (pitfall 1, exit 1 with output) | text |
| `expr-bignum` | the three cases of pitfall 3 | text |
| `expr-div-mod` | `-7 / 2`, `-7 % 2`, `7 % -2` | text |
| `expr-integer-forms` | `010 + 1`, `1 + 001`, `0 - 0` (pitfall 4) | text |
| `expr-compare` | `10 \< 9`, `10 \< 9a`, `01 = 1`, `abc \< abd`, `1 = 1 = 1` (pitfall 5) | text |
| `expr-or-and` | pitfall 6, including the short-circuit | text |
| `expr-match-len` | `abc : ab`, `abc : b`, `match abc a.` | text |
| `expr-match-group` | `abc : 'a\(b\)'`, no match, two groups (pitfall 7) | text |
| `expr-match-longest` | `ab : 'a\|ab'` and the grouped form (pitfall 7) | text |
| `expr-match-backref` | `aa : '\(a\)\1'` | text |
| `expr-match-anchors` | `^`, `$`, newline, leading `*` (pitfall 7) | text |
| `expr-substr` | the cases of pitfall 11 | text |
| `expr-index-length` | `index hello lo`, `index hello z`, `length hello`, `length ''` | text |
| `expr-utf8` | `length é`, `substr héllo 2 2`, `é : .` under C.UTF-8 and C (pitfall 11) | text |
| `expr-precedence` | the cases of pitfall 10 | text |
| `expr-keyword-quote` | `+ length`, `length + 1` | text |
| `expr-dashes` | `-- 1`, `-- --help`, `-- --`, `-x`, `-1 + 1`, `-` (pitfall 9) | text |
| `expr-syntax-errors` | every message of pitfall 2 | errors |
| `expr-non-integer` | `a + 1`, `+1 + 1`, `' 1' + 1` | errors |
| `expr-div-zero` | `1 / 0`, `1 % 0` | errors |
| `expr-regex-errors` | every message of pitfall 8 | errors |
| `expr-help-extra` | `--help x` (pitfall 9) | errors |
| `expr-missing-operand` | no operand, and `--` alone | errors |
| `expr-write-error` | output to `/dev/full`, exit 3 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff expr` runs the golden set, plus:

- every binary operator over the operand pairs {`0`, `00`, `-0`, `1`, `-1`, `10`, `9a`, `''`,
  `a`, `9223372036854775807`, `-9223372036854775808`, `18446744073709551616`}
- `:` over the patterns of `test_expr.rs` and the 30 most common shell-script forms
  (`'.*/\(.*\)'`, `'\(.*\)\.[^.]*$'`, `'[0-9]*$'`, `'-*'`, `'X\(.*\)'`, …) on 10 strings each
- `substr`/`index`/`length` on ASCII and UTF-8 strings under `C.UTF-8` and `C`

Also run the ported upstream tests (`cargo xtask uutils-tests expr`, see §1.1).

## 10. Benchmarks (G10)

G10 waived for this applet (trivial: one evaluation of a few operands, start-up bound; GNU
takes 1 ms, which is gvnix's start-up). Record one timing of `expr 1 + 1` and of `expr
"$(printf '%01000d' 0)" : '\(0*\)'` in `NOTES.md` for information.

## 11. Allowed extra dependencies

- `num-bigint` (`=0.4.8`, the version already in Cargo.lock; owner 2026-12-05 for basenc): unbounded integers, as upstream
- `num-traits` (the version already in Cargo.lock; upstream uses its `Zero`/`ToPrimitive`)
- `fancy-regex` (`=0.20.2`, the version already in Cargo.lock): only for patterns with a back-reference (§1.1)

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
| G10 Performance & memory | waived (one-shot, start-up bound) | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
