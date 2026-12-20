# `pwdx` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 (`pwdx`) |
| Upstream (`upstream`) | uutils/procps `src/uu/pwdx` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (`vendor/uutils-procps/src/uu/pwdx`, vendored 2026-12-07) |
| Platforms | Linux |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the current working directory of processes: `ctx.process(pid, Want{cwd})` (the `cwd` link, already read by `ps`); `GVNIX_TEST_PROC` fixtures have `cwd` links. Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-procps/src/uu/pwdx/`. Reuse is the first choice; where it differs from procps-ng 4.0.4 (`pwdx`) on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-procps/tests/by-util/test_pwdx.rs`: port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `PID…` | decimal pids; `/proc/PID` forms as procps accepts |
| `-h, --help`, `-V, --version` | `--help`: procps's text; `-V`, `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

None.

## 4. Schema

Rows `gvnix.pwdx@1`: `{ pid: U64, cwd: Str|Bytes }`.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | pid, cwd |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `pwdx.read` | Read | None (each pid checked by the process API) |

## 6. Platform notes

Linux only; elsewhere `Unsupported`, exit 1.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with procps-ng 4.0.4 (`pwdx`) in the reference image, 2026-12-07)

1. `pwdx 77 1 99999`: `77: /tmp`, `1: /tmp` on stdout, `99999: No such process` on stderr, exit 1 (in argument order on stdout, as procps does; the error when reached).
2. `pwdx self`: `pwdx: invalid process id: self`, exit 1.
3. A process of another user: `PID: Permission denied`, exit 1.

When in doubt: `cargo xtask gnu-run pwdx -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `pwdx-fixture` | pitfall 1 on a fixture (skip_gnu) | text |
| `pwdx-missing` | pitfall 1 | errors |
| `pwdx-invalid` | pitfall 2 | errors |
| `pwdx-denied` | pitfall 3 (fixture with an unreadable cwd) | errors |
| `pwdx-structured` | rows | structured |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff pwdx` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests pwdx`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `pwdx` of 100 pids.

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
