# `false` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Effect |
| Input | None |
| Output | none (text for `--help`/`--version` only) |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/false` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/false`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Do nothing and exit 1 (failure). Used in shell conditions and pipelines; it must start fast.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/false/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_false.rs` (and `tests/fixtures/false/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `ARG…` | ignored, all of them (GNU: `[ignored command line arguments]`) |
| `--help`, `--version` | **only when it is the sole argument**: GNU's text; exit 1 even then |

## 3. Flags — out of scope (pilot)

None. Arguments are ignored by design: use `VERBATIM_ARGS` (04 §8, as `echo` does), so no word is ever an option error and the core's reserved options only come after the `--gvnix` marker.

## 4. Schema

Text schema `gvnix.text@1` via `Schema::text()`, for `--help`/`--version` only; no rows otherwise.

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
| always | `false.run` | Read | none |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. `false --bogus`, `false -x`, `false a b`: nothing printed, exit 1.
2. `false --help` alone: GNU's text (`Usage: false [ignored command line arguments]` / `or:  false OPTION`, then the description), exit 1. `false --help --bogus`: nothing, exit 1. `false --vers` (an abbreviation): nothing, exit 1: GNU does not abbreviate here.
3. GNU prints the name it was invoked by (`/usr/bin/false` as `Usage: /usr/bin/false …`); gvnix prints `false`, as every applet does (the differential runs GNU as `false`).
4. The shell's builtin `false` is not the reference: measure `/usr/bin/false` (`gnu-run` does).

When in doubt: `cargo xtask gnu-run false -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `false-plain` | no argument | text |
| `false-ignores-args` | `a --bogus -x` | text |
| `false-help` | `--help` alone | text |
| `false-version` | `--version` alone | text |
| `false-help-not-alone` | `--help --bogus` | text |
| `false-abbrev` | `--vers` | text |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff false` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests false`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `false` (no argument): the start-up row (gvnix's start-up is deducted, so this is the run itself)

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
