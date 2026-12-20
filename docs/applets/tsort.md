# `tsort` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Transform |
| Input | Either |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/tsort` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/tsort`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | false (the whole graph is held) |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / one operand) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Read pairs of tokens (an edge from the first to the second) and print a total order consistent with them; report loops.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/tsort/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_tsort.rs` (and `tests/fixtures/tsort/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE` | at most one operand; none or `-`: standard input |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope (it has no other: `tsort -w` is `invalid option -- 'w'`).

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

`lineno` stays absent: the output is the nodes, not the input lines.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `tsort.read` | Read | Path(the operand) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. Tokens are separated by any whitespace (spaces, tabs, newlines: `a\tb\n  c   d` is the pairs `a b`, `c d`).
2. The order is GNU's algorithm (`tsort.c`: a queue of nodes with no predecessor, in the order nodes were first seen): `x y` / `z w` prints `x z y w`; `a b c d` / `b e` prints `a c b d e`. Port it; never sort another way.
3. `a a` (a self-pair) is a node, no loop: prints `a`, exit 0.
4. A loop: `tsort: -: input contains a loop:` then each member as `tsort: NAME` on stderr, every node still printed, exit 1 (`b a` / `a b` / `c c`: the loop lines, then `c a b`). The `-` is the file's name (`tsort: FILE: input contains a loop:` for an operand).
5. An odd number of tokens: `tsort: -: input contains an odd number of tokens`, nothing printed, exit 1.
6. A second operand: `tsort: extra operand ‘/tmp/f’` + the Try line, exit 1. Empty input: nothing, exit 0.

When in doubt: `cargo xtask gnu-run tsort -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `tsort-chain` | `a b` / `b c` | text |
| `tsort-two-chains` | pitfall 2, first example | text |
| `tsort-branch` | pitfall 2, second example | text |
| `tsort-whitespace` | pitfall 1 | text |
| `tsort-self` | `a a` | text |
| `tsort-loop` | pitfall 4 | text |
| `tsort-odd` | pitfall 5 | errors |
| `tsort-extra-operand` | pitfall 6 | errors |
| `tsort-empty` | empty input | text |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff tsort`: the golden set and generated graphs (a chain, a wide fan-out, a cycle) of a few hundred nodes.

Also run the ported upstream tests (`cargo xtask uutils-tests tsort`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `tsort` of a 100 000-edge random DAG (build it in the case)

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
