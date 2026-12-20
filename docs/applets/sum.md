# `sum` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 5) |
| Kind | Transform |
| Input | bytes (files or stdin) |
| Output | rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/sum` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/sum`, vendored 2026-12-05) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the BSD (16-bit, 1 KiB blocks) or System V (512-byte blocks) checksum and block count of each file. Both algorithms already exist in the core's `gvnix_applet_api::checksum` (`Algo::Bsd`, `Algo::Sysv`; `cksum -a bsd|sysv` uses them, api-0.110): the applet is a thin wrapper — its arguments, `AppletMeta`, schema and the output line. `applets/cksum` (merged) is the template; read inputs through the core exactly as it does.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/sum/`. Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_sum.rs` (and `tests/fixtures/sum/` when it exists; when neither exists, say so in `UPSTREAM.md`): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands, in order; none or `-` is stdin |
| `-r` | the BSD algorithm (the default) |
| `-s, --sysv` | the System V algorithm |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.sum@1`. Define it with `define_schema!` **in this order** (append-only), with the names `cksum`'s schema uses.

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `file` | Path | Free | ALL | absent for stdin without an operand |
| 2 | `hash` | Str | Free | ALL | the checksum as printed (decimal; BSD zero-padded to 5) |
| 3 | `algo` | Str | Free | ALL | `bsd` or `sysv` |
| 4 | `size` | U64 | Free | ALL | the block count (1024-byte for `bsd`, 512-byte for `sysv`) |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | file (when an operand was given), hash, algo, size |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `sum.read` | Read | Path(each FILE) or Stdin |

## 6. Platform notes

Portable: bytes in, numbers out.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-05)

1. BSD: `36979     1 h` (sum `%05d`, a space, blocks `%5d`, then ` NAME`); System V: `542 1 h` (`%d %d NAME`). `printf 'hello\n'` gives these exact values.
2. No operand: the line has no name (`36979     1`, `542 1`); `-` as an operand prints `-` as the name. The nameless BSD line is exactly `36979     1\n` (no trailing space).
3. The last of `-r` and `-s` wins: `-sr` is BSD, `-rs` is System V.
4. A missing file: `sum: nonexist: No such file or directory` (name unquoted), exit 1; the other files are still summed.
5. A directory: `sum: d: Is a directory`, exit 1.
6. There is no `-c`/`--check` (that is `cksum`).

When in doubt: `cargo xtask gnu-run sum -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `sum-bsd` | one file, default | text |
| `sum-bsd-multi` | two files | text |
| `sum-sysv` | `-s` two files | text |
| `sum-stdin` | no operand, both algorithms (pitfall 2) | text |
| `sum-dash` | `-` operand | text |
| `sum-last-wins` | `-sr` and `-rs` (pitfall 3) | text |
| `sum-empty` | an empty file, both algorithms | text |
| `sum-missing` | pitfall 4 | errors |
| `sum-dir` | pitfall 5 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff sum` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests sum`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `sum` of a 100 MB file (BSD)
- `sum -s` of a 100 MB file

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
