# `pmap` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 (`pmap`) |
| Upstream (`upstream`) | uutils/procps `src/uu/pmap` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (`vendor/uutils-procps/src/uu/pmap`, vendored 2026-12-07) |
| Platforms | Linux |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Report the memory map of processes from `/proc/PID/maps` (and `smaps` for `-x`, `-X`, `-XX`) via `RunCtx::proc_read`; the command line from the process API. Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-procps/src/uu/pmap/`. Reuse is the first choice; where it differs from procps-ng 4.0.4 (`pmap`) on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-procps/tests/by-util/test_pmap.rs`: port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `PID…` |  |
| `-x, --extended` |  |
| `-d, --device` |  |
| `-q, --quiet` |  |
| `-A, --range LOW,HIGH` |  |
| `-X`, `-XX` | smaps fields |
| `-p, --show-path` |  |
| `-n`, `-N`, `-c`, `-C` (config files) | out of scope, §3 |
| `-h, --help`, `-V, --version` | `--help`: procps's text; `-V`, `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

The rc-file options `-c`, `-C FILE`, `-n`, `-N FILE`: `pmap: config files are not supported`, exit 1.

## 4. Schema

Rows `gvnix.pmap@1`: `{ pid: U64, address: U64, kbytes: U64, rss: U64, dirty: U64, mode: Str, mapping: Str|Bytes }` (rss, dirty with -x).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | pid, address, kbytes, mode, mapping |
| `-x` | + rss, dirty |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `pmap.read` | Read | None (each pid checked by the process API) |

## 6. Platform notes

Linux only; elsewhere `Unsupported`, exit 1.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with procps-ng 4.0.4 (`pmap`) in the reference image, 2026-12-07)

1. Header `77:   sleep 30` (pid, colon, three spaces, the command line); lines `000064ed8ffa5000      8K r---- sleep` (16 hex digits, size right-aligned in 7 + `K`, mode with `-` for the fifth `s/p` column as procps prints, the mapping's base name; `[ anon ]`, `[ stack ]`).
2. Default trailer ` total            NNNNK`; `-x` trailer `---------------- ------- ------- -------` + `total kB`; `-d` trailer `mapped: 2704K    writeable/private: 356K    shared: 0K`.
3. `-q`: no header line and no trailer.
4. A missing pid: nothing printed and exit **42**, for one missing pid or several (procps 4.0.4).
5. `-x` trailer: `total kB            2704    1540     100` (kbytes, RSS, dirty).

When in doubt: `cargo xtask gnu-run pmap -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `pmap-default` | pitfalls 1-2 on a fixture (skip_gnu) | text |
| `pmap-extended` | -x from smaps (skip_gnu) | text |
| `pmap-device` | -d (skip_gnu) | text |
| `pmap-quiet` | pitfall 3 (skip_gnu) | text |
| `pmap-range` | -A (skip_gnu) | text |
| `pmap-missing` | pitfall 4 | errors |
| `pmap-structured` | rows | structured |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff pmap` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests pmap`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `pmap -x` of a process with 2000 mappings (fixture).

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
