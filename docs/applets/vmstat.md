# `vmstat` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 (`vmstat`) |
| Upstream (`upstream`) | uutils/procps `src/uu/vmstat` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (`vendor/uutils-procps/src/uu/vmstat`, vendored 2026-12-07) |
| Platforms | Linux |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Report virtual memory, processes, I/O, interrupts and CPU activity from `/proc/stat`, `/proc/vmstat`, `/proc/meminfo`, `/proc/loadavg` (and `/proc/diskstats`, `/proc/slabinfo` for `-d -p -D -m`), as procps 4.0.4. The first report is the average since boot; later ones (delay, count) are deltas. Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-procps/src/uu/vmstat/`. Reuse is the first choice; where it differs from procps-ng 4.0.4 (`vmstat`) on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-procps/tests/by-util/test_vmstat.rs`: port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `[delay [count]]` |  |
| `-a, --active` |  |
| `-f, --forks` |  |
| `-m, --slabs` | (needs root; the reference's message otherwise) |
| `-n, --one-header` |  |
| `-s, --stats` |  |
| `-d, --disk` |  |
| `-D, --disk-sum` |  |
| `-p, --partition` |  |
| `-S, --unit k|K|m|M` |  |
| `-t, --timestamp` |  |
| `-w, --wide` |  |
| `-y, --no-first` |  |
| `-h, --help`, `-V, --version` | `--help`: procps's text; `-V`, `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

None.

## 4. Schema

Rows `gvnix.vmstat@1` for the default report: `{ r, b, swpd, free, buff, cache, inact, active, si, so, bi, bo, in, cs, us, sy, id, wa, st, gu: U64, time: Timestamp }`; text is the formatter. `-s`, `-d`, `-D`, `-p`, `-f`, `-m`: text only in 0.1.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | r … gu |
| `-a` | inact, active instead of buff, cache |
| `-t` | time |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `vmstat.read` | Read | None |

## 6. Platform notes

Linux only; elsewhere `Unsupported`, exit 1.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with procps-ng 4.0.4 (`vmstat`) in the reference image, 2026-12-07)

1. Two header lines (`procs -----------memory---------- ---swap-- -----io---- -system-- -------cpu-------` and ` r  b   swpd   free   buff  cache   si   so    bi    bo   in   cs us sy id wa st gu`); procps 4.0.4 has the `gu` (guest) column.
2. Numbers wider than their column push the rest right (procps prints with minimum widths): copy its format strings from the upstream code and the procps source.
3. `-w`: wide format with `--procs--` header.
4. `-t`: a `-----timestamp-----` column with the zone name (`UTC`) in the second header and `YYYY-MM-DD HH:MM:SS`.
5. `-S M`: memory columns in MiB.
6. `-f`: `     75585196 forks` (13-wide number).
7. The first line's `si so bi bo in cs` are per-second averages since boot (divided by uptime), and `us sy id wa st gu` percentages from the totals.

When in doubt: `cargo xtask gnu-run vmstat -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `vmstat-default` | pitfalls 1 and 7 on a fixture (skip_gnu) | text |
| `vmstat-wide` | pitfall 3 (skip_gnu) | text |
| `vmstat-active` | `-a` (skip_gnu) | text |
| `vmstat-timestamp` | pitfall 4 (skip_gnu) | text |
| `vmstat-units` | pitfall 5 (skip_gnu) | text |
| `vmstat-forks` | pitfall 6 (skip_gnu) | text |
| `vmstat-stats` | `-s` (skip_gnu) | text |
| `vmstat-delta` | `vmstat 0.01 2` on a static fixture: the second report's rates are 0, and its CPU columns are what procps 4.0.4's formula gives for zero elapsed ticks (read it in the procps source; record it in NOTES.md) (skip_gnu) | text |
| `vmstat-structured` | rows | structured |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff vmstat` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests vmstat`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `vmstat` (start-up bound); `vmstat -s`.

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
