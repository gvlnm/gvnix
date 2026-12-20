# `factor` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 7) |
| Kind | Transform |
| Input | Either (the NUMBER operands, else standard input) |
| Output | rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/factor` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/factor`, vendored 2026-12-06) |
| Platforms | portable |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin, read only when no NUMBER is given) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the prime factors of each NUMBER operand, or of each whitespace-separated token on
standard input when there is no operand: `12: 2 2 3`. Numbers of **any size**: GNU 9.4 (built
with GMP) factors beyond `u64` and `u128` (pitfall 1). Pure computation: no file is opened,
no new core API.

Template: `applets/seq` (merged; a number-producing applet whose operands go beyond `u64`, its
`define_schema!`, rows + text line). Read standard input as `applets/tsort` (merged) reads
its tokens, but streaming: one token at a time, each factored and written before the next is
read (`factor` in a pipe answers line by line).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/factor/`. Reuse is the first choice: its
  `parse_num` (`u64` → `u128` → `BigUint` widening), `NumError` (octal escapes of invalid
  UTF-8) and `write_result` (the `p^e` form) are approach 1/2. Its algorithm is `num-prime`
  (`factorize64`, `factorize128`, `factors` for bigger numbers). Where it differs from GNU
  9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed. Known difference to
  fix: upstream gives up on a big number `num_prime::factors` does not finish
  (`factor-error-factorization-incomplete`); GNU never gives up (pitfall 2): finish the
  remaining cofactor (Pollard rho / ECM loop on `BigUint`, checking `ctx.cancelled()`).
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_factor.rs` (no fixtures): port every
  test or exclude it in `UPSTREAM.md` with the reason. Its large tables (`test_random`,
  `test_random_big`, the 64-bit and 128-bit lists) are the best G3 material: keep them.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `NUMBER…` | each factored in order; none: read standard input (pitfall 6) |
| `-h, --exponents` | print a repeated factor once as `p^e` (only when `e` > 1) |
| `--help`, `--version` | `--help`: GNU's text; `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.factor@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `n` | Str | Free | ALL | the number in canonical decimal (no `+`, no leading zeros: pitfall 4); Str because it may exceed `u64` |
| 2 | `factors` | Str | Free | ALL | the factors as printed after `: ` (space-separated, ascending; `p^e` with `-h`); empty for 0 and 1 |
| 3 | `line` | Str | Free | ALL | the whole output line, `n:` + ` factor`… |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | n, factors, line |

An invalid token produces no row (only the message on stderr).

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `factor.compute` | Read | Stdin when no NUMBER is given, else None |

## 6. Platform notes

Portable: numbers in, numbers out.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-06)

1. **No size limit.** `factor 18446744073709551616` → `18446744073709551616: 2 2 … 2` (64
   twos); `factor 340282366920938463463374607431768211457` (2^128 + 1) → `…: 59649589127497217
   5704689200685129054721`; a 60-digit number
   (`123456789012345678901234567890123456789012345678901234567890`) → `2 3 3 3 5 7 13 31 37
   61 101 211 241 2161 3541 3607 3803 9901 27961 2906161 4188901 39526741` (instant).
   `-h 340282366920938463463374607431768211456` → `…: 2^128`.
2. **Hard numbers take as long as they take.** GNU has no time limit and no "incomplete"
   message: `factor 1000…0001` (10^k + 1, 115 digits) ran for more than 3 minutes before it was
   stopped; a 200-digit `9…9` more than 30 s. The applet must never give up or print a partial
   line: it keeps going until done, or stops at cancellation (`ctx.cancelled()`, Ctrl-C) like
   any long computation (check it between rounds of the factoring loop, so a cancel
   answers within ~100 ms whatever the number). Primes near 2^127 (`170141183460469231731687303715884105727`) and
   `1000000016000000063` (`1000000007 1000000009`) are instant in GNU: G10 measures them.
3. **0 and 1 have no factors:** `0:` and `1:` (no trailing space). `-h 1` → `1:`.
4. **Accepted spellings:** leading **spaces** and one leading `+` are accepted, and the number
   is printed canonically: `factor ' +12' 012 0012 +0 00` → `12: 2 2 3` (×3), `0:`, `0:`.
   Everything else is `factor: ‘X’ is not a valid positive integer` (exit 1, and the remaining
   numbers are still factored): a trailing space `‘12 ’`, a leading **tab** `‘\t12’` or newline
   `‘\n12’` (only spaces are skipped), `‘+ 12’`, `‘++12’`, `‘-0’`, `‘0x10’`, `‘1.5’`, `‘12a’`,
   the empty string `‘’`, `‘é’`. The name is quoted ‘’ with C escapes for control and invalid
   bytes (`‘12\r’`, `‘\377’`, `‘a\377b’`), `'` unescaped (`‘a'b’`): the core's locale
   quoting (`gnu::quotearg`), as upstream's `NumError` + `quote()`.
