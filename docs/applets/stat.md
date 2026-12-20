# `stat` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/stat` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/stat`) |
| Platforms | ALL (UNIX fields Absent on Windows; -f Linux only) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Display file or file-system status.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/stat/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_stat.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream stat --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-L, --dereference` |  |
| `-f, --file-system` | file-system status (Linux) |
| `-c, --format=FORMAT` | directives below |
| `--printf=FORMAT` | with escapes, no newline |
| `-t, --terse` |  |
| `format directives` | %n %N %s %b %B %f %F %a %A %u %U %g %G %h %i %d %D %x %X %y %Y %z %Z %w %W %o %t %T %m %C(→ unsupported) |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `%C` (SELinux context)
- `--cached`

## 4. Schema

Schema id: `coreutils.stat@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `path` | Path | Free | ALL |  |
| 2 | `kind` | Str | Stat | ALL |  |
| 3 | `size` | U64 | Stat | ALL |  |
| 4 | `blocks` | U64 | Stat | UNIX |  |
| 5 | `io_block` | U64 | Stat | UNIX |  |
| 6 | `dev` | U64 | Stat | UNIX |  |
| 7 | `inode` | U64 | Stat | UNIX |  |
| 8 | `nlink` | U64 | Stat | UNIX |  |
| 9 | `mode` | Mode | Stat | UNIX |  |
| 10 | `mode_str` | Str | Stat | ALL |  |
| 11 | `uid` | U64 | Stat | UNIX |  |
| 12 | `gid` | U64 | Stat | UNIX |  |
| 13 | `owner` | Str | Lookup | ALL |  |
| 14 | `group` | Str | Lookup | UNIX |  |
| 15 | `atime` | Time | Stat | ALL |  |
| 16 | `mtime` | Time | Stat | ALL |  |
| 17 | `ctime` | Time | Stat | UNIX |  |
| 18 | `btime` | Time | Stat | ALL | Null if unknown |
| 19 | `target` | Path | Stat | ALL | symlink target |
| 20 | `rdev` | U64 | Stat | UNIX | the device a block/char special file stands for (`%t %T %r %R`); Null otherwise (review round 1) |
| 21 | `mount` | Path | Lookup | ALL | mount point (`%m`); Null where `ctx.mounts()` is Unsupported (review round 1) |

### 4.0 `-f` schema (review round 1, api-0.65)

With `-f`, rows use a second schema, `coreutils.stat.fs@1` (`define_schema!`, in this order,
append-only). Each field comes from `ctx.fs().statfs` (`FsStats`, api-0.65):

| # | Field | Type | Source | GNU |
|---|---|---|---|---|
| 1 | `path` | Path | the operand | `%n` |
| 2 | `fsid` | U64 | `fsid` | `%i` (hex) |
| 3 | `name_max` | U64 | `name_max` | `%l` |
| 4 | `fs_type` | U64 | `fs_type` (Null off Linux) | `%t` (hex) |
| 5 | `type_name` | Str | `fs_type_name(fs_type)`, else `UNKNOWN (0x…)` | `%T` |
| 6 | `io_size` | U64 | `io_size` | `%s` |
| 7 | `block_size` | U64 | `block_size` | `%S` |
| 8 | `blocks` | U64 | `blocks` | `%b` |
| 9 | `blocks_free` | U64 | `blocks_free` | `%f` |
| 10 | `blocks_avail` | U64 | `blocks_avail` | `%a` |
| 11 | `files` | U64 | `files` | `%c` |
| 12 | `files_free` | U64 | `files_free` | `%d` |

The text is rendered from these rows, as in file mode. `-f -c`/`--printf` activates only the
fields its directives name.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | all fields |
| -c/--printf | only the fields its directives reference |
| downstream needs | req.fields |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

Projection: yes.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `stat.read` | Read | Path(each operand) |

## 6. Platform notes

statx for btime on Linux (`ctx.sys()`). `-f` → `ctx.fs().statfs` (Linux only in the pilot).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. The default multi-line format must match GNU exactly, including `Birth: -` when unknown.
2. Time format `%y`: `2026-01-01 00:00:00.000000000 +0000`.
3. `%N` quoting style follows `QUOTING_STYLE`.
4. The `-t` field order is fixed.

When in doubt: `cargo xtask gnu-run stat -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `stat-default` | default output | text |
| `stat-c-basic` | `-c '%n %s %a'` | text |
| `stat-printf` | `--printf '%n\n'` | text |
| `stat-t` | `-t` | text |
| `stat-L` | `-L` symlink | text |
| `stat-symlink` | without -L | text |
| `stat-dir` | a directory | text |
| `stat-f` | `-f /` | text |
| `stat-times` | `-c '%y %Y %w %W'` | text |
| `stat-missing` | error | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `stat-err-missing-file`, `stat-err-permission`, `stat-err-usage`, `stat-auth-denied`, plus one `stat-actions-<n>` case per row of §5
- structured (G6): `stat-jsonl`, `stat-describe`, `stat-sql-1`, `stat-sql-2`, `stat-select`, `stat-route`, `stat-unknown-field`
- pipeline (G7): `stat-middle-stage`, `stat-early-close`, `stat-bounded-mem`, `stat-pipefail`, `stat-cancel`, `stat-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff stat` runs these against the standard corpus:

- each directive in -c
- -L with each
- -t

Also run the ported upstream tests (`cargo xtask uutils-tests stat`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `stat {corpus:tree-10k}/* > /dev/null`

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
