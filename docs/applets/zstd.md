# `zstd` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M6 |
| Kind | Transform |
| Input | Bytes |
| Output | bytes; rows with `-l` |
| Compatible with (`gnu_ref`) | n/a in the reference image: zstd 1.5.5 (Ubuntu 24.04, the host's), compared by hand |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Pack files (`f` gives `f.zst`, and stays) or unpack them (`-d`), test them (`-t`), list them (`-l`). Much faster than gzip for the same size.

The original is one program with several names. Most of its messages start with `zstd:` whatever name was used; so do ours. Its other names, `zstdmt` (`zstd -T0`), `zstdless`, `zstdgrep` and the names for other formats, are not in gvnix.

`zstd`, `unzstd` and `zstdcat` are one program in `crates/gvnix-compress` (`zstd` module): options, file handling, messages, the codec. This applet is its `Program`, its actions and its tests. The format is the C library itself (crate `zstd`, which gvnix has for its own databases already).

## 1.1 Upstream reuse (08 §1.1)

None: there is no zstd in uutils. The behaviour is read from the sources of zstd 1.5.5 (`programs/`, BSD) and compared with the program.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; none or `-`: standard input to standard output |
| `-z, --compress` / `-d, --decompress, --uncompress` / `-t, --test` | the direction; the last one wins |
| `-l, --list` | one row for each file (§4), read from its frame headers: nothing is unpacked |
| `-o FILE` | everything into this file; several files are put together after a question |
| `-c, --stdout` | to standard output; the files stay |
| `-k, --keep` / `--rm` | the sources stay (the default) / go when their replacement is complete |
| `-f, --force` | overwrite without a question, follow links, read devices, use the terminal; `-dcf` copies what is not packed |
| `-1` … `-19`, `--ultra -22`, `--fast[=#]` | the level, 3 |
| `--long[=#]` | matches far back: a window of 2^# bytes, 27; when unpacking, windows up to this |
| `-T#, --threads=#`, `--single-thread`, `--auto-threads=KIND` | threads that pack; 0: as many as processors |
| `-B#, --block-size=#` | the piece each thread gets |
| `-M#, --memory=#` (also `--memlimit`, `--memlimit-decompress`) | the largest window when unpacking, 128 MiB |
| `-C, --[no-]check`, `--[no-]content-size` | the checksum (written by default), the size in the header |
| `-r` | directories too, in the order of the names |
| `--exclude-compressed` | files with the ending of a packed one are left alone |
| `--[no-]pass-through` | what is not packed is copied |
| `--format=zstd` | the only format |
| `-q, --quiet` / `-v, --verbose` | fewer, more messages |
| `--no-progress`, `--[no-]sparse`, `--[no-]asyncio`, `--no-dictID`, `--[no-]mmap-dict`, `-n` | taken, nothing to do |
| `-h`, `-H, --help`, `-V, --version` | the original's help, without what gvnix does not have; the core's version text (08 §2) |
| `ZSTD_CLEVEL`, `ZSTD_NBTHREADS` variables | the level, the threads |

## 3. Flags — out of scope (pilot)

Refused with gvnix's message: dictionaries (`-D`, `--train…`, `--maxdict`, `--dictID`, `--patch-from`); the benchmarks (`-b`, `-e`, `-i`, `-S`, `-s`, `-p`, `-P`); `--filelist`; `--output-dir-flat`, `--output-dir-mirror`; `--adapt`; `--zstd=`; `--stream-size`, `--size-hint`, `--target-compressed-block-size`; `--[no-]compress-literals`, `--[no-]row-match-finder`, `--rsyncable`; `--format` other than `zstd`; `--priority`, `--progress`, `--trace`, `--show-default-cparams`; `--list --verbose`.

## 4. Schema

`gvnix.packed@1` with `-l` (`gvnix_compress::packed::PACKED`), one row for each file: `archive`, `name`, `packed_size`, `size` (empty when a frame does not say it), `ratio`, `mtime`, `method` (`zstd`), `members` (the frames), `skips` (the frames that are no data), `check`. The fields only other formats have are not there. Otherwise bytes (`Schema::text()`).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | line, lineno |
| `-l` | archive, name, packed_size, size, ratio, mtime, method, members, skips, check |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `zstd.read` | Read | Path(each operand) |
| without `-c`, `-t`, `-l` | `zstd.write` | Write | Path(each output) |
| `--rm` without `-c`, `-t`, `-l` | `zstd.remove_source` | Delete | Path(each operand) |
| `-f` without `-c`, `-t`, `-l` | `zstd.overwrite` | Delete | Path(each output) |

## 6. Platform notes

Linux; macOS and Windows with the `desktop` feature, as the releases are built: the library is C. Without it the options and `-l` work, packing and unpacking say that the build has no zstd library. The mode, owner and group are kept where the system has them.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with zstd 1.5.5)

1. The sources stay, unless `--rm` is given; `-c` takes `--rm` back.
2. The order of safety: the first header is read before the output is created, so what cannot be unpacked replaces nothing; the output is created exclusively, mode 0600; written; given the times, group, mode, owner of the source; closed; only then the source is removed. A failure or a signal before that removes the output. With `-o` and several sources, or standard input, there is no one source: the output has the usual mode.
3. An output that exists: a question on stderr, the answer from standard input; with `-q`, or when the data comes from standard input, no question and no overwriting.
4. A device or a pipe as `-o` is written to as it is, and never removed.
5. Short options are letters in one word, in which `-T`, `-B`, `-M` and the level take the digits after them and the next letters go on: `-19T4f`. `-o` takes the next word.
6. A frame says what window it needs, up to 2 GiB and more: over 128 MiB is refused without `--long=#` or `-M#`.
7. Frames follow each other; some are not data and are passed over.
8. Statuses: 1 for every error. The remaining files are always worked on.

When in doubt: run the original, `zstd 1.5.5`. Its output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). The reference image has no zstd, so every case is `skip_gnu`: what it expects was compared with the original on a machine that has it. Packed bytes may differ from the original's, so no case compares them.

| Case id | What it covers | Suite |
|---|---|---|
| `zstd-keeps` | both files are there | text |
| `zstd-list` | `-l` | text |
| `zstd-help` | `--help` | edge |
| `zstd-window` | the limit of the window | errors |

The standard cases:

- errors (G8): `zstd-err-missing-file`, `zstd-err-permission`, `zstd-err-usage`, `zstd-auth-denied`, plus one `zstd-actions-<n>` case per row of §5
- structured (G6): `zstd-jsonl`, `zstd-describe`, `zstd-sql-1`, `zstd-sql-2`, `zstd-select`, `zstd-route`, `zstd-unknown-field`
- pipeline (G7): `zstd-middle-stage`, `zstd-early-close`, `zstd-bounded-mem`, `zstd-pipefail`, `zstd-cancel`, `zstd-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

None in the reference image. `applets/zstd/tests/files.rs` exchanges files with the original in both directions, where the machine has it.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the original (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the original's + 8 MiB.

- `zstd -3 -c {corpus:numbers-1e6}`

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
