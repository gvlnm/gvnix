# `nproc` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/nproc` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/nproc`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the number of processing units available to the current process.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/nproc/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_nproc.rs` (and `tests/fixtures/nproc/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `--all` | the processors the system has (`configured`), not those this process may use |
| `--ignore=N` | subtract N, never below 1 |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

`lineno` stays absent: one line, not the line of any input.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `nproc.read` | Read | none |

## 6. Platform notes

The counts come from `RunCtx::cpus()` (api-0.107): the affinity mask and `_SC_NPROCESSORS_CONF`, no cgroup quota, as GNU. Never `std::thread::available_parallelism` (it reads cgroup quotas: `docker --cpus 2` changed it, GNU printed 32). Test hook `GVNIX_TEST_CPUS="AVAILABLE CONFIGURED"` in every golden.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. `OMP_NUM_THREADS=3 nproc` prints 3 (without `--all`); `OMP_NUM_THREADS=3 nproc --all` prints the configured count. `OMP_NUM_THREADS=2,4` uses the first number (2); a non-number is ignored.
2. `OMP_THREAD_LIMIT=1 nproc` prints 1: the limit caps the result (measure it with `OMP_NUM_THREADS` together).
3. `--ignore=1` subtracts; `--ignore=999` prints 1 (never below 1).
4. `--ignore=x`: `nproc: invalid number: ‘x’`, exit 1 (curved quotes in a UTF-8 locale: the core's quoting).
5. An operand: `nproc: extra operand ‘x’` + the Try line, exit 1.

When in doubt: `cargo xtask gnu-run nproc -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `nproc-default` | `GVNIX_TEST_CPUS="4 8"` | text |
| `nproc-all` | `--all` | text |
| `nproc-ignore` | `--ignore=1` | text |
| `nproc-ignore-too-many` | pitfall 3 | text |
| `nproc-omp` | pitfall 1 | text |
| `nproc-omp-limit` | pitfall 2 | text |
| `nproc-bad-number` | pitfall 4 | errors |
| `nproc-extra-operand` | pitfall 5 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff nproc`: the reference container's counts are the host's; compare the cases whose output does not depend on them (`--ignore=999`, the OMP variables, the errors) and keep the others golden-only (skip_gnu) with `GVNIX_TEST_CPUS`.

Also run the ported upstream tests (`cargo xtask uutils-tests nproc`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `nproc`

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
