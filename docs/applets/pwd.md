# `pwd` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/pwd` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/pwd`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the full name of the current working directory.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/pwd/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_pwd.rs` (and `tests/fixtures/pwd/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-L, --logical` | `$PWD` when it names the current directory (absolute, no `.` or `..` component, the same file as `.`); otherwise as `-P` |
| `-P, --physical` | the directory with every symbolic link resolved (the default, unless `POSIXLY_CORRECT` is set: then `-L` is) |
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
| always | `pwd.read` | Read | Path(the current directory) |

## 6. Platform notes

The current directory is the stage's (`RunCtx::cwd`), not `std::env::current_dir`. Windows: the drive-letter form; record what it prints in NOTES.md.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. In `/tmp/l` (a link to `/tmp/a/b`): `pwd` and `pwd -P` print `/tmp/a/b`; `PWD=/tmp/l pwd -L` prints `/tmp/l`.
2. `-L` with a `$PWD` that is wrong (`/bogus`), relative, or has `..` (`/tmp/l/../a`): falls back to the physical name, silently. `$PWD` unset: the same.
3. `POSIXLY_CORRECT=1 PWD=/tmp/l pwd` prints `/tmp/l` (logical by default).
4. Operands: `pwd x` prints `pwd: ignoring non-option arguments` on stderr, then the directory, exit **0**.
5. `pwd --bogus`: the unrecognized-option message and the Try line, exit 1. The last of `-L`/`-P` wins.

When in doubt: `cargo xtask gnu-run pwd -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `pwd-physical` | in a linked directory, default | text |
| `pwd-logical` | `-L` with a good `$PWD` | text |
| `pwd-logical-bad-pwd` | `-L`, `$PWD` with `..` (pitfall 2) | text |
| `pwd-posixly-correct` | pitfall 3 | text |
| `pwd-operand` | pitfall 4 | text |
| `pwd-last-wins` | `-L -P` and `-P -L` | text |
| `pwd-bad-option` | `--bogus` | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff pwd`: each case sets up its directory and `$PWD` (the case's `files:`, `cwd:` and `env:`).

Also run the ported upstream tests (`cargo xtask uutils-tests pwd`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `pwd`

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
