# `ls` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M3 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/ls` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/ls`) |
| Platforms | ALL (UNIX fields Absent on Windows) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

List directory contents. **Reference structured applet**: full schema, field activation, projection pushdown, text formatter.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/ls/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_ls.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream ls --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-a, --all` | include entries starting with `.` |
| `-A, --almost-all` | like -a without `.` and `..` |
| `-d, --directory` | list directories themselves |
| `-l` | long format |
| `-g` | like -l without owner |
| `-o` | like -l without group |
| `-n, --numeric-uid-gid` | numeric ids in -l |
| `-h, --human-readable` | sizes like 1K 234M |
| `--si` | powers of 1000 |
| `-s, --size` | allocated blocks |
| `-i, --inode` | inode number |
| `-S` | sort by size, largest first |
| `-t` | sort by time, newest first |
| `-U` | no sorting |
| `-X` | sort by extension |
| `-v` | natural (version) sort |
| `-r, --reverse` | reverse sort |
| `-R, --recursive` | recurse |
| `-1` | one per line |
| `-C` | columns (terminal default) |
| `-F, --classify` | append indicator |
| `-p` | append / to directories |
| `-L, --dereference` | follow symlinks |
| `--time=WORD` | atime/access/use, ctime/status, birth/creation, mtime |
| `-u` | use atime |
| `-c` | use ctime |
| `--time-style=STYLE` | full-iso, long-iso, iso, locale, +FORMAT |
| `--full-time` | -l --time-style=full-iso |
| `--group-directories-first` | dirs before files |
| `-Q, --quote-name` | double-quote names |
| `--quoting-style=WORD` | literal, shell, shell-always, shell-escape, c, escape |
| `-w, --width=COLS` | output width |
| `--color[=WHEN]` | since 0.2.0: `always`, `auto`, `never`; `LS_COLORS`, else GNU's own colours when `TERM` or `COLORTERM` allows |
| `--icons[=WHEN]` | gvnix's own, since 0.3.0: `always`, `auto`, `never`; `GVNIX_ICONS`: `nerd` (default, needs a Nerd Font) or `emoji` |
| `-b`, `-N`, `-q`, `--show-control-chars` | shortcuts of the quoting styles above (`escape`, `literal`, `?` for control characters) |
| `-G`, `-f` | no group in `-l`; `-f` is `-a -U` and turns off `-l`/`-s`, as GNU |
| `-H`, `--dereference-command-line-symlink-to-dir` | GNU's command-line dereference rules |
| `--file-type`, `-T COLS`, `--sort=WORD` | `--sort` takes `none`, `time`, `size`, `extension`, `version` (argmatch prefixes) |
| `QUOTING_STYLE`, `TIME_STYLE`, `COLUMNS`, `TABSIZE` | the environment defaults GNU reads |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `-x`
- `-m`
- `--format`
- `--hyperlink`
- `-Z/--context`
- `-k`
- `--block-size`
- `-D/--dired`
- `--indicator-style`
- `--hide`
- `-I/--ignore`
- `-B`
- `--zero`, `--author`, `--sort=width` (GNU 9.4 options the card does not list)
- the ACL/security-context marker after the mode string (`+`, `.`), `BLOCK_SIZE`/`LS_BLOCK_SIZE`

Time zones are in scope since api-0.92: the zone is `ctx.tz()` (zone files, `/etc/localtime`, POSIX rules, as glibc).

## 4. Schema

Schema id: `coreutils.ls@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `name` | Path | Free | ALL | entry name as listed |
| 2 | `path` | Path | Free | ALL | path relative to the operand |
| 3 | `dir` | Path | Free | ALL | directory being listed (group key for -R) |
| 4 | `kind` | Str | Stat | ALL | file/dir/symlink/fifo/socket/block/char/other |
| 5 | `size` | U64 | Stat | ALL | size in bytes |
| 6 | `blocks` | U64 | Stat | UNIX | allocated 1K blocks (GNU -s units) |
| 7 | `mode` | Mode | Stat | UNIX | permission bits |
| 8 | `mode_str` | Str | Stat | ALL | `-rw-r--r--` rendering |
| 9 | `nlink` | U64 | Stat | UNIX | hard links |
| 10 | `uid` | U64 | Stat | UNIX | owner id |
| 11 | `gid` | U64 | Stat | UNIX | group id |
| 12 | `owner` | Str | Lookup | ALL | owner name |
| 13 | `group` | Str | Lookup | UNIX | group name |
| 14 | `inode` | U64 | Stat | UNIX | inode |
| 15 | `mtime` | Time | Stat | ALL | modification time |
| 16 | `atime` | Time | Stat | ALL | access time |
| 17 | `ctime` | Time | Stat | UNIX | status change time |
| 18 | `btime` | Time | Stat | ALL | birth time if the FS provides it (statx on Linux), else Null |
| 19 | `target` | Path | Stat | ALL | symlink target (Null for non-links) |
| 20 | `indicator` | Str | Stat | ALL | `/`, `*`, `@`, `\|`, `=` for -F/-p |
| 21 | `major` | U64 | Stat | UNIX | device major number (Null unless a block or character device) |
| 22 | `minor` | U64 | Stat | UNIX | device minor number (Null unless a block or character device) |
| 23 | `target_indicator` | Str | Stat | ALL | with -l and -F: the indicator of a symlink's target |
| 24 | `color_key` | Str | Stat | ALL | the `LS_COLORS` key `--color` uses |
| 25 | `target_color_key` | Str | Stat | ALL | the same for what a symlink points to (Null for non-links) |

