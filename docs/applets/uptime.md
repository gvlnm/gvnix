# `uptime` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 (`uptime`) |
| Upstream (`upstream`) | uutils/coreutils `src/uu/uptime` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/uptime`, vendored 2026-12-07) |
| Platforms | Linux |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the time, how long the system has been up, the number of logged-in users and the load averages, as procps-ng's `uptime` (Ubuntu's; the coreutils one is not installed there). Reads `uptime` and `loadavg` with `RunCtx::proc_read`; the users come from utmp (`/run/utmp`, `USER_PROCESS` entries, Linux's 384-byte record) through `ctx.fs()`, 0 when it is missing (containers). The clock is `ctx.clock()` (tests pin it). Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/uptime/`. Reuse is the first choice; where it differs from procps-ng 4.0.4 (`uptime`) on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_uptime.rs` (and `tests/fixtures/uptime/` when it exists): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| (none) | ` 10:43:38 up 2 days, 19:01,  0 user,  load average: 16.29, 15.33, 13.85` |
| `-p, --pretty` | `up 2 days, 19 hours, 1 minute` |
| `-s, --since` | `2026-12-04 15:42:14` (now − uptime, local time) |
| `-h, --help`, `-V, --version` | `--help`: procps's text; `-V`, `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

None: procps 4.0.4 has only `-p -s -h -V`. The coreutils-only `uptime FILE` operand and later procps options (`-c`, `-r`) are not in the reference.

## 4. Schema

Text schema; rows mode: `{ time: Timestamp, up_secs: F64, users: U64, load1: F64, load5: F64, load15: F64 }` (`up_secs`: the fractional seconds of `/proc/uptime`; review round 2).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |
| rows requested | time, up_secs, users, load1, load5, load15 |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `uptime.read` | Read | None |

## 6. Platform notes

Linux only (the `/proc` source); elsewhere the core's `Unsupported` message, exit 1.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with procps-ng 4.0.4 (`uptime`) in the reference image, 2026-12-07)

1. Format: a leading space, `HH:MM:SS up `, then the uptime as procps prints it (`N min`, `H:MM`, `N days, H:MM`, `N day, …`), `,  N user,` (procps 4.0.4's singular/plural rule from its source: the reference prints `0 user`), `  load average: a, b, c` with two decimals.
2. `-p`: `up 2 days, 19 hours, 1 minute` (singular/plural per unit, zero units left out; weeks and years when large).
3. `-s`: `YYYY-MM-DD HH:MM:SS` in local time.
4. In a container without utmp: `0 user` (the reference run shows it).

When in doubt: `cargo xtask gnu-run uptime -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `uptime-default` | pitfall 1, fixture uptime/loadavg, pinned clock (skip_gnu) | text |
| `uptime-pretty` | pitfall 2, several durations (skip_gnu) | text |
| `uptime-since` | pitfall 3 (skip_gnu) | text |
| `uptime-no-utmp` | pitfall 4 | text |
| `uptime-version` | `-V` | text |
| `uptime-structured` | rows mode | structured |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff uptime` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests uptime`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `uptime` (start-up bound).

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
