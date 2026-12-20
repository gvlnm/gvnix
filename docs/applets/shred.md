# `shred` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Effect |
| Input | files |
| Output | files overwritten (+ `-v` text) |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/shred` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/shred`, vendored 2026-12-07) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Overwrite files in place with random data (and zeros with `-z`), optionally truncate and remove them (`-u`). Opens the existing file without truncating (`ctx.fs().open_write(p, WriteOpts::default())`, one open per pass, written from offset 0), `sync_data` after each pass as GNU does. Random bytes come from the core's RNG unless `--random-source=FILE`; goldens therefore check the sizes, the final zero pass, the messages and the removal, never the random bytes.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/shred/`. Reuse is the first choice; where it differs from GNU coreutils 9.4 on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_shred.rs` (and `tests/fixtures/shred/` when it exists): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-f, --force` | add write permission if needed |
| `-n, --iterations=N` | default 3 |
| `--random-source=FILE` |  |
| `-s, --size=N` | with GNU's suffixes |
| `-u`, `--remove[=HOW]` | unlink, wipe, wipesync (default) |
| `-v, --verbose` |  |
| `-x, --exact` | do not round up to a block |
| `-z, --zero` |  |
| `--help`, `--version` | `--help`: GNU's text; `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

None. A `-` operand (stdout) is in scope as GNU (shreds what stdout is, if it is a file).

## 4. Schema

Text schema for `-v` (on stderr, as GNU); no rows of its own.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `shred.write` | Write | Path(each operand) |
| `-u` | `shred.delete` | Delete | Path(each operand) |
| `-f` | `shred.set_mode` | Write | Path(each operand) |

## 6. Platform notes

None (the overwrite is best effort on copy-on-write and journaled file systems, as GNU's manual says: put it in USAGE.md).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-07)

1. `-n 1 -z -v`: `shred: a: pass 1/2 (random)...`, `shred: a: pass 2/2 (000000)...` on **stderr**. `-n 3`: three `(random)` passes; larger `-n` mix in GNU's fixed patterns (`(555555)`, `(aaaaaa)`, …) in GNU's order: take the upstream table and compare `-v` names for `-n 4` to `-n 30` with the reference.
2. Without `-x`, the size is rounded up to the file system block size (a 2-byte file becomes 4096 bytes before `-u`); with `-x -s 10` it is exactly 10.
3. `-u`: GNU renames the file through shorter names (`0000`, `000`, …) before unlinking (`-v` prints `shred: a: renamed to 0`, … `shred: a: removed`).
4. `-s abc`: `shred: invalid file size: 'abc'`, exit 1. `-n 0` is valid (only `-z` / `-u` work).
5. A missing file: `shred: x: failed to open for writing: No such file or directory`, exit 1.

When in doubt: `cargo xtask gnu-run shred -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `shred-verbose-passes` | pitfall 1 | errors |
| `shred-zero-final` | `-z`: the file is all zeros afterwards (structured check of the content) | text |
| `shred-exact` | pitfall 2 | text |
| `shred-remove` | pitfall 3 | text |
| `shred-bad-size` | pitfall 4 | errors |
| `shred-missing` | pitfall 5 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff shred` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests shred`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `shred -n 1` of a 256 MiB file (I/O bound; measure with `--random-source=/dev/zero`).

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
