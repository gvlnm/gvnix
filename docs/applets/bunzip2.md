# `bunzip2` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M6 |
| Kind | Transform |
| Input | Bytes |
| Output | bytes |
| Compatible with (`gnu_ref`) | n/a in the reference image: bzip2 1.0.8 (Ubuntu 24.04, the host's), compared by hand |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Unpack files in place (`f.bz2` becomes `f`): `bzip2 -d`.

The original is one program with three names, and its messages start with the name that was used; so do ours.

`bzip2`, `bunzip2` and `bzcat` are one program in `crates/gvnix-compress` (`bzip2` module): options, file handling, messages, the codec. This applet is its `Program`, its actions and its tests. The format is the `bzip2` crate with `libbz2-rs-sys`, a translation of libbzip2 to Rust: no C.

## 1.1 Upstream reuse (08 §1.1)

None: there is no bzip2 in uutils. The behaviour is read from the sources of bzip2 1.0.8 and compared with the program.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; none: standard input to standard output. `-` is nothing at all before `--`, a file of that name after it, as in bzip2 |
| `-d, --decompress` / `-z, --compress` | the direction |
| `-c, --stdout` | write to standard output, keep the files |
| `-f, --force` | replace an existing output; take links and files with several names; copy what is not packed |
| `-k, --keep` | keep the source |
| `-t, --test` | unpack to nowhere |
| `-q, --quiet` / `-v, --verbose` | fewer messages / a line for each file; a second `-v` adds nothing (the original lists its blocks) |
| `-s, --small` | less memory: blocks of 200k at most; slower unpacking |
| `-1` … `-9`, `--fast`, `--best` | the block size, 100k to 900k |
| `-h, --help`, `-V, --version`, `-L, --license` | the original's help; the other two: the core's version text (08 §2) |
| `--exponential`, `--repetitive-best`, `--repetitive-fast` | as bzip2 1.0.8: a faster way for repetitive data; the other two are taken with a remark |
| `BZIP2` and `BZIP` variables | options, and files, before those typed |

## 3. Flags — out of scope (pilot)

None. `bzip2recover` is another program and is not in gvnix.

## 4. Schema

Bytes (`Schema::text()`). bzip2 has no `-l`.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | line, lineno |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `bunzip2.read` | Read | Path(each operand) |
| without `-c`, `-t` | `bunzip2.write` | Write | Path(each output) |
| without `-c`, `-t`, `-k` | `bunzip2.remove_source` | Delete | Path(each operand) |
| `-f` without `-c`, `-t` | `bunzip2.overwrite` | Delete | Path(each output) |

## 6. Platform notes

The mode, owner and group are kept where the system has them.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with bzip2 1.0.8)

1. The order of safety: the output is created exclusively, mode 0600; written; given the times, group, mode, owner of the source; closed; only then the source is removed. A failure or a signal before that removes the output.
2. Statuses: 1 for an error with a file, 2 for damaged data. Damaged data ends the command at once, and it says how many files were not looked at; what is no bzip2 file is passed over. With `-t` every file is tested.
3. The letters are read before the long names: `--fast -9` is `--fast`.
4. A name without a suffix is unpacked to `NAME.out`, with a remark.
5. Something after the end of the packed data is ignored with a remark, status 0.
6. The output is never asked about: an existing one stays without `-f`, status 1.
7. Of damaged data the whole steps of 5000 bytes before the damage are written.

When in doubt: run the original, `bzip2 1.0.8`. Its output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). The reference image has no bzip2, so every case is `skip_gnu`: what it expects was compared with the original on a machine that has it. Packed bytes may differ from the original's, so no case compares them.

| Case id | What it covers | Suite |
|---|---|---|
| `bunzip2-in-place` | the file is replaced | text |
| `bunzip2-c` | `-c` | text |
| `bunzip2-help` | `--help` | edge |
| `bunzip2-not` | a file that is not packed | errors |

The standard cases:

- errors (G8): `bunzip2-err-missing-file`, `bunzip2-err-permission`, `bunzip2-err-usage`, `bunzip2-auth-denied`, plus one `bunzip2-actions-<n>` case per row of §5
- structured (G6): `bunzip2-jsonl`, `bunzip2-describe`, `bunzip2-sql-1`, `bunzip2-sql-2`, `bunzip2-select`, `bunzip2-route`, `bunzip2-unknown-field`
- pipeline (G7): `bunzip2-middle-stage`, `bunzip2-early-close`, `bunzip2-bounded-mem`, `bunzip2-pipefail`, `bunzip2-cancel`, `bunzip2-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

None in the reference image. `applets/bzip2/tests/files.rs` exchanges files with the original in both directions, where the machine has it.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the original (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the original's + 8 MiB.

- `bunzip2` of `{corpus:numbers-1e6}`, packed first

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
