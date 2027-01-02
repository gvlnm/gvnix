# `xz` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M6 |
| Kind | Transform |
| Input | Bytes |
| Output | bytes; rows with `-l` |
| Compatible with (`gnu_ref`) | n/a in the reference image: xz 5.4.5 (Ubuntu 24.04, the host's), compared by hand |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Pack files in place (`f` becomes `f.xz`) or unpack them (`-d`), test them (`-t`), list them (`-l`). The files are smaller than those of gzip and bzip2; packing is slow, unpacking fast.

The original is one program with several names, and its messages start with the name that was used; so do ours. Its other names, `lzma`, `unlzma` and `lzcat`, are not in gvnix: `xz --format=lzma`; `unxz` and `xzcat` find out by themselves.

`xz`, `unxz` and `xzcat` are one program in `crates/gvnix-compress` (`xz` module): options, file handling, messages, the codec. This applet is its `Program`, its actions and its tests. The formats `.xz` and `.lzma` are the crate `lzma-rust2`, written in Rust: no C.

## 1.1 Upstream reuse (08 §1.1)

None: there is no xz in uutils. The behaviour is read from the sources of xz 5.4.5 and compared with the program.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; none or `-`: standard input to standard output |
| `-z, --compress` / `-d, --decompress, --uncompress` / `-t, --test` | the direction; the last one wins |
| `-l, --list` | one row for each `.xz` file (§4), read from its index: nothing is unpacked |
| `-k, --keep` / `-f, --force` / `-c, --stdout, --to-stdout` | as in gzip; with any of them links are followed and files with several names taken; `-dcf` copies what is not packed |
| `-0` … `-9`, `--fast`, `--best`, `-e, --extreme` | the preset, 6 |
| `-F, --format=FMT` | `auto`, `xz`, `lzma` (also `alone`) |
| `-C, --check=CHECK` | `none`, `crc32`, `crc64`, `sha256` |
| `-T, --threads=NUM` | packing in blocks on several threads; 0: as many as processors; unpacking has one |
| `--block-size=SIZE` | the blocks; at least as large as the dictionary |
| `-M, --memlimit, --memory=LIMIT`, `--memlimit-compress`, `--memlimit-decompress` | bytes (`KiB`, `MiB`, `GiB`), percent of the memory, 0: none |
| `--memlimit-mt-decompress=LIMIT` | taken; unpacking has one thread |
| `--no-adjust` | an error instead of settings that fit into the limit |
| `--single-stream` | unpack the first stream only |
| `--no-sparse` | nothing to do: gvnix makes no sparse files |
| `-S, --suffix=.SUF` | another suffix, besides the known ones |
| `-q, --quiet` / `-v, --verbose` / `-Q, --no-warn` | fewer messages / a line for each file / a warning does not change the status |
| `-h, --help`, `-H, --long-help`, `-V, --version` | the original's help, without what gvnix does not have; the core's version text (08 §2) |
| `XZ_DEFAULTS` and `XZ_OPT` variables | options before those typed |

## 3. Flags — out of scope (pilot)

Refused with gvnix's message: `--format=raw` and `--format=lzip`; the filters (`--lzma1`, `--lzma2`, `--x86`, `--arm`, `--armthumb`, `--arm64`, `--powerpc`, `--ia64`, `--sparc`, `--delta`); `--files`, `--files0`; `--block-list`; `--flush-timeout`; `--ignore-check`; `--robot`; `--info-memory`; `--list --verbose`. Files made with one such filter before LZMA2 can be unpacked.

## 4. Schema

`gvnix.packed@1` with `-l` (`gvnix_compress::packed::PACKED`), one row for each file: `archive`, `name`, `packed_size`, `size`, `ratio`, `mtime`, `method` (`lzma2`), `members` (the streams), `blocks`, `check`. The fields only other formats have are not there. Otherwise bytes (`Schema::text()`).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | line, lineno |
| `-l` | archive, name, packed_size, size, ratio, mtime, method, members, blocks, check |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `xz.read` | Read | Path(each operand) |
| without `-c`, `-t`, `-l` | `xz.write` | Write | Path(each output) |
| without `-c`, `-t`, `-l`, `-k` | `xz.remove_source` | Delete | Path(each operand) |
| `-f` without `-c`, `-t`, `-l` | `xz.overwrite` | Delete | Path(each output) |

## 6. Platform notes

The mode, owner and group are kept where the system has them.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with xz 5.4.5)

1. The order of safety: the headers are read before the output is created, so what cannot be unpacked replaces nothing; the output is created exclusively, mode 0600; written; given the times, group, mode, owner of the source; closed; only then the source is removed. A failure or a signal before that removes the output.
2. Statuses: 1 for an error, 2 for a warning when there was no error. Files that are passed over (a link, a directory, a known or an unknown suffix) are warnings. The remaining files are always worked on.
3. Of damaged data what comes before the damage is written, up to the decoder's last piece.
4. Streams may follow each other, with zeros between them, four at a time. Anything else after the end is an error.
5. `.lzma` has no magic number: only the sizes real programs write are taken, and nothing may follow.
6. `-l` reads the indexes from the end of the file, and never standard input.
7. `-q` hides warnings, `-qq` errors too; the status stays.

When in doubt: run the original, `xz 5.4.5`. Its output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). The reference image has no xz, so every case is `skip_gnu`: what it expects was compared with the original on a machine that has it. Packed bytes may differ from the original's, so no case compares them.

| Case id | What it covers | Suite |
|---|---|---|
| `xz-in-place` | the file is replaced | text |
| `xz-list` | `-l` | text |
| `xz-help` | `--help` | edge |
| `xz-memory` | the memory limit for unpacking | errors |

The standard cases:

- errors (G8): `xz-err-missing-file`, `xz-err-permission`, `xz-err-usage`, `xz-auth-denied`, plus one `xz-actions-<n>` case per row of §5
- structured (G6): `xz-jsonl`, `xz-describe`, `xz-sql-1`, `xz-sql-2`, `xz-select`, `xz-route`, `xz-unknown-field`
- pipeline (G7): `xz-middle-stage`, `xz-early-close`, `xz-bounded-mem`, `xz-pipefail`, `xz-cancel`, `xz-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

None in the reference image. `applets/xz/tests/files.rs` exchanges files with the original in both directions, where the machine has it.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the original (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the original's + 8 MiB.

- `xz -2 -c {corpus:numbers-1e6}`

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
