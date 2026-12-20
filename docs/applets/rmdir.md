# `rmdir` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 5) |
| Kind | Effect |
| Input | None |
| Output | Rows (-v) |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/rmdir` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/rmdir`, vendored 2026-12-05) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Remove empty directories. `applets/mkdir` (merged) is the template for arguments, `-p` and
`-v`; `applets/rm` for removing through the core (`gvnix_applet_api::fs`: `Dir::remove_at(name,
true)`, or `remove_dir`), so the auth policy sees every removal (class Delete) before it
happens. Never `std::fs` (the lint bans it).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/rmdir/`. Reuse is the first choice for the logic
  (the `-p` walk up, the errors); the removal itself goes through the core, as above.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_rmdir.rs`: port every test for an
  in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `DIRECTORY…` | operands, in order; at least one |
| `--ignore-fail-on-non-empty` | a non-empty directory is not an error (exit 0, no message) |
| `-p, --parents` | then remove each parent named in the operand (`a/b/c` → `a/b/c`, `a/b`, `a`) |
| `-v, --verbose` | `rmdir: removing directory, 'NAME'` for each, on stdout |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.rmdir@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `path` | Path | Free | ALL | removed directory |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| -v | path |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `rmdir.delete` | Delete | Path(each operand; with `-p`, each parent too); attrs parents |

## 6. Platform notes

Windows: `RemoveDirectoryW` through the core; a directory that is in use is `Permission denied`-like, as the core maps it.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4, 2026-12-05)

1. Non-empty: `rmdir: failed to remove 'd': Directory not empty`, exit 1; the other operands are still tried.
2. `-p d/e` removes `d/e` then `d`; with `-v`: `rmdir: removing directory, 'a/b'` then `rmdir: removing directory, 'a'` (stdout). `-p` stops at the first parent that cannot be removed: that is an error (exit 1) unless `--ignore-fail-on-non-empty` and the reason is "not empty".
3. `--ignore-fail-on-non-empty x` on a non-empty `x`: nothing printed, exit 0.
4. A file: `rmdir: failed to remove 'x/f': Not a directory`, exit 1.
5. A symlink to a directory: `rmdir lnk` → `failed to remove 'lnk': Not a directory`; `rmdir lnk/` → `failed to remove 'lnk/': Symbolic link not followed` (GNU's special case; never removes the target).
6. No operand: `rmdir: missing operand` + `Try 'rmdir --help' for more information.`, exit 1.
7. Trailing slashes in an operand (`a/b/`) are accepted; `-p a/b/` removes `a/b` then `a`.
8. Never follow a link while walking up with `-p`: the parents are the operand's own text, not resolved.

When in doubt: `cargo xtask gnu-run rmdir -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `rmdir-basic` | one empty directory | text |
| `rmdir-multi` | two, one non-empty (§7.1) | text |
| `rmdir-p` | §7.2 | text |
| `rmdir-pv` | §7.2 with `-v` | text |
| `rmdir-p-stops` | `-p` where a parent is not empty | text |
| `rmdir-ignore-non-empty` | §7.3 | text |
| `rmdir-ignore-p` | `-p --ignore-fail-on-non-empty` | text |
| `rmdir-file` | §7.4 | text |
| `rmdir-symlink` | §7.5, both forms | text |
| `rmdir-missing-operand` | §7.6 | text |
| `rmdir-trailing-slash` | §7.7 | text |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff rmdir` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests rmdir`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `rmdir` of 1000 empty directories given as operands (setup: `mkdir` them in the bench row)

## 11. Allowed extra dependencies

None.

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
