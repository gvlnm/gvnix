# `chgrp` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 6) |
| Kind | Effect |
| Input | None |
| Output | Rows (-v/-c) |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/chgrp` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/chgrp`, vendored 2026-12-06) |
| Platforms | UNIX only |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Change the group of files. `chgrp GROUP FILE…` is `chown :GROUP FILE…` with its own messages:
**`applets/chown` (merged) is the template** — copy its walk (-R, -H/-L/-P, -h, the
postorder), `--reference`, `--preserve-root`, the -v/-c/-f reporting and its golden fixtures
(the `passwd`/`group` files with `{uid}`/`{gid}`), and change only what this card says. The
change goes through the core as chown's does (`AuthFs::set_owner_at` with the owner left
alone; class Admin). Never `std::fs` or `libc`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/chgrp/`. Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_chgrp.rs` and `tests/fixtures/chgrp/`: port every test for an in-scope flag (same function names) into `tests/uutils.rs` or exclude it in `UPSTREAM.md` with the reason (root-only tests: excluded, "needs root").

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `GROUP FILE…` | a group name or a numeric id; at least one FILE |
| `--reference=RFILE` | RFILE's group instead of GROUP (then every operand is a FILE) |
| `-R, --recursive` | |
| `-h, --no-dereference` | a symbolic link's own group |
| `--dereference` | the default (except with -R -P) |
| `-H, -L, -P` | the -R symlink policy, as chown |
| `-c, --changes`, `-v, --verbose`, `-f, --silent, --quiet` | |
| `--preserve-root`, `--no-preserve-root` | |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope (`--from` is chown's only: GNU's chgrp
says `unrecognized option '--from=x'`, and so must gvnix's).

## 4. Schema

Schema id: `coreutils.chgrp@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `path` | Path | Free | ALL | the operand or the walked path |
| 2 | `old_group` | Str | Lookup | UNIX | the group before (a name, else the number) |
| 3 | `new_group` | Str | Free | UNIX | the group asked for |
| 4 | `changed` | Bool | Free | ALL | |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| -v/-c | all fields |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `chgrp.set_group` | Admin | Path(each operand); attrs gid, recursive |
| `--reference=RFILE` | `chgrp.read_reference` | Read | Path(RFILE) |

## 6. Platform notes

UNIX only. `windows.rs` → unsupported.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image as uid 1000 `ubuntu`, 2026-12-06)

1. Messages quote differently by kind: `chgrp: invalid group: ‘nosuchgrp’` and `missing
   operand after ‘users’` use ‘’; file names use '' (`changing group of 'f'`). Copy each.
2. `-v`, unchanged: `group of 'f' retained as ubuntu`; changed: `changed group of 'f' from X
   to Y`; `-c` prints only the changed ones.
3. Not permitted (`chgrp root f` unprivileged): `chgrp: changing group of 'f': Operation not
   permitted`, exit 1; with `-v` also `failed to change group of 'f' from ubuntu to root`
   (stdout); `-f` prints nothing and still exits 1.
4. A GROUP made of digits is looked up as a **name first** (`getgrnam`, as GNU chgrp.c and
   POSIX), and only if no group has that name is it taken as a gid (a leading `+` forces the
   number). Measured: with a group named `1000` whose gid is 0, `chgrp -v 1000 f` prints
   `group of 'f' retained as root`. A failure message names GROUP **as typed** (`… to +4`,
   `… to 0001000`), not the parsed number. A gid with no group (`chgrp 99999 f`) reaches the
   system call (the reference container answers `Invalid argument`; elsewhere `Operation not
   permitted`): no golden case on it. (Corrected 2026-12-06 after the G12 review: this card
   first said a numeric GROUP is never looked up.)
5. `-R` changes children before their directory (postorder): `-R -v ubuntu d` prints `d/e/x`,
   `d/e`, `d`. As chown.
6. An empty GROUP (`chgrp '' f`) changes nothing and exits 0; with `-v`: `ownership of 'f'
   retained` (not "group of").
7. `:x` is not a group spec in chgrp: `chgrp: invalid group: ‘:x’`.
8. `--reference=nosuch`: `chgrp: failed to get attributes of 'nosuch': No such file or
   directory`, exit 1, nothing changed.
9. A missing FILE: `chgrp: cannot access 'nosuch': No such file or directory`, exit 1; the
   other operands are still done.
10. `-R --preserve-root GROUP /`: `chgrp: it is dangerous to operate recursively on '/'` then
    `chgrp: use --no-preserve-root to override this failsafe`, exit 1.
11. No operand: `chgrp: missing operand` + `Try 'chgrp --help' for more information.`, exit 1;
    one operand: `missing operand after ‘users’` + the same Try line.
12. Golden tests run unprivileged: change only to your own group (and to a supplementary
    group of the test user where the fixture has one); root-only cases are excluded.

When in doubt: `cargo xtask gnu-run chgrp -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `chgrp-self` | own group, no output | text |
| `chgrp-v-retained` | pitfall 2 | text |
| `chgrp-c` | `-c`: nothing printed when unchanged | text |
| `chgrp-R-v` | pitfall 5 | text |
| `chgrp-reference` | `--reference` | text |
| `chgrp-h-symlink` | `-h -v` on a link | text |
| `chgrp-empty-group` | pitfall 6, with `-v` | text |
| `chgrp-not-permitted` | pitfall 3 with `-v` | errors |
| `chgrp-f-not-permitted` | pitfall 3 with `-f` | errors |
| `chgrp-invalid-group` | pitfall 1 | errors |
| `chgrp-colon-group` | pitfall 7 | errors |
| `chgrp-reference-missing` | pitfall 8 | errors |
| `chgrp-missing-file` | pitfall 9 | errors |
| `chgrp-preserve-root` | pitfall 10 | errors |
| `chgrp-missing-operand` | pitfall 11, both forms | errors |
| `chgrp-from` | `--from` refused | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff chgrp` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests chgrp`, see §1.1).

## 10. Benchmarks (G10)

G10 waived for this applet (side-effect only, chown's walk). Record one timing in `NOTES.md`
for information (`-R` over 10 000 files).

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
