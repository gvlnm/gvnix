# `uname` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M2 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/uname` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/uname`) |
| Platforms | Linux (others: unsupported.rs in pilot) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print system information.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/uname/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_uname.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream uname --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-a, --all` | all (omitting unknown -p/-i) |
| `-s, --kernel-name` |  |
| `-n, --nodename` |  |
| `-r, --kernel-release` |  |
| `-v, --kernel-version` |  |
| `-m, --machine` |  |
| `-p, --processor` |  |
| `-i, --hardware-platform` |  |
| `-o, --operating-system` |  |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.uname@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `kernel_name` | Str | Free | ALL |  |
| 2 | `nodename` | Str | Free | ALL |  |
| 3 | `kernel_release` | Str | Free | ALL |  |
| 4 | `kernel_version` | Str | Free | ALL |  |
| 5 | `machine` | Str | Free | ALL |  |
| 6 | `processor` | Str | Free | ALL | the machine on the pinned GNU (Ubuntu/Debian sysinfo patch); `unknown` on unpatched GNU |
| 7 | `hardware_platform` | Str | Free | ALL | as `processor` (`i?86` → `i386`); `unknown` on unpatched GNU |
| 8 | `operating_system` | Str | Free | ALL | e.g. GNU/Linux |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | kernel_name |
| each flag | its field |
| -a | all fields |
| downstream needs | + anything in `req.fields` (projection pushdown, §4.3) |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

Projection pushdown: **yes** (owner, 2026-11-14: a field named in `--sql`, `--select`, a
route or an `--emit 'fmt:…'` template is computed without its flag, as for every command,
applets/USAGE.md §1). Every field comes from the one `uname(2)` call, so it costs nothing.
The **text** output stays what the flags select (GNU's); only the rows carry the extra
fields. Filter pushdown: no.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `uname.read` | Read | None |

## 6. Platform notes

`linux.rs`: uname(2) via `ctx.uname()` (api-0.12; no `unsafe` needed). The others return unsupported in the pilot.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Field print order is fixed (s n r v m p i o) regardless of flag order.
2. `-a` omits `-p`/`-i` when they're `unknown`.
3. Golden tests can't pin the kernel values; use `env: GVNIX_TEST_UNAME: "<sysname> <nodename> <release> <version…> <machine>"` (api-0.12: `ctx.uname()` returns those values; `testing::run_env` sets it in unit tests) and the GNU reference container's own values via gnu-diff. Reference containers have the hostname `gvnix-ref` on both sides, so `-n`/`-a` belong in the G5 matrix.

When in doubt: `cargo xtask gnu-run uname -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `uname-default` | no flags | text |
| `uname-a` | `-a` | text |
| `uname-order` | `-mrs` | text |
| `uname-o` | `-o` | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `uname-err-usage`, `uname-auth-denied`, plus one `uname-actions-<n>` case per row of §5
- structured (G6): `uname-jsonl`, `uname-describe`, `uname-sql-1`, `uname-sql-2`, `uname-select`, `uname-route`, `uname-unknown-field`
- pipeline (G7): `uname-middle-stage`, `uname-early-close`, `uname-bounded-mem`, `uname-pipefail`, `uname-cancel`, `uname-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff uname` runs these against the standard corpus:

- each flag alone
- -a

Also run the ported upstream tests (`cargo xtask uutils-tests uname`, see §1.1).

## 10. Benchmarks (G10)

G10 waived for this applet (trivial or side-effect only). Record one timing in `NOTES.md` for information.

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
| G6 Structured / SQL / routing | SKIP allowed until M3 (SQL) / M4 (routing) | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | waived | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
