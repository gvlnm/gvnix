# `groups` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 5) |
| Kind | Source |
| Input | None |
| Output | rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/groups` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/groups`, vendored 2026-12-05) |
| Platforms | UNIX |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the groups of each USERNAME, or of the current process. The same data as `id -Gn`: `applets/id` (merged) is the template and has both paths GNU takes — the process's `getgroups()` (no operand) and the group database for a named user (`getgrouplist`); reuse its code (copy `upstream/userspec.rs` and the group-list functions, or move what both need into the core if Claude agrees in CONTRACT_REQUEST.md).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/groups/`. Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_groups.rs` (and `tests/fixtures/groups/` when it exists; when neither exists, say so in `UPSTREAM.md`): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `USERNAME…` | operands, in order; none is the current process |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.groups@1`. Define it with `define_schema!` **in this order** (append-only), with `id`'s names.

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `user` | Str | Lookup | UNIX | the operand; absent without one |
| 2 | `groups` | List | Lookup | UNIX | list of {gid, name}, in GNU's order |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| no operand | groups |
| USERNAME… | user, groups |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `groups.read` | Read | User(each USERNAME) or None |

## 6. Platform notes

Through `RunCtx` (`process_ids`, `passwd_by_name`, `group_by_gid`, the group list `id` uses); hooks `GVNIX_TEST_IDS`, `GVNIX_TEST_PASSWD`, `GVNIX_TEST_GROUP` in the goldens. Windows: not supported (exit 1 with the core's message); NOTES.md.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-05)

1. No operand: the names on one line, space-separated, effective group first (`ubuntu adm dialout …`), no `user :` prefix.
2. With operands: one line each, `root : root`.
3. An unknown user: `groups: ‘nosuchuser’: no such user` (curly quotes), exit 1; the other operands are still printed.
4. A gid with no name prints the number (as `id -Gn` does).
5. Same output as `id -Gn [USER]` for every case: a unit test compares the two through the hooks.

When in doubt: `cargo xtask gnu-run groups -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `groups-self` | pitfall 1 | text |
| `groups-users` | two operands (pitfall 2) | text |
| `groups-unknown` | pitfall 3 | errors |
| `groups-nameless-gid` | pitfall 4 | text |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff groups` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests groups`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `groups`: start-up bound
- `groups` with 50 users as operands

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
