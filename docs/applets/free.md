# `free` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 (`free`) |
| Upstream (`upstream`) | uutils/procps `src/uu/free` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (`vendor/uutils-procps/src/uu/free`, vendored 2026-12-07) |
| Platforms | Linux, Windows |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print memory and swap use from `/proc/meminfo` (`RunCtx::proc_read("meminfo")`), with procps 4.0.4's formulas (used = total − available, measured in the reference 2026-12-07; buff/cache = buffers + cache, cache includes `SReclaimable`; available from `MemAvailable`; all arithmetic signed, as procps' `long long`: `used` and `Comm`'s free can be negative and print with a minus). Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-procps/src/uu/free/`. Reuse is the first choice; where it differs from procps-ng 4.0.4 (`free`) on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-procps/tests/by-util/test_free.rs`: port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-b -k -m -g --tera --peta`, `--kilo --mega --giga` | units |
| `-h, --human` | `187Gi`, `2.4Gi` |
| `--si` | powers of 1000 |
| `-l, --lohi` |  |
| `-L, --line` | one line |
| `-t, --total` |  |
| `-v, --committed` |  |
| `-w, --wide` | buffers and cache apart |
| `-s, --seconds N`, `-c, --count N` | repeat (a blank line between reports), with the core's clock and `cancelled()` |
| `--help`, `-V, --version` | `--help`: procps's text; `-V`, `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

None.

## 4. Schema

Rows `gvnix.free@1`: `{ kind: Str (Mem, Low, High, Swap, Total, Comm), total: U64, used: I64, free: I64, shared, buff_cache, buffers, cache, available: U64 (bytes) }` (used and free are signed: overcommit gives `Comm` a negative free; review round 1); the text is the formatter.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | kind, total, used, free |
| Mem | shared, buff_cache, available (and buffers, cache with -w) |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `free.read` | Read | None |

## 6. Platform notes

Linux and Windows (api-0.159: `proc_read("meminfo")` answers there in the Linux format);
elsewhere `Unsupported`, exit 1.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with procps-ng 4.0.4 (`free`) in the reference image, 2026-12-07)

1. Header and columns: `               total        used        free      shared  buff/cache   available`, numbers right-aligned in 12 columns; `Swap:` has three numbers.
2. `-h`: one decimal below 10 (`2.4Gi`, `8.0Gi`), none above (`187Gi`); `--si -h` uses `G` not `Gi`.
3. `-w`: `buffers` and `cache` columns instead of `buff/cache`.
4. `-t`: a `Total:` line (Mem + Swap). `-L`: `SwapUse … CachUse … MemUse … MemFree …` on one line.
5. `-c 1 -s 0.1`: one report. `-s 0`: ``free: seconds argument `0' is not positive number`` (a backquote, then a quote), exit 1; `-c 0`: `free: failed to parse count argument: '0': Numerical result out of range`, exit 1.

When in doubt: `cargo xtask gnu-run free -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `free-default` | pitfall 1 on a fixture meminfo (skip_gnu) | text |
| `free-human` | pitfall 2 (skip_gnu) | text |
| `free-wide` | pitfall 3 (skip_gnu) | text |
| `free-total-line` | pitfall 4 (skip_gnu) | text |
| `free-units` | -m -g --si (skip_gnu) | text |
| `free-count` | -c 2 -s 0.01 | text |
| `free-bad-seconds` | pitfall 5 | errors |
| `free-structured` | rows | structured |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff free` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests free`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `free` (start-up bound).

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
