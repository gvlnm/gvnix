# `zip` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M6 |
| Kind | Transform |
| Input | Bytes |
| Output | bytes: the archive with `-`, else one line for each member |
| Compatible with (`gnu_ref`) | n/a in the reference image: Info-ZIP zip 3.0 (Ubuntu 24.04, the host's), compared by hand |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | false (the index of the archive is held in memory) |
| Input ports (`AppletMeta.inputs`) | `in` (the member `-`, or the names of `-@`) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Put files and folders into a zip archive, or replace and delete what is in one.

The program is the `zip` module of `crates/gvnix-archive`. This applet is its name, its actions and its tests.

## 1.1 Upstream reuse (08 §1.1)

None. The `zip` crate (9.10.1, MIT) was looked at and not taken: it finds members by name, so of two with one name only the last is there; it does not see members that lie in each other; it brings its own unpacking, which is not how gvnix writes files. The format is in `crates/gvnix-archive/src/zip`, the codecs are the crates of `crates/gvnix-compress`, and finding the place of a member is shared with `tar`.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `ARCHIVE` | `.zip` is added when its name has no dot; `-`: the output. Without any name: `- -` |
| `NAME…` | what to store; `-`: the stage input, as a member of that name |
| `-r, --recurse-paths` | folders with everything that is in them |
| `-j, --junk-paths` | the last part of names only |
| `-D, --no-dir-entries` | no folders as members of their own |
| `-u, --update` | add files, and replace those that are newer |
| `-f, --freshen` | replace by newer files, add nothing |
| `-d, --delete` | delete the members that match |
| `-m, --move` | remove the files once the archive is complete |
| `-x, --exclude=LIST`, `-i, --include=LIST` | patterns up to the next option or `@`; `-x@FILE`, `-i@FILE`: from a file |
| `-@, --names-stdin` | names from the input, one on each line |
| `-y, --symlinks` | links as links |
| `-X, --no-extra` | no owners, and times only as MS-DOS has them |
| `-T, --test` | the new archive is read back before it takes the place of the old one |
| `-q, --quiet`, `-v, --verbose` | `-v` alone: what this is |
| `-0, --store`, `-1, --compress-1` … `-9, --compress-9` | the level |
| `-Z, --compression-method=NAME` | `store`, `deflate`, `bzip2` |
| `-n, --suffixes=LIST` | endings of files that are only stored |
| `-nw, --no-wild` | names are no patterns |
| `-h, --help`, `--version` | |
| `-g, --grow` | taken, without an effect: the archive is always written anew |

`--store` is zip's own, so the name is claimed (04 §8): gvnix's option of that name is `--gvnix --store=…`.

## 3. Flags — out of scope (pilot)

Refused by name, with status 16, and listed in [LIMITATIONS](../LIMITATIONS.md): encryption (`-e`, `-P`); `-R`, `-FS`, `-DF`, `-U`, `-O`; dates (`-t`, `-tt`, `-o`); line ends (`-l`, `-ll`); comments (`-c`, `-z`); repairing and self-extracting archives (`-F`, `-FF`, `-A`, `-J`); archives in parts (`-s`, `-sp`, `-sb`, `-sv`); `-FI`, `-fz`, `-b`, `-MM`, `-ic`, `-ws`, `-RE`, `-UN`, `-TT`, `-k`, `-S`, `-AS`, `-AC`; what shows and logs (`-sf`, `-su`, `-sU`, `-sc`, `-sd`, `-so`, `-db`, `-dc`, `-dd`, `-dg`, `-ds`, `-du`, `-dv`, `-lf`, `-la`, `-li`, `-L`, `-h2`); taking an option back (`-X-`); the variables `ZIP` and `ZIPOPT`.

## 4. Schema

The output is bytes (`Schema::text()`).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line, lineno |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `zip.read` | Read | Path(archive), Path(each name), Path(each `@FILE`) |
| always | `zip.write` | Write | Path(archive) |
| `-m` | `zip.remove` | Delete | Path(each name) |

Every path is checked again when it is opened, made or removed, as always.

## 6. Platform notes

- Unix: modes, owners and links are stored.
- Windows: names are stored with `/` and without the drive; modes are 644 and 755.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with Info-ZIP zip 3.0)

1. The new archive is a file beside the old one until it is complete; then it takes its place. An error, a signal or a full disk leaves the old one as it was. Info-ZIP does the same, but not with `-g`, which has no effect here.
2. The members keep their order; replaced ones stay where they were, new ones come last. **Different**: what is in a folder is sorted, so the same files give the same archive; zip 3.0 takes them as the disk has them.
3. A member that is taken over is copied as it is, unpacked by nobody: encrypted ones and unknown methods, too. Its header has to agree with the index, else nothing is changed (status 3).
4. Names lose a leading `/`. **Stricter**: also everything up to their last `..`, with a remark; zip 3.0 stores `../x`, which every unzip then has to mend.
5. Two files that would get one name are an error, status 16.
6. Without `-y` a link is stored as what it leads to. **Different**: a link that leads to a folder above it is not followed; zip 3.0 goes around until the name is too long.
7. Packed in no less space means stored. **Different**: for files of every size, not only for small ones.
8. A file is read once; its size is what was read. More than 4 GiB get the fields of zip64, also when a file grew to it.
9. What goes to the output has its sizes after the data, except files up to 1 MiB, whose sizes are known.
10. Times: UTC in the field `UT` (the modification time; zip 3.0 also stores the time of access), and local time in steps of two seconds, rounded up.
11. `-m` removes only what is unchanged since it was read, after the new archive is on the disk.
12. Nothing to do: status 12. A file that cannot be read: 18, and the others are stored. The archive is damaged: 3. Command line: 16.
13. Control characters in names are printed as `^X`; **stricter**: also the characters that turn the direction of a text.

When in doubt: run the reference. Its output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id).

| Case id | What it covers | Suite |
|---|---|---|
| `zip-add` | adding to a new archive | text |
| `zip-output` | the archive to the output | pipeline |
| `zip-delete` | `-d` | text |
| `zip-update` | `-u` with nothing newer | text |
| `zip-exclude` | `-r` with `-x` | text |
| `zip-dotdot` | a name that leads out | edge |
| `zip-damaged` | an archive that is none | errors |

The standard cases:

- errors (G8): `zip-err-missing-file`, `zip-err-permission`, `zip-err-usage`, `zip-auth-denied`, plus one `zip-actions-<n>` case per row of §5
- structured (G6): `zip-jsonl`, `zip-describe`, `zip-sql-1`, `zip-sql-2`, `zip-select`, `zip-route`, `zip-unknown-field`
- pipeline (G7): `zip-middle-stage`, `zip-early-close`, `zip-bounded-mem`, `zip-pipefail`, `zip-cancel`, `zip-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

The reference image has no zip. `applets/zip/tests/files.rs` exchanges archives with the machine's own zip and unzip in both directions, where it has them.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the original (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× + 8 MiB.

- `zip -q - {corpus:numbers-1e6}`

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
