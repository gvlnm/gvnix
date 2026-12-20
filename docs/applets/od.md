# `od` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Transform |
| Input | bytes (files or stdin) |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/od` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/od`, vendored 2026-12-07) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Dump files in octal, hexadecimal, decimal, floating point or characters, with offsets. Reads the concatenation of its operands (stdin for none or `-`) through the stage's inputs, streams (memory bounded by `-w` × the number of types), and matches GNU byte for byte, including the `*` lines for repeated blocks.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/od/`. Reuse is the first choice; where it differs from GNU coreutils 9.4 on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_od.rs` (and `tests/fixtures/od/` when it exists): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-A, --address-radix=RADIX` | d o x n |
| `-j, --skip-bytes=BYTES` | with GNU's suffixes (b, kB, K, MB, M, …, 0x, 0 prefix) |
| `-N, --read-bytes=BYTES` | same suffixes |
| `-S, --strings[=BYTES]` | default 3 |
| `-t, --format=TYPE` | a c d[SIZE] f[SIZE] o[SIZE] u[SIZE] x[SIZE] with `z`; sizes C S I L, 1 2 4 8, f: F D L, 2 4 8 (16 = long double: see §3) |
| `-v, --output-duplicates` |  |
| `-w, --width[=BYTES]` | default 32 when given without a value |
| `--endian=big|little` |  |
| traditional `-a -b -c -d -f -i -l -o -s -x`, `-B -D -e -F -H -I -L -O -X` aliases | as GNU |
| traditional offset operand `od [FILE] [[+]OFFSET[.][b]]` | only without `-A/-j/-N/-t` etc., as GNU decides |
| `--traditional` |  |
| `--help`, `--version` | `--help`: GNU's text; `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

`-t f16`/`fL` (long double) on platforms where it is not 80-bit: print what GNU prints on x86_64 Linux; elsewhere refuse with a message (NOTES.md).

## 4. Schema

Text schema `gvnix.text@1` via `Schema::text()`; in rows mode also `offset: U64` (the line's first byte offset) and `bytes: Bytes` (the raw bytes of the line), so `--sql "SELECT offset WHERE bytes LIKE …"` works.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |
| rows requested | line, offset, bytes |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| a file operand | `od.read` | Read | Path(each file operand) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-07)

1. Default: `-A o -t o2`; the last line is the final offset alone (`0000023` for 19 bytes). An odd last byte is padded with zero for `-t o2/x2/d2` output (`0066`).
2. `-t x2z`: the `>…<` characters column, non-printables as `.`; its alignment depends on the widest type in the line.
3. Repeated lines collapse to one `*` line unless `-v`; the final offset line is still printed.
4. `-j 3 -N 4 -c`: the offsets start at 3 (`0000003`); `-j` past the end of all input: `od: cannot skip past end of combined input`, exit 1.
5. `-s3` is not `-s 3` (`-s` is the traditional `-t d2`): `od: invalid option -- '3'`, exit 1. `-tq1`: `od: invalid character 'q' in type string 'q1'`, exit 1.
6. `-An -tf4`: GNU's float formatting (`%.*g` with FLT_DIG+2 digits, right-aligned to the column width: `1.1431415e+27`, `9.40398e-39`); use the upstream code and compare many random inputs.
7. `-Ax`: 6-digit addresses (`000010`), `-Ad` 7 digits, `-Ao` 7.
8. Empty input: one offset line `0000000`.

When in doubt: `cargo xtask gnu-run od -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `od-default` | pitfall 1 | text |
| `od-chars` | `-c` with escapes | text |
| `od-hex-z` | pitfall 2 | text |
| `od-dup-star` | pitfall 3 and `-v` | text |
| `od-skip-count` | pitfall 4 | text |
| `od-width` | `-w4` | text |
| `od-floats` | pitfall 6 | text |
| `od-radix` | pitfall 7 | text |
| `od-empty` | pitfall 8 | text |
| `od-traditional` | `od FILE +8` and `-b -x -d` | text |
| `od-bad-type` | pitfall 5 | errors |
| `od-skip-past-end` | pitfall 4 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff od` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests od`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `od -An -tx1` on 64 MiB of random data; `od -c` on a 64 MiB text file.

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
