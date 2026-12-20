# `find` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M5 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU findutils 4.9.0 |
| Upstream (`upstream`) | uutils/findutils `src/find` @ `2cb3adea013fbbe4c01750224183c95d8900416f` (tag 0.11.0; `vendor/uutils-findutils/src/find`) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Search for files in a directory hierarchy. The expression tree is lowered into the plan where possible.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-findutils/src/find/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** the find tests under `vendor/uutils-findutils/tests/` (`xtask upstream find --tests` lists them). Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream find --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-H, -L, -P` |  |
| `-maxdepth, -mindepth, -depth, -xdev, -mount` |  |
| `-name, -iname, -path, -ipath, -regex, -iregex, -regextype` |  |
| `-type, -xtype` |  |
| `-size, -empty` |  |
| `-mtime, -atime, -ctime, -mmin, -amin, -cmin, -newer, -newerXY` |  |
| `-user, -group, -uid, -gid, -nouser, -nogroup` |  |
| `-perm` |  |
| `-links, -inum, -samefile` |  |
| `-readable, -writable, -executable` |  |
| `-true, -false, !, -not, -a, -and, -o, -or, ( ), ,` | operators |
| `-prune, -quit` |  |
| `-print, -print0, -printf (common directives), -fprint, -ls` | actions |
| `-delete` | **Delete action** |
| `-exec, -execdir, -ok (no tty: reject -ok)` | **Exec action** |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `-fstype`
- `-context`
- `-ok/-okdir` (tty)
- `-printf %Z`

## 4. Schema

Schema id: `gvnix.find@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `path` | Path | Free | ALL |  |
| 2 | `name` | Path | Free | ALL |  |
| 3 | `depth` | U64 | Free | ALL |  |
| 4 | `kind` | Str | Stat | ALL |  |
| 5 | `size` | U64 | Stat | ALL |  |
| 6 | `mode` | Mode | Stat | UNIX |  |
| 7 | `uid` | U64 | Stat | UNIX |  |
| 8 | `gid` | U64 | Stat | UNIX |  |
| 9 | `owner` | Str | Lookup | ALL |  |
| 10 | `group` | Str | Lookup | UNIX |  |
| 11 | `mtime` | Time | Stat | ALL |  |
| 12 | `atime` | Time | Stat | ALL |  |
| 13 | `ctime` | Time | Stat | UNIX |  |
| 14 | `btime` | Time | Stat | ALL |  |
| 15 | `inode` | U64 | Stat | UNIX |  |
| 16 | `nlink` | U64 | Stat | UNIX |  |
| 17 | `target` | Path | Stat | ALL |  |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | path |
| expression tests | the fields they need |
| downstream needs | req.fields |

### 4.2 Plan lowering

find's own expression is evaluated in the walk, as GNU does (lowering: none): there is no
plan operation for a find test, and the walk already avoids the `stat` behind a test it
does not reach. `-maxdepth`, `-prune` and `-quit` stay in the traversal. What a query adds
is pushed into the walk instead (§4.3). (Until 0.1.0 this card asked for
`PlanFragment::filter(expr)`; the core has no such fragment.)

Rows: only when the expression's only standard-output action is `-print` (or only
`-print0`); `-printf`, `-ls`, `-exec` and mixed terminators make find a text producer
(`line`, `lineno`), so `--sql` on them works on lines.

### 4.3 Pushdown support

Projection: yes. Filter: **yes** (`FilterSupport::Fields(&["path", "name", "depth"])`, api-0.28): a
`--sql` term on those fields is tested before the entry is stat'ed, so a row that fails it
costs no `stat`. It never prunes the traversal: a directory that fails `name LIKE '%.rs'` can
still hold matching files, and the walk goes on into it (only find's own `-prune`,
`-maxdepth` and `-quit` cut the walk). `kind` needs no stat where `readdir` gives `d_type`;
listing it as early is allowed only if the applet then fills it from `d_type` (and stats
when `d_type` is unknown).

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `find.read` | Read | Path(each start point); attr recursive |
| -delete | `find.delete` | Delete | matched paths (runtime authorize_path) |
| -exec/-execdir | `find.exec` | Exec | Path(command) |
| -fprint FILE | `find.write` | Write | Path(FILE) |

## 6. Platform notes

statx (btime) on Linux.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. The default action `-print` applies only when the expression has no action.
2. Operator precedence: `!` > `-a` (implicit) > `-o` > `,`.
3. `-delete` implies `-depth`.
4. `-exec … {} +` batches arguments.
5. Error messages for unreadable directories continue the walk, exit 1.

When in doubt: `cargo xtask gnu-run find -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `find-default` | tree | text |
| `find-name` | `-name '*.txt'` | text |
| `find-type-d` | `-type d` | text |
| `find-size` | `-size +1k` | text |
| `find-mtime` | `-mtime -1` with pinned now | text |
| `find-maxdepth` | `-maxdepth 1` | text |
| `find-or-not` | `\( -name a -o -name b \) ! -type d` | text |
| `find-prune` | `-path ./x -prune -o -print` | text |
| `find-print0` | `-print0` | text |
| `find-printf` | `-printf '%p %s\n'` | text |
| `find-delete` | `-delete` | text |
| `find-exec` | `-exec echo {} \;` | text |
| `find-exec-plus` | `-exec echo {} +` | text |
| `find-unreadable` | error, continues | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `find-err-missing-file`, `find-err-permission`, `find-err-usage`, `find-auth-denied`, plus one `find-actions-<n>` case per row of §5
- structured (G6): `find-jsonl`, `find-describe`, `find-sql-1`, `find-sql-2`, `find-select`, `find-route`, `find-unknown-field`
- pipeline (G7): `find-middle-stage`, `find-early-close`, `find-bounded-mem`, `find-pipefail`, `find-cancel`, `find-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff find` runs these against the standard corpus:

- each test alone
- operator combos
- -L vs -P with symlinks

Also run the ported upstream tests (`cargo xtask uutils-tests find`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `find {corpus:tree-10k} > /dev/null`
- `find {corpus:tree-10k} -name '*.txt' > /dev/null`

## 11. Allowed extra dependencies

- walkdir (or core traversal helper)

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
| G12 Review (Claude) | self-review + owner spot check | [ ] |
