# `uniq` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5 |
| Kind | Transform |
| Input | Either |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/uniq` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/uniq`) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Report or omit **adjacent** repeated lines.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/uniq/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_uniq.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream uniq --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-c, --count` | prefix counts |
| `-d, --repeated` | only duplicated groups, once |
| `-D` | all duplicated lines |
| `--all-repeated[=METHOD]` | none, prepend, separate |
| `--group[=METHOD]` | separate, prepend, append, both |
| `-f, --skip-fields=N` |  |
| `-s, --skip-chars=N` |  |
| `-w, --check-chars=N` |  |
| `-i, --ignore-case` |  |
| `-u, --unique` | only unique lines |
| `-z, --zero-terminated` |  |
| `[INPUT [OUTPUT]]` | second operand is an **output file** |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.uniq@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `line` | Str | Free | ALL | the line (first of its group) |
| 2 | `count` | U64 | Free | ALL | group size |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | line |
| -c | line, count |
| a query, route or `fmt:` template names `count` | `count` too (projection pushdown, §4.3); the text stays what the flags select |

### 4.2 Plan lowering

`opaque`. uniq only collapses **adjacent** duplicates, so it is **not** `GROUP BY`. Don't lower it to Aggregate.

### 4.3 Pushdown support

Projection pushdown: **yes**. `count` is computed when `req.fields` names it, so
`uniq --sql "WHERE count > 1"` works without `-c` and still prints plain `uniq` text (the
formatter's mask comes from the flags, as in `applets/uname/src/text.rs`). Filter pushdown:
none (a group's `count` is known only when the group ends).

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `uniq.read` | Read | Path(INPUT) |
| OUTPUT given | `uniq.write` | Write | Path(OUTPUT) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. `-c` format is `%7d ` + line (GNU).
2. Field skipping: fields are runs of blanks followed by non-blanks.
3. Only adjacent duplicates: `a b a` stays 3 lines.
4. OUTPUT is written with `ctx.fs().open_write` (truncate).
5. A group's row is emitted when the group ends (the next different line or EOF); memory is
   one group's first line, never the group (`-D` and `--group` stream the lines through).
6. `-c` with `-D` or `--all-repeated` is a usage error in GNU ("printing all duplicated lines
   and repeat counts is meaningless"); check every such combination with `gnu-run`.
7. Error records carry `errno`/`code` (build them with `.io(&e)`, 04 §8).

When in doubt: `cargo xtask gnu-run uniq -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `uniq-basic-stdin` | reads stdin | text |
| `uniq-multi-operand` | more than one operand | text |
| `uniq-basic` | adjacent dups | text |
| `uniq-c` | `-c` | text |
| `uniq-d` | `-d` | text |
| `uniq-D` | `-D` | text |
| `uniq-u` | `-u` | text |
| `uniq-i` | `-i` | text |
| `uniq-f1` | `-f 1` | text |
| `uniq-s2` | `-s 2` | text |
| `uniq-w3` | `-w 3` | text |
| `uniq-group` | `--group=both` | text |
| `uniq-all-repeated-sep` | `--all-repeated=separate` | text |
| `uniq-output-file` | `uniq in out` | text |
| `uniq-non-adjacent` | `a b a` | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `uniq-err-missing-file`, `uniq-err-permission`, `uniq-err-usage`, `uniq-auth-denied`, plus one `uniq-actions-<n>` case per row of §5
- structured (G6): `uniq-jsonl`, `uniq-describe`, `uniq-sql-1`, `uniq-sql-2`, `uniq-select`, `uniq-route`, `uniq-unknown-field`, `uniq-structured-input`
- pipeline (G7): `uniq-middle-stage`, `uniq-early-close`, `uniq-bounded-mem`, `uniq-pipefail`, `uniq-cancel`, `uniq-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff uniq` runs these against the standard corpus:

- each flag alone
- -cd
- -ci
- -u -f1
- -D --all-repeated=prepend

Also run the ported upstream tests (`cargo xtask uutils-tests uniq`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `uniq {corpus:sorted-dups-1e6}`
- `uniq -c {corpus:sorted-dups-1e6}`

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
