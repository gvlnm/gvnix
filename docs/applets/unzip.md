# `unzip` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M6 |
| Kind | Transform |
| Input | Bytes |
| Output | `-l`, `-v`, `-Z`: `gvnix.zip`@1, else bytes |
| Compatible with (`gnu_ref`) | n/a in the reference image: Info-ZIP unzip 6.0 (Ubuntu 24.04, the host's), compared by hand |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | false (the index of the archive is held in memory) |
| Input ports (`AppletMeta.inputs`) | `in` (the archive with the name `-`; else the answers to questions) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

List, test and unpack the members of a zip archive.

The program is the `zip` module of `crates/gvnix-archive`. This applet is its name, its actions and its tests.

## 1.1 Upstream reuse (08 §1.1)

None. The `zip` crate (9.10.1, MIT) was looked at and not taken: it finds members by name, so of two with one name only the last is there; it does not see members that lie in each other; it brings its own unpacking, which is not how gvnix writes files. The format is in `crates/gvnix-archive/src/zip`, the codecs are the crates of `crates/gvnix-compress`, and finding the place of a member is shared with `tar`.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `ARCHIVE` | as named, or with `.zip` or `.ZIP` after it; `-`: the stage input (§7.1) |
| `MEMBER…` | patterns; without any: all members |
| `-l, --list`, `-v, --verbose` | lists. `-v` alone: what this is |
| `-Z, --zipinfo` | the list of zipinfo; after it `-1`, `-2`, `-s`, `-h`, `-t` |
| `-t, --test` | read all, write nothing |
| `-p, --pipe`, `-c, --stdout` | the contents to the output, `-c` with names |
| `-z, --comment` | the comment of the archive |
| `-d, --directory=DIR` | where to unpack; the last part of its name is made |
| `-x, --exclude=LIST` | patterns up to the next option |
| `-n, --never-overwrite`, `-o, --overwrite` | without one of them it asks |
| `-f, --freshen`, `-u, --update` | only what is newer than the file; `-f` makes no new ones |
| `-j, --junk-paths` | no folders |
| `-C, --ignore-case` | upper and lower case are the same |
| `-q, --quiet` | twice: nothing but errors |
| `-X, --restore-owner` | the owners in the archive |
| `-K, --keep-special` | set-ID and sticky bits |
| `-D, --no-dir-times` | no times for folders; twice: for nothing |
| `--max-ratio=N` | gvnix's own: how many times larger than the archive its contents may be (200, counted from 1 GiB on; 0: no limit) |
| `--max-input=SIZE` | gvnix's own: how much of the stage input is stored (8G) |
| `-h, --help`, `--version` | |
| `-b, --binary` | taken, without an effect: contents are never changed |

## 3. Flags — out of scope (pilot)

Refused by name, with status 10, and listed in [LIMITATIONS](../LIMITATIONS.md): encrypted members (`-P`); changing contents or names (`-a`, `-L`, `-s`, `-U`, `-V`, `-O`, `-I`); `-B`, `-M`, `-T`, `-W`, `-$`; `-:` and `-^`, which switch off the protection against names; the other options of zipinfo (`-m`, `-l`, `-v`, `-M`, `-T`, `-z`); several archives at once (`'*.zip'`); archives in parts; the variables `UNZIP`, `UNZIPOPT` and `ZIPINFO`; the methods shrink, reduce, implode, deflate64, PPMd and WavPack.

## 4. Schema

`gvnix.zip`@1, one row per member with `-l`, `-v` and `-Z`. Snapshot key: `archive`, `path`.

| Field | Type | Cost | Meaning |
|---|---|---|---|
| archive | Path | Free | the archive as given (`-` for the stage input) |
| path | Path | Free | the member's name, with a slash at the end of a folder's |
| kind | Str | Free | file, dir, symlink |
| size | U64 | Free | bytes of the file |
| packed | U64 | Free | bytes of its data in the archive |
| method | Str | Free | stored, deflate, bzip2, lzma, zstd, xz, …; else its number |
| coded | Str | Free | the method as `unzip -v` prints it, with the level |
| mode | Mode | Free | permission bits; made up for archives from Windows |
| uid, gid | U64 | Free | owner and group; null when none are stored |
| mtime | Time | Free | modification time; null when it is no date |
| crc | Str | Free | CRC-32 of the contents, in hexadecimal |
| encrypted | Bool | Free | its data is encrypted |
| comment | Str | Free | the comment of the member; null when there is none |
| made | Str | Free | what made the member: version of the format and system |
| marks | Str | Free | zipinfo's two letters |
| offset | U64 | Free | where the member starts in the file |
| bits | U64 | Free | the stored mode with the type of file; only for the text or when asked for |

Otherwise: bytes (`Schema::text()`).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| `-l`, `-v`, `-Z` | all but `bits`, which comes with text output or when it is named |
| else | line, lineno |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None: the index is read whole.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `unzip.read` | Read | Path(archive) |
| unpacking | `unzip.extract` | Write | Path(the folder of `-d`, else `.`) |
| unpacking without `-n` | `unzip.overwrite` | Delete | the same |
| unpacking with `-X` | `unzip.set_owner` | Admin | the same |

Every path is checked again when it is opened, made or removed, as always.

## 6. Platform notes

- Unix: everything.
- Windows: no owners and modes; names that mean something else there (`C:x`, `NUL`, `a?`) are not unpacked, and links need the rights for them.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with Info-ZIP unzip 6.0)

