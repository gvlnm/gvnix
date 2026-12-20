# `tty` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 5) |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/tty` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/tty`, vendored 2026-12-05) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the file name of the terminal on standard input. The name comes from `RunCtx::stdin_tty_name(stdin_tty)` (api-0.122): pass `ParseCtx::stdin_tty` (carry it from `parse()` into the args), so a stage that reads a pipe or a `<` file is not on a terminal even when the process's stdin is one. Test hook `GVNIX_TEST_TTY=NAME` (empty: not a terminal). `applets/whoami` (merged) is the template.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/tty/`. Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_tty.rs` (and `tests/fixtures/tty/` when it exists; when neither exists, say so in `UPSTREAM.md`): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-s, --silent, --quiet` | print nothing; only the exit status |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `tty.read` | Read | None |

## 6. Platform notes

Windows: the core returns `Unsupported` there and the applet prints `not a tty` (status 1); NOTES.md.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-05)

1. On a terminal: its name (`/dev/pts/0`) and a newline, exit 0.
2. Not a terminal: `not a tty` on **stdout** (not an error message), exit 1.
3. `-s`: nothing printed; exit 0 on a terminal, 1 if not.
4. An operand: `tty: extra operand ‘x’` + `Try 'tty --help' for more information.`, exit **2** (GNU's `TTY_FAILURE`, not 1); an unknown option also exits 2.
5. In a gvnix pipeline `echo | tty` is `not a tty` (the stage reads the pipe): a pipeline golden checks it.

When in doubt: `cargo xtask gnu-run tty -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `tty-terminal` | pitfall 1 (`GVNIX_TEST_TTY=/dev/pts/0`; `skip_gnu`: the reference run has no terminal) | text |
| `tty-not-a-tty` | pitfall 2 | text |
| `tty-silent` | pitfall 3, both outcomes | text |
| `tty-extra-operand` | pitfall 4 | errors |
| `tty-bad-option` | pitfall 4: exit 2 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff tty` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests tty`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `tty`: start-up bound.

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
