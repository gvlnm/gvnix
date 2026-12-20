# `cp` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5 |
| Kind | Effect |
| Input | None |
| Output | Rows (-v) |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/cp` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/cp`) |
| Platforms | ALL (ownership: UNIX) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Copy files and directories.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/cp/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_cp.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream cp --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-a, --archive` | -dR --preserve=all |
| `-r, -R, --recursive` |  |
| `-f, --force` |  |
| `-n, --no-clobber` |  |
| `-u, --update[=older]` |  |
| `-l, --link` | hard links |
| `-s, --symbolic-link` |  |
| `-L, -P, -H, -d` | symlink handling |
| `-p, --preserve[=ATTRS]` | mode,ownership,timestamps,links,all |
| `--no-preserve=ATTRS` |  |
| `--parents` |  |
| `--remove-destination` |  |
| `-t DIR, -T` | target dir / no target dir |
| `-v, --verbose` |  |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `-i/--interactive` (needs a tty)
- `-b/--backup`
- `--sparse`
- `--reflink`
- `--attributes-only`
- `-x`
- `-Z/--context`
- `--copy-contents`
- `--strip-trailing-slashes`

## 4. Schema

Schema id: `coreutils.cp@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `src` | Path | Free | ALL | source |
| 2 | `dst` | Path | Free | ALL | destination |
| 3 | `op` | Str | Free | ALL | copy / link / symlink / mkdir / skip |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| -v | src, dst, op |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `cp.read` | Read | Path(each source) |
| always | `cp.write` | Write | Path(destination) |
| -f / --remove-destination | `cp.overwrite` | Delete | Path(destination) |
| -p/-a with ownership | `cp.preserve_owner` | Admin | Path(destination) |
| -r/-R/-a | `cp.read` | Read | attr recursive; sub-paths via authorize_path |

## 6. Platform notes

Ownership via `ctx.fs().set_owner` (UNIX only; Windows unsupported for that attr).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. `cp dir dst` without -r: `cp: -r not specified; omitting directory 'dir'`, exit 1.
2. Copying a file onto itself: `cp: 'a' and 'a' are the same file`.
3. With multiple sources, the target must be a directory.
4. `-n` silently skips existing targets (9.4 semantics: check the exit status with GNU).
5. Preserve timestamps **after** writing the content.
6. Recursive copy must not descend into the destination if it's inside the source.

When in doubt: `cargo xtask gnu-run cp -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `cp-file` | file to file | text |
| `cp-into-dir` | file into dir | text |
| `cp-r` | `-r` tree | text |
| `cp-a` | `-a` with modes and times | text |
| `cp-n` | `-n` | text |
| `cp-u` | `-u` | text |
| `cp-l` | `-l` | text |
| `cp-s` | `-s` | text |
| `cp-parents` | `--parents` | text |
| `cp-t` | `-t dir a b` | text |
| `cp-v` | `-v` | text |
| `cp-same-file` | error | errors |
| `cp-dir-no-r` | error | errors |
| `cp-P-symlink` | `-P` copies the link | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `cp-err-missing-file`, `cp-err-permission`, `cp-err-usage`, `cp-auth-denied`, plus one `cp-actions-<n>` case per row of §5
- structured (G6): `cp-jsonl`, `cp-describe`, `cp-sql-1`, `cp-sql-2`, `cp-select`, `cp-route`, `cp-unknown-field`
- pipeline (G7): `cp-middle-stage`, `cp-early-close`, `cp-bounded-mem`, `cp-pipefail`, `cp-cancel`, `cp-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff cp` runs these against the standard corpus:

- the golden set
- -rL
- -rP
- -p
- --preserve=timestamps

Also run the ported upstream tests (`cargo xtask uutils-tests cp`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `cp -r {corpus:tree-10k} dst`
- `cp {corpus:big-1gb} dst`

## 11. Allowed extra dependencies

- `filetime`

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
