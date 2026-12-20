# `readlink` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/readlink` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/readlink`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the value of a symbolic link, or with `-f`/`-e`/`-m` the canonical file name.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/readlink/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_readlink.rs` (and `tests/fixtures/readlink/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; at least one |
| `-f, --canonicalize` | every component but the last must exist |
| `-e, --canonicalize-existing` | every component must exist |
| `-m, --canonicalize-missing` | no component needs to exist |
| `-n, --no-newline` | no newline after the (last) name |
| `-q, --quiet`, `-s, --silent` | no error messages (the default without `-v`) |
| `-v, --verbose` | report errors |
| `-z, --zero` | NUL after each name |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

`lineno` stays absent: the names are not the lines of any input.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `readlink.read` | Read | Path(each operand) |

## 6. Platform notes

Canonicalization goes through the core (`AuthFs::canonicalize` with `CanonMode`, as `realpath` does); reading a link through `AuthFs::read_link`. Windows: symbolic links need a privilege to exist at all; NOTES.md says what the tests skip there.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. No option: a link prints its target (`/tmp/x/y`, or `d` for a relative one, unresolved); a path that is not a link prints nothing, exit 1, **no message** (`readlink /tmp`).
2. `-v` names the error: `readlink: /tmp: Invalid argument`, exit 1; `readlink -v -e /tmp/nope`: `readlink: /tmp/nope: No such file or directory`.
3. `-f` on a dangling chain whose parent is missing (`/tmp/ok/x/y` with `/tmp/a/b/x` missing): nothing, exit 1. `-m` resolves anyway: `readlink -m /tmp/rel/../z` prints `/tmp/x/z`.
4. `-e /tmp/ok/` (a trailing slash on a link to a directory) prints `/tmp/a/b`.
5. No operand: `readlink: missing operand` + the Try line, exit 1. Several operands: one line each, exit 1 if any failed.
6. `-n` with several operands: GNU warns `ignoring --no-newline with multiple arguments` (measure) and prints newlines.

When in doubt: `cargo xtask gnu-run readlink -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `readlink-link` | a link's target | text |
| `readlink-relative-target` | a relative target, unresolved | text |
| `readlink-not-link` | pitfall 1 | text |
| `readlink-verbose` | pitfall 2 | text |
| `readlink-f` | `-f` | text |
| `readlink-e-missing` | `-e` on a missing file | text |
| `readlink-m` | pitfall 3 | text |
| `readlink-n` | `-n` | text |
| `readlink-z` | `-z` | text |
| `readlink-multi` | several operands | text |
| `readlink-missing-operand` | pitfall 5 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff readlink` over trees with links (the case's `files:` and `symlinks:`).

Also run the ported upstream tests (`cargo xtask uutils-tests readlink`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `readlink -f {corpus:...}`: a 20-component path through links (build it in the case)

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
