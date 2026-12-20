# `wc` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M2 |
| Kind | Transform |
| Input | Either |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/wc` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/wc`) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print newline, word, and byte counts per file, plus a total.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/wc/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_wc.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream wc --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-c, --bytes` | bytes |
| `-m, --chars` | characters (UTF-8) |
| `-l, --lines` | newlines |
| `-w, --words` | words |
| `-L, --max-line-length` | max display width |
| `--files0-from=F` | operands from NUL-separated file |
| `--total=WHEN` | auto, always, only, never |
| `FILE…` | operands |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.wc@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `file` | Path | Free | ALL | operand (`-` for stdin; Null for the total row) |
| 2 | `lines` | U64 | Free | ALL | newline count |
| 3 | `words` | U64 | Free | ALL | word count |
| 4 | `chars` | U64 | Free | ALL | character count |
| 5 | `bytes` | U64 | Free | ALL | byte count |
| 6 | `max_line_length` | U64 | Free | ALL | max display width |
| 7 | `is_total` | Bool | Free | ALL | true for the total row |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default (no flags) | file, lines, words, bytes, is_total |
| -c/-m/-l/-w/-L | file, is_total + only the selected counts |

### 4.2 Plan lowering

`wc -l` on a single input with structured upstream → `PlanFragment::aggregate_count()`; otherwise `opaque`.

### 4.3 Pushdown support

Projection: yes (skip word/char counting when not needed).

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `wc.read` | Read | Path(each operand); files0-from file too |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Output column order is always lines, words, chars, bytes, max-line-length, whatever the flag order.
2. Column width: GNU uses the width of the largest number, but it **pre-computes the width from the file sizes** (via fstat) for regular files. Match it exactly; record from GNU.
3. For a single operand with no total, the width is minimal (1 for stdin).
4. Words are split on whitespace (space, tab, newline, vertical tab, form feed, carriage return) in the C/UTF-8 locale.
5. `-L`: a tab advances to the next multiple of 8; wide characters count 2.

When in doubt: `cargo xtask gnu-run wc -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `wc-basic-stdin` | reads stdin | text |
| `wc-multi-operand` | more than one operand | text |
| `wc-default` | no flags, one file | text |
| `wc-l` | `-l` | text |
| `wc-w` | `-w` | text |
| `wc-c` | `-c` | text |
| `wc-m-utf8` | `-m` on multibyte | text |
| `wc-L-tabs` | `-L` with tabs | text |
| `wc-multi-total` | three files with total | text |
| `wc-total-only` | `--total=only` | text |
| `wc-total-never` | `--total=never` | text |
| `wc-stdin-width` | stdin input width | text |
| `wc-files0-from` | `--files0-from` | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `wc-err-missing-file`, `wc-err-permission`, `wc-err-usage`, `wc-auth-denied`, plus one `wc-actions-<n>` case per row of §5
- structured (G6): `wc-jsonl`, `wc-describe`, `wc-sql-1`, `wc-sql-2`, `wc-select`, `wc-route`, `wc-unknown-field`, `wc-structured-input`
- pipeline (G7): `wc-middle-stage`, `wc-early-close`, `wc-bounded-mem`, `wc-pipefail`, `wc-cancel`, `wc-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff wc` runs these against the standard corpus:

- each flag alone
- -lw
- -lwc
- -mL
- --total=always/only/never/auto with 1 and 3 files

Also run the ported upstream tests (`cargo xtask uutils-tests wc`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `wc -l {corpus:numbers-1e6}`
- `wc {corpus:random-1mib}`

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
| G6 Structured / SQL / routing | SKIP allowed until M3 (SQL) / M4 (routing) | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
