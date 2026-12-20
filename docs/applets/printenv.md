# `printenv` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Source |
| Input | None |
| Output | rows `coreutils.printenv@1` |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/printenv` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/printenv`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the values of the named environment variables, or `NAME=value` for every variable. As rows, the environment is queryable: `printenv --sql "WHERE name LIKE 'LC_%'"`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/printenv/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_printenv.rs` (and `tests/fixtures/printenv/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `VARIABLE…` | print each one's value; exit 1 if any is not set |
| `-0, --null` | end each output line with NUL instead of newline |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.printenv@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `name` | Str\|Bytes | Free | ALL | the variable's name |
| 2 | `value` | Str\|Bytes | Free | ALL | its value (bytes kept: an environment is not text) |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | name, value |

The text formatter prints `value` when variables were named and `name=value` when none were, as GNU does.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

Projection: yes.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `printenv.read` | Read | none |

## 6. Platform notes

The environment comes from `ParseCtx`/`RunCtx`'s environment (the session's, which `GVNIX_TEST_*` hooks may pin), never `std::env` directly. Windows: names compare case-insensitively there; record it in NOTES.md (the pilot gate is Linux).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. `printenv FOO NOPE HOME` prints FOO's and HOME's values, exit 1 (one missing name).
2. `printenv NOPE`: nothing, exit 1. `printenv FOO=bar`: nothing, exit 1 (a name with `=` never matches).
3. An empty variable prints an empty line. `-0` ends each value (or `NAME=value`) with NUL: `printenv -0 FOO FOO` is `bar\0bar\0`.
4. A usage error exits **2** (`printenv: unrecognized option '--bogus'` + the Try line), not 1.
5. With no names: every variable, `NAME=value`, in the environment's order (as `environ` holds it); the order is the session's.

When in doubt: `cargo xtask gnu-run printenv -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `printenv-one` | a set variable | text |
| `printenv-missing` | pitfall 1 | text |
| `printenv-all` | no names, a pinned environment | text |
| `printenv-empty-value` | an empty variable | text |
| `printenv-null` | `-0` with two names | text |
| `printenv-bad-option` | pitfall 4 | errors |
| `printenv-sql` | `--sql "WHERE name = 'HOME'"` (skip_gnu) | structured |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff printenv` with a pinned environment (the case's `env:`).

Also run the ported upstream tests (`cargo xtask uutils-tests printenv`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `printenv HOME`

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