5. **A leading `-` is an option:** `factor -12` → `factor: invalid option -- '1'` + `Try
   'factor --help' for more information.`, exit 1, nothing factored (getopt's message, ASCII
   quotes). `factor -- -12` → `‘-12’ is not a valid positive integer`. GNU permutes:
   `factor 8 -h` is `8: 2^3`. `--exp`, `--e` (unambiguous prefixes) and `-hh` work.
6. **Standard input:** tokens are separated by space, tab and newline only (`\r`, `\v`, `\f`
   are part of the token: `printf '12\v13\f14\n'` → `‘12\v13\f14’ is not a valid positive
   integer`). Empty lines and runs of blanks are skipped; a last token without a newline is
   factored; a token after an invalid one is still factored (`12 x 13` → 12, message, 13; exit
   1). A NUL byte ends the token and the rest of that token is dropped (`printf '12\0003 5'` →
   `12: 2 2 3`, `5: 5`). Each line is written as soon as it is computed (flush per number when
   the output is a pipe: `factor` is used interactively).
7. Output format: `N:` then ` p` per factor, ascending, repeated (`12: 2 2 3`); with `-h`, `
   p^e` when `e > 1` (`360: 2^3 3^2 5`). Nothing else on the line.
8. Exit status: 0 when every number was valid, 1 otherwise (an invalid number, an invalid
   option); a write error (`factor 12 > /dev/full`) is `factor: write error: No space left on
   device`, exit 1.

When in doubt: `cargo xtask gnu-run factor -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `factor-basic` | `12 1 0 2 97` (pitfall 3) | text |
| `factor-exponents` | `-h 1024 360 1`, `--exponents 12` | text |
| `factor-u64-max` | `18446744073709551615 18446744073709551557` | text |
| `factor-u128` | `18446744073709551616`, `340282366920938463463374607431768211455`, `…457` (pitfall 1) | text |
| `factor-bignum` | the 60-digit number of pitfall 1, and `-h` of 2^128 | text |
| `factor-semiprime` | `1000000016000000063` | text |
| `factor-stdin` | `printf '12 13\n  14\t15\n\n16'` (pitfall 6) | text |
| `factor-plus-leading` | `' +12' +12 012 00 +0` (pitfall 4) | text |
| `factor-permute` | `8 -h` (pitfall 5) | text |
| `factor-invalid` | `x 12 '12 ' '' 1.5 0x10 -- -0` (pitfall 4) | errors |
| `factor-invalid-escapes` | tab, `\r`, `\377` and `a'b` in a token (pitfall 4) | errors |
| `factor-stdin-invalid` | `printf '12 x 13'` (pitfall 6) | errors |
| `factor-negative-option` | `-12` (pitfall 5) | errors |
| `factor-nul` | `printf '12\0003 5\n'` (pitfall 6) | text |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff factor` runs the golden set, plus:

- every integer 0..=10000 on standard input (`seq 0 10000`)
- 1000 random numbers in each of the ranges below 2^32 and below 2^64 (generate them once
  with a fixed seed; record GNU's output)
- 100 numbers in each of the ranges below 2^127, [2^127, 2^128) and of 30-40 digits: the first
  100 of the same fixed-seed sequence that GNU factors in under 0.05 s each (the filter runs
  once, when the rows are generated; the rows record the numbers and say how many were
  skipped). Corrected 2026-12-08: 1000 random numbers was infeasible, GNU itself needs minutes
  for some of them (measured: below 2^127, 755 of 1000 lines after 300 s; [2^127, 2^128), 221
  lines), so every such row hit the row timeout and compared nothing (job 259).
- `-h` over the same inputs

Also run the ported upstream tests (`cargo xtask uutils-tests factor`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `seq 1000000000000 1000000099999 | factor` (100 000 13-digit numbers; GNU 0.21 s)
- `seq 2 100001 | factor` (100 000 small numbers)
- `seq 18446744073709550616 18446744073709551615 | factor` (1000 numbers just below 2^64)
- `factor 170141183460469231731687303715884105727 1000000016000000063 340282366920938463463374607431768211457` (a 127-bit prime, a semiprime, 2^128 + 1)

## 11. Allowed extra dependencies

- `num-bigint` (`=0.4.8`, the version already in Cargo.lock; owner 2026-12-05 for basenc): numbers above u128
- `num-prime` (`=0.5.0`, upstream's pin at 0.12.0): the factorisation upstream uses (factorize64, factorize128, factors); the cofactor it leaves is finished in the applet (§1.1, pitfall 2)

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
