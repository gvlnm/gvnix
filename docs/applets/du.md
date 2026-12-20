# `du` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/du` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/du`) |
| Platforms | ALL (inode/hard-link logic UNIX) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Estimate file space usage. **The routing showcase**: `du -a /data --out_MaxFiles='size > 1M AND btime >= now() - 7d'`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/du/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_du.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream du --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-a, --all` | files too |
| `-s, --summarize` |  |
| `-c, --total` |  |
| `-h, --human-readable, --si` |  |
| `-k, -m, -B, --block-size=SIZE` |  |
| `-b, --bytes` | --apparent-size --block-size=1 |
| `--apparent-size` |  |
| `-d, --max-depth=N` |  |
| `-x, --one-file-system` |  |
| `-L, -P, -H, -D` | -D is the same as -H |
| `--exclude=PATTERN, -X FILE` |  |
| `-t, --threshold=SIZE` |  |
| `--time[=WORD], --time-style=STYLE` |  |
| `-0, --null` |  |
| `--inodes` |  |
| `-l, --count-links` |  |
| `--files0-from=F` |  |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.du@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `path` | Path | Free | ALL |  |
| 2 | `size` | U64 | Stat | ALL | disk usage in bytes (or apparent size with --apparent-size) |
| 3 | `apparent_size` | U64 | Stat | ALL |  |
| 4 | `blocks` | U64 | Stat | UNIX | in --block-size units as printed |
| 5 | `inodes` | U64 | Stat | ALL | with --inodes |
| 6 | `depth` | U64 | Free | ALL | 0 = operand |
| 7 | `kind` | Str | Stat | ALL | file / dir |
| 8 | `mtime` | Time | Stat | ALL | with --time (max over subtree for dirs) |
| 9 | `btime` | Time | Stat | ALL | birth time of the entry itself; Null if unknown |
| 10 | `is_total` | Bool | Free | ALL | the -c row |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | path, size, blocks, depth, kind |
| --apparent-size/-b | + apparent_size |
| --inodes | + inodes |
| --time | + mtime |
| downstream needs | req.fields (e.g. btime from a route condition) |

### 4.2 Plan lowering

`-t SIZE` → `PlanFragment::filter(size >= SIZE)` (negative SIZE → `<=`). `-d N` stays in-applet (it affects traversal).

### 4.3 Pushdown support

Projection: yes. Filter: `depth` predicates may prune traversal.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `du.read` | Read | Path(each operand); attr recursive; sub-paths via authorize_path |

## 6. Platform notes

statx for btime on Linux. Hard-link dedup by (dev, inode) for entries with nlink > 1 (UNIX).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Directory sizes include their subtree; the output order is post-order (children before the parent).
2. Hard links are counted once unless -l (only nlink > 1 entries are tracked, so memory stays small).
3. Size rounding in -h: GNU rounds **up** (ceiling).
4. Unreadable directories: error message plus the partial size, exit 1.

When in doubt: `cargo xtask gnu-run du -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `du-multi-operand` | more than one operand | text |
| `du-default` | tree | text |
| `du-a` | `-a` | text |
| `du-s` | `-s` | text |
| `du-sh` | `-sh` | text |
| `du-c` | `-c` two operands | text |
| `du-d1` | `-d 1` | text |
| `du-b` | `-b` | text |
| `du-apparent` | `--apparent-size` | text |
| `du-k-m` | `-k`, `-m` | text |
| `du-t` | `-t 10K` | text |
| `du-exclude` | `--exclude='*.log'` | text |
| `du-time` | `--time` | text |
| `du-hardlinks` | hard links counted once | text |
| `du-null` | `-0` | text |
| `du-unreadable` | error with partial size | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `du-err-missing-file`, `du-err-permission`, `du-err-usage`, `du-auth-denied`, plus one `du-actions-<n>` case per row of §5
- structured (G6): `du-jsonl`, `du-describe`, `du-sql-1`, `du-sql-2`, `du-select`, `du-route`, `du-unknown-field`
- pipeline (G7): `du-middle-stage`, `du-early-close`, `du-bounded-mem`, `du-pipefail`, `du-cancel`, `du-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff du` runs these against the standard corpus:

- each flag alone
- -ah
- -sc
- -ad 1
- -b -a

Also run the ported upstream tests (`cargo xtask uutils-tests du`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `du -s {corpus:tree-10k}`
- `du -a {corpus:tree-10k} > /dev/null`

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