Side rows (`Output::side_row`), schema `coreutils.ls.group@1` = `{event: "start"|"end", dir: Path (Null for the file operands), header: Bool, more: Bool, now: Time}`: where each group of the listing starts and ends. The formatter needs them to print headers, `total` lines, empty directories and GNU's blank lines from rows alone, and to write a group before a message that follows it. They are not data: `--sql`/`--select` pass them through when the result keeps this schema and drop them otherwise.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | name, path, dir |
| -F / -p | + kind, indicator, mode |
| -l / -g / -o | + kind, mode, mode_str, nlink, owner and uid (not -g), group and gid (not -o), size, blocks (the `total` line), mtime, target, major, minor; + target_indicator with -F/--file-type |
| -n | uid/gid without owner/group (the ids are GNU's fallback when a name cannot be looked up, so -l carries both) |
| -s | + blocks |
| -i | + inode |
| --time=X / -u / -c | + that time (replaces mtime in -l) |
| -S / -t | + size / time used for sorting |
| --color | + color_key, with -l target_color_key, only when the rows end as `ls`'s own text (`Requirements::text`) |
| --icons | + kind, mode, only when the rows end as `ls`'s own text |
| downstream needs | anything in `req.fields` (projection pushdown) |

### 4.2 Plan lowering

Sorting is per directory (`dir` is the group key): `-S` → Sort(size desc), `-t` → Sort(time desc), default → Sort(name, locale collation: 02 §11.1; byte order under C/C.UTF-8), `-r` reverses, `-U` none. Expressed as `PlanFragment::sort_within(dir, keys)`.

### 4.3 Pushdown support

Projection pushdown: **yes** (skip `getpwuid`/`statx` when not needed). Filter pushdown: no (pilot).

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `ls.read` | Read | Path(each operand) |
| -R | `ls.read` | Read | attr recursive=true; sub-paths via authorize_path |

## 6. Platform notes

statx for btime on Linux via `ctx.sys()`; Windows attrs Absent for UNIX fields.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Non-tty default is `-1`; the tests run non-tty. `-C` output must match GNU for `-w 80`.
2. `-l` column widths are computed per directory listing, and a `total N` line comes first.
3. Time format in `-l`: dates within 6 months show `Mon DD HH:MM`, older ones `Mon DD  YYYY`, relative to `ctx.now()`.
4. Quoting style when stdout is not a tty is `literal` unless `QUOTING_STYLE` is set; names with newlines need care.
5. Operands: files are listed first, then directories each with a `dir:` header when there's more than one operand or `-R`.

6. Which entries are stat'ed follows GNU's `format_needs_stat`/`format_needs_type`/`check_symlink_mode` (`gobble_file`): `ls -L d` with a dangling link prints no error, `ls -lL d` lists it with `?` fields and exits 1.
7. `-f`/`-U -a` print `.` and `..` in readdir order (`AuthFs::read_dir_all`); `-i` uses `d_ino`.
8. `-u`/`-c`/`--time=WORD` without `-l` sort by that time (GNU 9.4).

When in doubt: `cargo xtask gnu-run ls -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases. Long listings use `-n` (owner and group names differ between the host and the reference container; the ids are the same) and pin every shown time with `mtime:`.

| Case id | What it covers | Suite |
|---|---|---|
| `ls-l-basic` | `-l` on a small tree | text |
| `ls-la-dotfiles` | `-la` | text |
| `ls-lh` | `-lh` sizes | text |
| `ls-lS-r` | `-lSr` | text |
| `ls-lt` | `-lt` with pinned mtimes | text |
| `ls-R` | `-R` tree | text |
| `ls-d` | `-d` on dirs | text |
| `ls-F` | `-F` indicators | text |
| `ls-full-time` | `--full-time` | text |
| `ls-i-s` | `-s` (the inode column is compared by the review probe: inode numbers differ between the recorded and the live materialisation) | text |
| `ls-weird-names` | spaces, newline, leading dash | text |
| `ls-multi-operand` | files and dirs mixed | text |
| `ls-C-w80` | `-C -w 80` | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `ls-err-missing-file`, `ls-err-permission`, `ls-err-usage`, `ls-auth-denied`, plus one `ls-actions-<n>` case per row of §5
- structured (G6): `ls-jsonl`, `ls-describe`, `ls-sql-1`, `ls-sql-2`, `ls-select`, `ls-route`, `ls-unknown-field`
- pipeline (G7): `ls-middle-stage`, `ls-early-close`, `ls-bounded-mem`, `ls-pipefail`, `ls-cancel`, `ls-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff ls` runs these against the standard corpus:

- each flag alone (but `-i`: each side lists its own copy of the input, so inode numbers differ; `--full-time`: the copies are seconds apart)
- -lA (-la lists `..`, which is each side's own scratch directory)
- -lh
- -lSr
- -ltr
- -lR
- -1F
- -ln
- -l --time=birth
- -l --time-style=long-iso

Also run the ported upstream tests (`cargo xtask uutils-tests ls`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `ls -lR {corpus:tree-10k}`
- `ls -1 {corpus:dir-100k}`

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
| G12 Review (Claude) | self-review + owner spot check | [ ] |
