# `test` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Source |
| Input | None |
| Output | exit status only |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/test` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/test`, vendored 2026-12-07) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Evaluate a conditional expression and exit 0 (true), 1 (false) or 2 (error); print nothing. File tests (`-e -f -d -r -w -x -s -L -h -p -S -b -c -u -g -k -O -G -t -nt -ot -ef`) go through `ctx.fs()` metadata (and `ctx.sys()` for `-t FD`), so they are authorized and work in the sandbox. The `[` form (needs `]` as the last argument) needs a second applet name in the dispatcher, which the core does not have yet: build `test` only, and keep the `[` logic (a `bracket: bool` in the args) with unit tests, so `[` is a one-line registration later (NOTES.md). brush's `test` builtin is unaffected.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/test/`. Reuse is the first choice; where it differs from GNU coreutils 9.4 on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_test.rs` (and `tests/fixtures/test/` when it exists): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `EXPRESSION` | POSIX `test` with GNU's extensions: `!`, `-a`, `-o`, `( … )`, string `= == != ` (GNU 9.4 has no `<` or `>`: `test a '<' b` is `‘<’: binary operator expected`, exit 2), `-n -z`, integer `-eq -ne -lt -le -gt -ge`, `-l STRING` as an integer operand (its length), all file tests above, `FILE1 -nt/-ot/-ef FILE2` |
| `--help`, `--version` | not options: `test --help` alone is a one-word string, true, **silent**, exit 0, as GNU and POSIX (Claude 2026-12-07, review round 1: `test "$v"` with `v=--help` must not print). The help belongs to `[ --help` when `[` is registered; G11's help-listing check is waived for `test` (the rest of G11 applies; owner 2026-12-08, option A). |

## 3. Flags — out of scope (pilot)

None. Every GNU form is in scope (except the `[` name, §1).

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields. Nothing is written on success or failure; only errors go to stderr.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | (no rows) |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `test.read` | Read | Path(each file operand of a file test); none for string and integer tests |

## 6. Platform notes

Windows: `-u -g -k -O -G -p -S -b -c` answer false (no such things there); NOTES.md.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-07)

1. No arguments, or one empty string: false (exit 1). One non-empty argument (even `-n`, `-z`, `-f`): true.
2. Two arguments `a b`: `test: missing argument after 'b'`, exit 2 (GNU's message names the second word). `1 -eq` (missing operand): `missing argument after '-eq'`, exit 2.
3. `1 -eq x`: `test: invalid integer 'x'`, exit 2. Leading blanks are allowed (`' 3' -eq 3` is true); integers are arbitrary length (`99999999999999999999 -gt 1` is true, compare as strings of digits with sign, not as i64).
4. `-l 3 -eq 1` is true (the length of `3`). Precedence: `!` > binary > `-a` > `-o`; `a = a -a b` is true; the 3- and 4-argument POSIX rules decide first (`test ! = x`, `test ( x )`).
5. `-f /nonexist`: false, exit 1, no message. A file test that is denied by policy is refused by the core (exit 126, its message), not false.
6. Message prefix: GNU prints its invoked name (`/usr/bin/test:` in the reference run, `test:` when run as `test`); gvnix prints `test:`. Normalise the reference's path in the goldens (the harness's `normalize` key).

When in doubt: `cargo xtask gnu-run test -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `test-empty` | pitfall 1 | text |
| `test-one-arg` | pitfall 1: `-n` alone is true | text |
| `test-strings` | = == != -n -z, and `<` `>` as errors | text |
| `test-integers` | pitfall 3, big integers, leading blanks | text |
| `test-length` | pitfall 4: `-l` | text |
| `test-precedence` | pitfall 4: ! -a -o ( ) | text |
| `test-files` | file tests on a fixture tree (`-f -d -L -s -nt -ef`) | text |
| `test-missing-arg` | pitfall 2 | errors |
| `test-invalid-int` | pitfall 3 | errors |
| `test-help-alone` | `--help`, `--version` alone: silent, exit 0; with another word an expression | text |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff test` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests test`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `test`: start-up bound.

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