Safety comes first; where we are stricter than unzip 6.0 it says so.

1. The index of an archive is at its end. An archive from a pipe, a web address or S3 is stored first: up to 8 MiB in memory, then in a temporary file without a name, up to `--max-input`. unzip 6.0 reads no pipes.
2. The index says what the members are. **Stricter**: a header that names another method, size or checksum is an error for that member; another name only a warning, as in unzip 6.0.
3. Members that lie in each other end the command before anything is unpacked, status 12, as in the patched unzip 6.0 of the distributions.
4. From 1 GiB on, the contents may have 200 times the size of the archive; more ends the command, status 12. `--max-ratio` changes it. A member never gets more bytes than the index says.
5. Names: a leading `/` and every `..` are cut out with a warning, status 1, as in unzip 6.0. What is left is below the folder.
6. **Stricter**: the way to a member leads through real folders only, opened one from the other. A symbolic link on the way, from the archive or there before, is an error for that member.
7. So links are made at once, wherever they lead. unzip 6.0 makes them at the end and says so; those lines are missing here.
8. **Different**: a damaged file is not left on the disk, and an old file is replaced only when the new one is complete. unzip 6.0 removes the old one first and leaves what came out.
9. **Stricter**: the umask applies to the stored modes. Set-ID and sticky bits only with `-K`.
10. Without an answer to `replace x?` nothing more is replaced, status 1.
11. Names: UTF-8 if the archive says so, or the field `up` belongs to the name, or it is UTF-8 anyway; from MS-DOS and Windows else code page 437. Other bytes stay as they are.
12. Times: UTC from the fields `UT` or NTFS, else local time.
13. Lists and messages show control characters as `^X`. **Stricter**: in the comment of an archive, too, and the characters that turn the direction of a text.
14. Two members with one name: both are listed; the second one asks whether to replace the first.
15. Status: 1 a warning, 2 a damaged member, 3 a damaged archive, 9 no archive, 10 the command line, 11 no such member, 12 a bomb, 50 the disk is full, 81 a method or encryption that is not supported.

When in doubt: run the reference. Its output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id).

| Case id | What it covers | Suite |
|---|---|---|
| `unzip-list` | `-l` | text |
| `unzip-list-long` | `-v` | text |
| `unzip-zipinfo` | `-Z` | text |
| `unzip-zipinfo-names` | `-Z1` | text |
| `unzip-test` | `-t` | text |
| `unzip-pipe` | `-p` | text |
| `unzip-extract` | files and folders | text |
| `unzip-methods` | every method that is read | text |
| `unzip-dotdot` | names that lead out | edge |
| `unzip-through-link` | a link on the way | edge |
| `unzip-overlap` | members that lie in each other | edge |
| `unzip-differs` | a header that says something else | edge |
| `unzip-crc` | a wrong checksum | errors |
| `unzip-encrypted` | an encrypted member | errors |
| `unzip-none` | not an archive | errors |

The standard cases:

- errors (G8): `unzip-err-missing-file`, `unzip-err-permission`, `unzip-err-usage`, `unzip-auth-denied`, plus one `unzip-actions-<n>` case per row of §5
- structured (G6): `unzip-jsonl`, `unzip-describe`, `unzip-sql-1`, `unzip-sql-2`, `unzip-select`, `unzip-route`, `unzip-unknown-field`
- pipeline (G7): `unzip-middle-stage`, `unzip-early-close`, `unzip-bounded-mem`, `unzip-pipefail`, `unzip-cancel`, `unzip-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

The reference image has no unzip. `applets/unzip/tests/files.rs` exchanges archives with the machine's own zip and unzip in both directions, where it has them.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the original (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× + 8 MiB.

- `unzip -v`: the start-up. The corpus has no zip archives; NOTES.md has the measurements with large ones

## 11. Allowed extra dependencies

`gvnix-archive`: the program. It uses `gvnix-compress`, `flate2`, `bzip2` and `lzma-rust2`.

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
