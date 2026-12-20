# `link` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 5) |
| Kind | Effect |
| Input | None |
| Output | none |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/link` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/link`, vendored 2026-12-05) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Make a hard link `FILE2` to an existing `FILE1` by calling `link`: no options. `applets/ln` (merged) is the template for creating links through the core (`gvnix_applet_api::fs::hard_link`), so the auth policy sees the new name (class Write) before it is made. Never `std::fs`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/link/`. Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_link.rs` (and `tests/fixtures/link/` when it exists; when neither exists, say so in `UPSTREAM.md`): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE1 FILE2` | exactly two operands |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

No rows are produced: `link` prints nothing on success.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `link.create` | Write | Path(FILE2); attrs target (FILE1) |

## 6. Platform notes

Windows: `CreateHardLinkW` through the core; NOTES.md.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-05)

1. One operand: `link: missing operand after ‘a’` + `Try 'link --help' for more information.`, exit 1; none: `link: missing operand` + the Try line.
2. Three operands: `link: extra operand ‘c’` + the Try line, exit 1.
3. A missing FILE1: `link: cannot create link 'x' to 'nonexist': No such file or directory`, exit 1 (the new name first, then the target).
4. FILE2 exists: `link: cannot create link 't' to 's': File exists`, exit 1 (never replaced).
5. FILE1 a directory: `link: cannot create link 'dd' to 'd': Operation not permitted`, exit 1.
6. Success: same inode for both names, nothing on stdout, exit 0.
7. FILE1 a symlink: the new name is a hard link to the **symlink itself** (same inode as `lk`, link count 2), not to its target: Linux `link(2)` does not follow. Use the core's no-follow hard link (ask in CONTRACT_REQUEST.md if `fs::hard_link` follows).

When in doubt: `cargo xtask gnu-run link -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `link-basic` | pitfall 6 (check the inode with a structured case or `stat`) | text |
| `link-symlink` | pitfall 7 | text |
| `link-missing` | pitfall 3 | errors |
| `link-exists` | pitfall 4 | errors |
| `link-dir` | pitfall 5 | errors |
| `link-missing-operand` | pitfall 1, both forms | errors |
| `link-extra-operand` | pitfall 2 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff link` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests link`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `link` of one file (setup: create it in the bench row): start-up bound.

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
