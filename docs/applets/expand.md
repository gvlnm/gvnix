# `expand` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Transform |
| Input | Either |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/expand` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/expand`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true (one line at a time) |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Convert tabs in each FILE (or standard input) to spaces.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/expand/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_expand.rs` (and `tests/fixtures/expand/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; none or `-`: standard input |
| `-i, --initial` | only tabs before the first non-blank of a line |
| `-t, --tabs=N` | tab stops every N columns |
| `-t, --tabs=LIST` | comma- or blank-separated ascending positions; the last may be `/N` (every N after it) or `+N` (N apart, relative to the last stop) |
| `-<N>` (a number) | the same as `-t N` (an obsolete form GNU still takes: `expand -4`) |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line, lineno (the input line's number) |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `expand.read` | Read | Path(each operand) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. Columns count **bytes**, not characters: `printf 'é\tx'` (2 bytes) gives 6 spaces before `x`. A backspace moves the column back one (`a\bb\tc`: 7 spaces).
2. `-t 4`; `-t 2,5`; `-t 3,/4` (stops 3, 4, 8, 12, …); `-t 3,+4` (3, 7, 11, …): measure each and match.
3. `-i`: `\ta\tb` keeps the tab after `a`.
4. Errors, exit 1: `expand: tab size cannot be 0` (`-t 0`); `expand: tab sizes must be ascending` (`-t 5,3`); `expand: tab size contains invalid character(s): ‘x’` (`-t x`); `expand: /nope: No such file or directory` (the other operands are still written).
5. Invalid UTF-8 and NUL pass through; a last line without a newline stays without one.

When in doubt: `cargo xtask gnu-run expand -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `expand-default` | tabs to 8 | text |
| `expand-t4` | `-t 4` | text |
| `expand-list` | `-t 2,5` | text |
| `expand-slash` | `-t 3,/4` | text |
| `expand-plus` | `-t 3,+4` | text |
| `expand-initial` | `-i` | text |
| `expand-bytes` | multibyte and backspace (pitfall 1) | text |
| `expand-obsolete` | `-4` | text |
| `expand-tab-zero` | `-t 0` | errors |
| `expand-not-ascending` | `-t 5,3` | errors |
| `expand-bad-list` | `-t x` | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff expand` runs the golden set against the standard corpus.

Also run the ported upstream tests (`cargo xtask uutils-tests expand`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `expand {corpus:random-1mib}x100` (a tab-rich text: build it in the case)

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
