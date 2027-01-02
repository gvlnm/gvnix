# `tar` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M6 |
| Kind | Transform |
| Input | Bytes |
| Output | `-t`: `gvnix.tar`@1, else bytes |
| Compatible with (`gnu_ref`) | GNU tar 1.35 |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (the archive with `-f -` or without `-f`) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Put files and folders into one archive, list what is in it, and unpack it.

The program is the `tar` module of `crates/gvnix-archive`: options, format, walking, unpacking. This applet is its name, its actions and its tests. Compression is the codecs of `crates/gvnix-compress`, so no other program is started.

## 1.1 Upstream reuse (08 §1.1)

None: there is no finished tar in uutils. The `tar` crate gives the layout of the header blocks. Its unpacking is not used: what an archive may do to a disk is decided here (§7). The behaviour is read from the documentation and the sources of GNU tar 1.35 and compared with the program.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-c, --create`, `-x, --extract, --get`, `-t, --list`, `-r, --append`, `-u, --update` | what to do; the last two only with an archive that is not packed |
| `NAME…` | what to store; what to take out |
| `tar xzf A` | the old form: letters without a dash, then their values in order |
| `-f, --file=ARCHIVE` | `-`, or no `-f` and no `TAPE`: the stage input or output |
| `-C, --directory=DIR` | for the names after it; each from the one before |
| `-v, --verbose` | names; twice, or with `-t`: long lines |
| `-z, --gzip, --gunzip, --ungzip`, `-j, --bzip2`, `-J, --xz`, `--zstd` | packed |
| `-a, --auto-compress`, `--no-auto-compress` | by the ending of the archive's name |
| (reading without one of them) | recognised by the first bytes, from a pipe too, where GNU tar stops |
| `--exclude=PATTERN`, `-X, --exclude-from=FILE`, `--exclude-vcs`, `--exclude-backups` | what to leave out |
| `-T, --files-from=FILE`, `--null`, `--no-null`, `--verbatim-files-from`, `--no-verbatim-files-from`, `--unquote`, `--no-unquote` | names from a file; in it `-C`, `--exclude` and `--add-file` |
| `--add-file=FILE` | a name that starts with a dash |
| `--wildcards`, `--no-wildcards`, `--anchored`, `--no-anchored`, `--ignore-case`, `--no-ignore-case`, `--wildcards-match-slash`, `--no-wildcards-match-slash` | how names and patterns are compared |
| `--recursion`, `--no-recursion` | folders with what is in them, or without |
| `--strip-components=N` | without the first N parts of a name |
| `-O, --to-stdout` | the contents to the output |
| `-k, --keep-old-files`, `--skip-old-files`, `--keep-newer-files`, `--overwrite`, `--overwrite-dir`, `-U, --unlink-first` | files that are there already |
| `-p, --preserve-permissions, --same-permissions`, `--no-same-permissions` | the stored mode, or that with the umask |
| `--same-owner`, `--no-same-owner`, `-o` with `-x`, `--numeric-owner` | owners |
| `-m, --touch` | no stored times |
| `-P, --absolute-names` | names as they are; the archive is trusted |
| `--owner=NAME[:ID]`, `--group=NAME[:ID]`, `--mode=CHANGES`, `--mtime=DATE-OR-FILE`, `--clamp-mtime` | what is stored instead of the file's own |
| `--sort=none`, `--sort=name` | the order in folders |
| `-H, --format=gnu`, `ustar`, `pax`, `posix`; `--posix` | the format |
| `-h, --dereference`, `--hard-dereference` | what links lead to, instead of links |
| `--one-file-system`, `--ignore-failed-read` | |
| `-i, --ignore-zeros`, `-b, --blocking-factor=N`, `--record-size=N` | |
| `--full-time`, `--utc`, `--show-transformed-names, --show-stored-names`, `--totals`, `--warning=KEYWORD` | |
| `--usage`, `-?, --help`, `--version` | `--help` and `--version` are the core's (08 §2) |
| `-n, --seek`, `--no-seek`, `-s, --preserve-order`, `-B, --read-full-records`, `--force-local`, `--check-device`, `--no-check-device`, `--delay-directory-restore`, `--no-delay-directory-restore`, `--no-acls`, `--no-selinux`, `--no-xattrs` | taken, without an effect: gvnix always or never does it |

## 3. Flags — out of scope (pilot)

Refused by name, with status 2, and listed in [LIMITATIONS](../LIMITATIONS.md): `-A`, `-d`, `--delete`, `--test-label`; storing files with holes as such (`-S`; they are read); incremental backups (`-g`, `-G`, `--level`); volumes and tapes (`-M`, `-L`, `-F`, `-V`, `-W`, `HOST:FILE`); other compression (`-I`, `-Z`, `--lzip`, `--lzma`, `--lzop`); `--transform`, `--one-top-level`, `--remove-files`, `--to-command`, `--backup`, `-K`, `-N`, `--newer-mtime`, `--occurrence`, `--pax-option`, `--checkpoint`, `-w`, `-l`, `-R`; attributes (`--acls`, `--selinux`, `--xattrs`); `--owner-map`, `--group-map`; `--keep-directory-symlink`, `--no-overwrite-dir`, `--recursive-unlink`; `--exclude-caches`, `--exclude-tag` and `--exclude-ignore` with their relatives; `--quoting-style`; the formats `v7` and `oldgnu`; `--sort=inode`.

## 4. Schema

`gvnix.tar`@1, one row per member with `-t`. Snapshot key: `archive`, `path`.

| Field | Type | Cost | Meaning |
|---|---|---|---|
| archive | Path | Free | the archive as given (`-` for the stage input) |
| path | Path | Free | the name as stored, without slashes at its end |
| name | Path | Free | the name as GNU tar prints it; only for the text or when asked for |
| kind | Str | Free | file, dir, symlink, hardlink, char, block, fifo, volume, continued, unknown |
| flag | Str | Free | the type letter of the header |
| size | U64 | Free | bytes of the file, its holes included |
| stored | U64 | Free | bytes of data in the archive |
| mode | Mode | Free | permission bits |
| uid, gid | U64 | Free | numbers of the owner and group |
| owner, group | Str | Free | their names; null when none are stored |
| mtime | Time | Free | modification time |
| target | Path | Free | where a link leads |
| major, minor | U64 | Free | device numbers |
| format | Str | Free | v7, gnu, ustar, pax |
| offset | U64 | Free | where the member starts in the unpacked archive |

Without `-t`: bytes (`Schema::text()`).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| `-t` | all but `name`, which comes with text output or when it is named |
| else | line, lineno |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None: an archive is read from its start to its end.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `tar.read` | Read | Path(archive) with `-t`, `-x`, `-r`, `-u`; Path(each name) with `-c`, `-r`, `-u` |
| `-c`, `-r`, `-u` | `tar.write` | Write | Path(archive) |
| `-x` without `-O` | `tar.extract` | Write | Path(each `-C` folder, else `.`) |
| `-x` without `-O`, `-k`, `--skip-old-files` | `tar.overwrite` | Delete | the same |
| `-x --same-owner` without `-O` | `tar.set_owner` | Admin | the same |

Every path is checked again when it is opened, made or removed, as always.

## 6. Platform notes

- Unix: everything. Devices only as root. Root sets owners and the stored modes by default, as with GNU tar.
- Windows: no owners; names that mean something else there (`C:x`, `a\b`, `NUL`) are refused.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with GNU tar 1.35)

Safety comes first; where we are stricter than GNU tar it says so.

1. A name loses its leading `/` and, where it is stored or shown, everything up to its last `..`, with GNU's remark, once for each prefix. A member with `..` in its name is not unpacked, status 2. With `-P` nothing of this.
2. **Stricter**: the way to a member leads through real folders only, opened one from the other. A symbolic link on the way, from the archive or there before, is an error for that member. GNU tar follows links that were there. With `-P` they are followed.
3. So links are made at once, wherever they lead. GNU tar makes the suspicious ones at the end.
4. What has the name of a member is removed, never written through. `--overwrite` writes only into a plain file.
5. The target of a hard link goes through 1 and 2.
6. A file has mode 0600 until it is complete; then owner, mode, time. **Different**: an unfinished file is removed (GNU tar leaves it).
7. Without `-p` the mode is that of the archive without the umask and without the set-ID bits. **Stricter**: with root's default `-p`, set-ID bits go when the owner could not be set or is not taken over.
8. Folders get their mode and time at the end, found again without following links and compared with what was made.
9. What an archive says about sizes is limited before memory is used: names 1 MiB, a pax header 16 MiB, a map of holes 1 Mi pieces; `.xz` 1 GiB and `.zst` 128 MiB of memory for unpacking.
10. The size of a pax header counts for where the next member starts, whatever the plain header says.
11. Damaged headers: `Skipping to next header`, the work goes on, status 2. An archive that ends inside of a member ends the command.
12. Names in messages are quoted as GNU does, so that no control character reaches the terminal. **Stricter**: the owners and groups of `-tv`, too.
13. Options work on the names after them. Behind the last name of `-c` they are an error, status 2.
14. Status 1: a file changed or shrank while it was stored. 2: any error. 64: an option that does not exist.

When in doubt: run the reference. Its output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id).

| Case id | What it covers | Suite |
|---|---|---|
| `tar-list` | `-t` | text |
| `tar-list-long` | `-tv` of every kind of member | text |
| `tar-create` | the bytes of an archive | text |
| `tar-extract` | files and folders | text |
| `tar-old-form` | `tar xf` | text |
| `tar-gz` | recognised without `-z` | text |
| `tar-dotdot` | names that lead out | edge |
| `tar-through-link` | a link on the way | edge |
| `tar-cut` | an archive that ends early | errors |

The standard cases:

- errors (G8): `tar-err-missing-file`, `tar-err-permission`, `tar-err-usage`, `tar-auth-denied`, plus one `tar-actions-<n>` case per row of §5
- structured (G6): `tar-jsonl`, `tar-describe`, `tar-sql-1`, `tar-sql-2`, `tar-select`, `tar-route`, `tar-unknown-field`
- pipeline (G7): `tar-middle-stage`, `tar-early-close`, `tar-bounded-mem`, `tar-pipefail`, `tar-cancel`, `tar-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

- listing: archives of each format with each kind of member
- creating: the bytes, for each format and the options of §2 that change them
- `applets/tar/tests/files.rs` exchanges trees with GNU tar in both directions, where the machine has it

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `tar -cf - {corpus:numbers-1e6}`

## 11. Allowed extra dependencies

`gvnix-archive`: the program. It uses `tar` (the crate, for the layout of headers) and `gvnix-compress`.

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
