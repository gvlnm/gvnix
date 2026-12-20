# `unexpand` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Transform |
| Input | Either |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/unexpand` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/unexpand`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true (one line at a time) |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Convert blanks in each FILE (or standard input) to tabs.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/unexpand/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_unexpand.rs` (and `tests/fixtures/unexpand/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; none or `-`: standard input |
| `-a, --all` | all blanks, not only the leading ones |
| `--first-only` | only leading blanks (overrides `-a`) |
| `-t, --tabs=N` | tab stops every N columns |
| `-t, --tabs=LIST` | comma- or blank-separated ascending positions; the last may be `/N` (every N after it) or `+N` (N apart, relative to the last stop) |
| `-<N>` (a number) | the same as `-t N` (an obsolete form GNU still takes: `unexpand -3`) |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

`-t` (either form, and `-N`) turns on `-a`, as GNU's help says ("enables -a"), unless `--first-only` is given.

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
| always | `unexpand.read` | Read | Path(each operand) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. Default: only leading blanks: `        a       b` gives `\ta` followed by the spaces unchanged; `-a` gives `\ta\tb`.
2. A run of blanks becomes a tab only where it reaches a tab stop: `-a` on `  a  b` changes nothing (two spaces never reach a stop at 8).
3. `-t 4` on eight spaces gives `\t\t`; `-t` turns on `-a` unless `--first-only` is given (`--first-only -t 4` converts the leading run only).
4. A space before a tab inside the leading run (`  \ta`) collapses into one `\t`.
5. `-3` is `-t 3` (eight spaces then `a`: `\t\t  a`). `-t 0`: `unexpand: tab size cannot be 0`, exit 1; the list errors as `expand`'s.
6. Columns count bytes, as `expand` (pitfall 1 of its card); a backspace moves back one.

When in doubt: `cargo xtask gnu-run unexpand -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `unexpand-leading` | default | text |
| `unexpand-all` | `-a` | text |
| `unexpand-short-run` | pitfall 2 | text |
| `unexpand-t4` | `-t 4` | text |
| `unexpand-first-only` | `--first-only -t 4` | text |
| `unexpand-space-tab` | pitfall 4 | text |
| `unexpand-obsolete` | `-3` | text |
| `unexpand-tab-zero` | `-t 0` | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff unexpand` runs the golden set against the standard corpus.

Also run the ported upstream tests (`cargo xtask uutils-tests unexpand`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `unexpand -a {corpus:random-1mib}x100`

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
