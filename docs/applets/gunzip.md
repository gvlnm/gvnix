# `gunzip` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M6 |
| Kind | Transform |
| Input | Bytes |
| Output | bytes; rows with `-l` |
| Compatible with (`gnu_ref`) | GNU gzip 1.12 |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Unpack files in place (`f.gz` becomes `f`): `gzip -d`.

GNU's `gunzip` is a script that runs `gzip -d "$@"`, so its messages start with `gzip:`, and so do ours. What the core says itself (an unknown option, a query it refuses) starts with the name that was typed.

`gzip`, `gunzip` and `zcat` are one program in `crates/gvnix-compress` (`gzip` module): options, file handling, messages, the codec. This applet is its `Program`, its actions and its tests. Deflate is the `flate2` crate with its Rust backend.

## 1.1 Upstream reuse (08 §1.1)

None: there is no gzip in uutils. The behaviour is read from gzip 1.12's sources and measured with `cargo xtask gnu-run gzip`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; none or `-`: standard input to standard output |
| `-c, --stdout, --to-stdout` | write to standard output, keep the files |
| `-d`, `-1` … `-9`, … | taken, as `gunzip` passes everything to `gzip -d` |
| `-f, --force` | replace an existing output; take links and files with several names; with `-c` copy what is not packed |
| `-k, --keep` | keep the source |
| `-l, --list` | one row for each file: names, sizes, ratio; with `-v` checksum and time |
| `-n, --no-name` / `-N, --name` | do not / do store or restore the name and time |
| `-q, --quiet, --silent` / `-v, --verbose` | no warnings / a line for each file |
| `-r, --recursive` | directories |
| `-S, --suffix=SUF` | another suffix than `.gz` |
| `-t, --test` | unpack to nowhere |
| `--synchronous` | flush each file to the disk before its source is removed |
| `-h, -H, --help`, `-L, --license`, `-V, --version` | `--help`: gzip's text; the other two: the core's version text (08 §2) |
| `-a`, `-b BITS`, `-Z`, `-m`, `-M` | as gzip 1.12, which ignores, ignores, refuses, and has the last two for the time alone |
| `GZIP` variable | options, with gzip's warning |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `--rsyncable`

Also not done: unpacking the other formats GNU gzip reads (`compress`'s `.Z`, `pack`'s `.z`, `compress -H`, a zip archive with one file). They are refused by name.

## 4. Schema

With `-l`: `gvnix.packed@1`, defined in `gvnix-compress` and the same for every compression command. Otherwise bytes (`Schema::text()`).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `archive` | Path | Free | ALL | the packed file as given; `-` for the stage input |
| 2 | `name` | Path | Free | ALL | the name of the unpacked file |
| 3 | `packed_size` | U64 | Free | ALL | bytes of the packed file |
| 4 | `size` | U64 | Free | ALL | bytes when unpacked, all members |
| 5 | `ratio` | F64 | Free | ALL | percent saved |
| 6 | `mtime` | Time | Free | ALL | the packed file's time; with `-N` the stored one |
| 7 | `method` | Str | Free | ALL | `deflate` |
| 8 | `members` | U64 | Free | ALL | packed pieces in the file |
| 9 | `crc` | Str | Free | ALL | CRC-32 of the last member |
| 10 | `last_size` | U64 | Free | ALL | unpacked bytes of the last member: what gzip prints |
| 11 | `overhead` | U64 | Free | ALL | header and trailer of a file with one member |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | line, lineno |
| `-l` | every field; `last_size` and `overhead` only for the text table or when asked for |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `gunzip.read` | Read | Path(each operand); attr `recursive` with `-r` |
| without `-c`, `-t`, `-l` | `gunzip.write` | Write | Path(each output; with `-r` the operand, and each output when it is made) |
| without `-c`, `-t`, `-l`, `-k` | `gunzip.remove_source` | Delete | Path(each operand) |
| `-f` without `-c`, `-t`, `-l` | `gunzip.overwrite` | Delete | Path(each output) |

## 6. Platform notes

The mode, owner and group are kept where the system has them. On Windows a stored name loses a drive letter too.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with gzip 1.12)

1. The order of safety: the output is created exclusively (`O_EXCL`), mode 0600; written; given the times, group, mode, owner of the source; closed; only then the source is removed. A failure or a signal before that removes the output.
2. Statuses: 1 for an error, 2 for a warning. Broken data ends gzip at once, the files after it are not looked at; a file that is not gzip is passed over.
3. `-l` prints the unpacked size of the **last** member and counts no header for a file with several. The text does the same; the rows say `size` for all of them.
4. Messages of broken data start with an empty line.
5. `zcat -f` copies what is not gzip, also after the last member.
6. Trailing zero bytes are ignored without a word, other trailing bytes with a warning (status 2), and the file is unpacked and removed all the same.
7. An existing output is asked about on a terminal; without one it is not overwritten (status 2).

When in doubt: `cargo xtask gnu-run gunzip -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `skip_gnu` cases. Packed bytes differ from GNU's (another deflate), so no case compares them.

| Case id | What it covers | Suite |
|---|---|---|
| `gunzip-in-place` | the file is replaced | text |
| `gunzip-add-suffix` | `gunzip a` finds `a.gz` | text |
| `gunzip-c` | `-c` | text |
| `gunzip-help` | `--help` | edge |
| `gunzip-unknown` | a name without a suffix | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `gunzip-err-missing-file`, `gunzip-err-permission`, `gunzip-err-usage`, `gunzip-auth-denied`, plus one `gunzip-actions-<n>` case per row of §5
- structured (G6): `gunzip-jsonl`, `gunzip-describe`, `gunzip-sql-1`, `gunzip-sql-2`, `gunzip-select`, `gunzip-route`, `gunzip-unknown-field`
- pipeline (G7): `gunzip-middle-stage`, `gunzip-early-close`, `gunzip-bounded-mem`, `gunzip-pipefail`, `gunzip-cancel`, `gunzip-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff gunzip` runs the matrix of `tests/gnu-diff.yaml`. The two directions (ours unpacked by GNU, GNU's by us) are in the pipeline suite and `crates/gvnix-compress/tests`.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `gunzip -c {corpus:numbers-1e6}` packed first

## 11. Allowed extra dependencies

`gvnix-compress`: the shared program.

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
