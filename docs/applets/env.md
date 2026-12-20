# `env` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5 |
| Kind | Effect |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/env` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/env`) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the environment, or run a command in a modified environment.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/env/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_env.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream env --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `NAME=VALUE…` | set variables |
| `-i, --ignore-environment` |  |
| `-u, --unset=NAME` |  |
| `-0, --null` |  |
| `-C, --chdir=DIR` |  |
| `-S, --split-string=S` | for shebang lines |
| `COMMAND [ARG]…` | gvnix applet → `ctx.run_applet`; otherwise → `ctx.spawn_external` + `run_with`. A name that is a gvnix applet runs the applet whatever `PATH` says (as a shell builtin does; `env PATH= echo hi` prints `hi` — approved deviation, NOTES.md); a name with a `/` is always external. With `-C DIR`, both run in `ctx.with_cwd(DIR)` (api-0.62). |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `--block-signal, --default-signal, --ignore-signal, --list-signal-handling`
- `-v/--debug`

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| no COMMAND | line (NAME=VALUE) |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| no COMMAND | `env.read` | Read | None |
| COMMAND is a gvnix applet | (that applet's actions) | — | computed by the core when planning the nested applet |
| COMMAND is external | `env.exec` | Exec | Path(COMMAND as given: `PlanCtx` has no `PATH`; it is resolved at run time) |

## 6. Platform notes

None (process spawning lives in the core).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Never mutate the process environment: build an `EnvDelta`.
2. Exit codes: 125 for env's own failure (`USAGE_EXIT` and `FAILURE_EXIT` = 125: `env > /dev/full` is 125), 126 if the command was found but couldn't be run, 127 if not found.
3. `-S` splitting rules: quotes, `\_`, `${VAR}` expansion (GNU).
4. Printing order = the environment order as given by `ctx` (sorted in tests).
5. `-u NAME` with an invalid name (empty, or holding `=`) is `cannot unset ‘NAME’: Invalid argument`, exit 125 — except with `-i`, where GNU 9.4 skips the unsets altogether (`env -i -u A=B` exits 0). Measure both.

When in doubt: `cargo xtask gnu-run env -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `env-print` | print env (with -i and two vars) | text |
| `env-i-cmd` | `-i A=1 printenv A` style via a gvnix applet | text |
| `env-u` | `-u NAME` | text |
| `env-0` | `-0` | text |
| `env-C` | `-C dir pwd` | text |
| `env-S` | `-S 'echo a b'` | text |
| `env-not-found` | exit 127 | errors |
| `env-external` | external command | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `env-err-usage`, `env-auth-denied`, plus one `env-actions-<n>` case per row of §5
- structured (G6): `env-jsonl`, `env-describe`, `env-sql-1`, `env-sql-2`, `env-select`, `env-route`, `env-unknown-field`
- pipeline (G7): `env-middle-stage`, `env-early-close`, `env-bounded-mem`, `env-pipefail`, `env-cancel`, `env-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff env` runs these against the standard corpus:

- the golden set

Also run the ported upstream tests (`cargo xtask uutils-tests env`, see §1.1).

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
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | waived | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
