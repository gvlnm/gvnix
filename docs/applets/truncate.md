# `truncate` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Effect |
| Input | None |
| Output | none |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/truncate` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/truncate`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Shrink or extend each FILE to a size; a file that does not exist is created (unless `-c`).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/truncate/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_truncate.rs` (and `tests/fixtures/truncate/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; at least one |
| `-c, --no-create` | do not create files |
| `-o, --io-blocks` | SIZE counts I/O blocks (the file's `st_blksize`), not bytes |
| `-r, --reference=RFILE` | RFILE's size |
| `-s, --size=SIZE` | `N`, with a unit (`K`, `KB`, `KiB`, …, `M`, `G`, …), or relative: `+N`, `-N`, `<N` (at most), `>N` (at least), `/N` (round down to a multiple), `%N` (round up) |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

No rows: an effect applet. Errors go to `err`.

### 4.1 Field activation (`present` mask)

None.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `truncate.write` | Write | Path(each operand); attrs: size |
| `-r` | `truncate.read` | Read | Path(RFILE) |

## 6. Platform notes

Through `AuthFs`: open for writing (created unless `-c`) and `set_len`; `-o` reads the block size from metadata (`blksize`, api-0.65). Windows: no `st_blksize`; NOTES.md says what `-o` uses there.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. `printf 12345 > f; truncate -s 3 f` leaves `123`; `-s +2` → 5; `-s -1` → 4; `-s %4` → 4; `-s /3` → 3; `-s '<2'` → 2; `-s '>9'` → 9.
2. Units: `-s 1K` is 1024, `-s 1KB` is 1000.
3. `-o -s 2` is 2 blocks of `st_blksize` (8192 with 4096); `-s -99` on 8192 gives 8093; shrinking below 0 gives 0 (measure).
4. `-c -s 5 nope`: nothing created, exit 0. `-s 5 newf` creates a 5-byte file (sparse).
5. `truncate f` (no size): `truncate: you must specify either ‘--size’ or ‘--reference’` + the Try line, exit 1. `truncate -s 5` (no file): `truncate: missing file operand` + Try, exit 1.
6. `truncate -s 5 /nodir/x`: `truncate: cannot open '/nodir/x' for writing: No such file or directory`, exit 1. `-s abc`: `truncate: Invalid number: ‘abc’`, exit 1.
7. `-r f g` with `-s +N` together: size relative to RFILE's (measure).

When in doubt: `cargo xtask gnu-run truncate -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `truncate-shrink` | `-s 3` | text |
| `truncate-grow-relative` | `-s +2` | text |
| `truncate-round` | `-s %4` and `-s /3` | text |
| `truncate-at-most-least` | `-s '<2'`, `-s '>9'` | text |
| `truncate-units` | `1K` vs `1KB` | text |
| `truncate-io-blocks` | pitfall 3 | text |
| `truncate-no-create` | pitfall 4 | text |
| `truncate-create` | a new file | text |
| `truncate-reference` | `-r` | text |
| `truncate-no-size` | pitfall 5 | errors |
| `truncate-bad-dir` | pitfall 6 | errors |
| `truncate-bad-number` | `-s abc` | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff truncate`: each case checks the files' sizes afterwards (`record_files`).

Also run the ported upstream tests (`cargo xtask uutils-tests truncate`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `truncate -s 1G` of a new file, then `-s 0` (sparse: no data written)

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
