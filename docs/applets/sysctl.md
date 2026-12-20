# `sysctl` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 (`sysctl`) |
| Upstream (`upstream`) | uutils/procps `src/uu/sysctl` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (`vendor/uutils-procps/src/uu/sysctl`, vendored 2026-12-07) |
| Platforms | Linux |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Read kernel parameters under `/proc/sys` (`RunCtx::proc_read("sys/…")`, `RunCtx::proc_list` for `-a`). Read-only in 0.1: writing is an Admin action for a later version. Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-procps/src/uu/sysctl/`. Reuse is the first choice; where it differs from procps-ng 4.0.4 (`sysctl`) on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-procps/tests/by-util/test_sysctl.rs`: port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `VARIABLE…` | `kernel.ostype` or `kernel/ostype` |
| `-a, -A, -X, --all` |  |
| `-n, --values` |  |
| `-N, --names` |  |
| `-e, --ignore` |  |
| `-b, --binary` |  |
| `-r, --pattern REGEX` | extended regex on the names |
| `-q, --quiet` |  |
| `-h, --help`, `-V, --version` | `--help`: procps's text; `-V`, `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

Writing: `-w`, `VARIABLE=VALUE`, `-p`, `-f`, `--system`: `sysctl: setting parameters is not supported yet`, exit 1 (NOTES.md; procps itself prints a per-key error and exits 0 on a read-only /proc/sys, see pitfall 5).

## 4. Schema

Rows `gvnix.sysctl@1`: `{ key: Str, value: Str|Bytes }`; text is the formatter.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | key, value |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `sysctl.read` | Read | None |

## 6. Platform notes

Linux only; elsewhere `Unsupported`, exit 1.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with procps-ng 4.0.4 (`sysctl`) in the reference image, 2026-12-07)

1. `sysctl kernel.ostype`: `kernel.ostype = Linux`. `kernel/ostype` gives the same (slashes become dots in the output).
2. `-n a b`: the values only, one per line.
3. `no.such`: `sysctl: cannot stat /proc/sys/no/such: No such file or directory`, exit 1; `-e no.such`: nothing, exit 0.
4. `-a`: sorted by name; unreadable keys (permission) are skipped silently; `--pattern '^kernel\.os' -a` filters.
5. procps `-w` on a read-only `/proc/sys`: `sysctl: setting key "kernel.hostname", ignoring: Read-only file system`, then still prints `kernel.hostname = x`, exit 0: gvnix refuses writing (§3) instead; USAGE.md says so.
6. Multi-line values (e.g. `dev.cdrom.info`) print `key = line` once per line.

When in doubt: `cargo xtask gnu-run sysctl -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `sysctl-one` | pitfall 1 on a fixture (skip_gnu) | text |
| `sysctl-values` | pitfall 2 (skip_gnu) | text |
| `sysctl-all` | pitfall 4 (skip_gnu) | text |
| `sysctl-pattern` | pitfall 4 (skip_gnu) | text |
| `sysctl-multiline` | pitfall 6 (skip_gnu) | text |
| `sysctl-missing` | pitfall 3 | errors |
| `sysctl-ignore` | pitfall 3 with -e | text |
| `sysctl-write-refused` | §3 | errors |
| `sysctl-structured` | rows | structured |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff sysctl` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests sysctl`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `sysctl -a` on the live system.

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
