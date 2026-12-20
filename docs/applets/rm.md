# `rm` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5 |
| Kind | Effect |
| Input | Bytes: answers to prompts only (stdin, as GNU `yesno()`) |
| Output | Rows (-v) |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/rm` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/rm`) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (prompt answers) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Remove files or directories.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/rm/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_rm.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream rm --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-f, --force` |  |
| `-r, -R, --recursive` |  |
| `-d, --dir` | remove empty dirs |
| `-v, --verbose` |  |
| `--preserve-root[=all]` | default |
| `--no-preserve-root` | **Admin action** |
| `--one-file-system` |  |
| `-i` | prompt before every removal (owner's decision 2026-11-16: GNU's behaviour wins) |
| `-I` | prompt once before removing more than three files, or when removing recursively |
| `--interactive[=WHEN]` | `never`, `no`, `none`, `once`, `always`, `yes` (GNU's `argmatch`, abbreviations included) |

Prompts are written to stderr without a newline and the answer is one line read from the
stage's stdin (GNU `yesno()`: yes when it starts with `y`/`Y`, per the C locale). Without
`-i`/`-I`, a write-protected file that is not a symbolic link is asked about when stdin
is a terminal (`ParseCtx::stdin_tty`, api-0.53) and `-f` is not given, exactly as
`src/remove.c` `prompt()` does. With stdin not a terminal, nothing is asked.

## 3. Flags — out of scope (pilot)

None. (`---presume-input-tty` is GNU's hidden test hook, not an option: refuse it as GNU
does, `unrecognized option`.)

## 4. Schema

Schema id: `coreutils.rm@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `path` | Path | Free | ALL |  |
| 2 | `kind` | Str | Free | ALL | file / dir |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| -v | path, kind |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `rm.delete` | Delete | Path(each operand); attrs recursive, force |
| --no-preserve-root | `rm.delete_root` | Admin | Path(/) |

## 6. Platform notes

None (use `ctx.fs()`).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. `rm -r /` refused by default: `it is dangerous to operate recursively on '/'`.
2. `rm .` / `rm ..` refused.
3. `-f` suppresses missing-file errors and the exit status stays 0.
4. Recursive removal: depth-first; report each failure and continue.
5. Every sub-path goes through `authorize_path` (Delete).
6. **Walk by handle** (api-0.53): `AuthFs::open_dir` and `DirHandle::{entries, metadata_at,
   open_dir_at, remove_at}`, never a path per entry. A path walk can be redirected by a
   directory swapped for a symbolic link mid-walk (rm's review measured 12,623 of 20,000
   files deleted outside the tree; GNU: 0), and it cannot reach entries past `PATH_MAX`.
7. The prompts' exact texts and their order come from `src/remove.c` (`prompt()`,
   `write-protected`, `descend into`, `remove … directory`) and `src/rm.c` (`-I`: `remove
   N arguments?` / `remove N arguments recursively?`). Measure them with `gnu-run`.
8. `rm -foo` where the file `-foo` exists: GNU adds `Try 'rm ./-foo' to remove the file
   '-foo'.` before the "Try --help" line (`AppletImpl::usage_note`, api-0.53).

When in doubt: `cargo xtask gnu-run rm -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `rm-file` | remove a file | text |
| `rm-r` | `-r` tree | text |
| `rm-d-empty` | `-d` empty dir | text |
| `rm-d-nonempty` | error | errors |
| `rm-f-missing` | `-f` missing file | text |
| `rm-missing` | error without -f | errors |
| `rm-dir-no-r` | error | errors |
| `rm-v` | `-rv` | text |
| `rm-root` | `rm -r /` refused (run in a sandbox only!) | errors |
| `rm-dot` | `rm -r .` refused | errors |
| `rm-i-yes` | `-i` with `y` on stdin | text |
| `rm-i-no` | `-i` with `n` on stdin | text |
| `rm-I-many` | `-I` with four operands | text |
| `rm-ri-descend` | `-ri` prompts for descending and removing | text |
| `rm-leading-hyphen` | `rm -x` with a file `-x` | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `rm-err-missing-file`, `rm-err-permission`, `rm-err-usage`, `rm-auth-denied`, plus one `rm-actions-<n>` case per row of §5
- structured (G6): `rm-jsonl`, `rm-describe`, `rm-sql-1`, `rm-sql-2`, `rm-select`, `rm-route`, `rm-unknown-field`
- pipeline (G7): `rm-middle-stage`, `rm-early-close`, `rm-bounded-mem`, `rm-pipefail`, `rm-cancel`, `rm-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff rm` runs these against the standard corpus:

- the golden set

Also run the ported upstream tests (`cargo xtask uutils-tests rm`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `rm -r {corpus:tree-10k}`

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
