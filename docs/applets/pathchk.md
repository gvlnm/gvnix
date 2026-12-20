# `pathchk` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 6) |
| Kind | Source |
| Input | None |
| Output | none |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/pathchk` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/pathchk`, vendored 2026-12-06) |
| Platforms | portable |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Diagnose invalid or non-portable file names. Prints nothing for a good name; one message on
stderr for each bad one; exit 1 if any was bad. Without `-p` it asks the file system (does the
name exist, what are the limits of the directory it is in) through the core: `AuthFs::metadata(p,
follow=false)` (lstat) and `AuthFs::statfs(dir).name_max`; never `std::fs` or `libc`. With `-p`
it touches nothing.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/pathchk/`. Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_pathchk.rs` (no fixtures): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `NAME…` | at least one; each checked, all of them even after a bad one |
| `-p` | POSIX minimum limits (component 14, name 255) and the portable character set `A-Z a-z 0-9 . _ -`; no file system access |
| `-P` | empty names and a leading `-` in any component |
| `--portability` | `-p -P` |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

No rows are produced: the diagnostics go to stderr.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| without `-p` (and without `--portability`) | `pathchk.inspect` | Read | Path(each NAME) |
| with `-p` | none | — | — |

## 6. Platform notes

Without `-p`, the limits are the file system's: a component's limit is `statfs(dir).name_max` of
the deepest existing directory above it (GNU's `pathconf(_PC_NAME_MAX)`); the whole name's limit
is `PATH_MAX` (4096 on Linux and Android, 1024 on macOS: a constant in `src/platform/`). On
Windows the component limit is 255 and the name limit 260 (NOTES.md).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-06)

The checks run in GNU's order (`validate_file_name`), and the first one that fails is the
name's only message:

1. With `-P` (or `--portability`): a leading `-` in any component: `pathchk: leading '-' in a
   component of file name '-x'` (also `a/-b`). An empty name with `-p` or `-P`: `pathchk: empty
   file name`.
2. With `-p`: the first non-portable character: `pathchk: non-portable character ‘é’ in file
   name 'aé'` (one character, multibyte kept whole; a space too: `‘ ’ in file name 'a b/c'`).
   The character is quoted ‘’, the name ''.
3. Without `-p`: the name is looked up (lstat). Found: no length checks. Not found
   (`ENOENT`): go on. Any other error is the message, with the name unquoted: `pathchk:
   /etc/passwd/x: Not a directory`, `pathchk: nos/x: Permission denied`, `pathchk: <256 a's>:
   File name too long` (Linux answers that itself for a too-long component or name). An
   empty name: `pathchk: '': No such file or directory` (quoted, the one exception).
4. Lengths, with `-p`: the whole name over 255: `pathchk: limit 255 exceeded by length 256 of
   file name 'aaa…'`; a component over 14: `pathchk: limit 14 exceeded by length 15 of file
   name component ‘aaaaaaaaaaaaaaa’` (the component quoted ‘’). Without `-p` the same messages
   with the file system's limits (§6), checked only for a name that does not exist.
5. `-P a//b` passes: a doubled slash is not an empty name (only the whole name can be empty).
6. Options after the first operand are names: `pathchk --portability x --version` reports
   `leading '-' in a component of file name '--version'` (exit 1), not the version.
7. No operand: `pathchk: missing operand` + `Try 'pathchk --help' for more information.`, exit 1.

When in doubt: `cargo xtask gnu-run pathchk -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `pathchk-ok` | `a/b/c`, an existing file: no output, exit 0 | text |
| `pathchk-p-ok` | `-p` on a portable name | text |
| `pathchk-P-double-slash` | `-P a//b`: fine | text |
| `pathchk-p-char` | pitfall 2 (`aé`) | errors |
| `pathchk-p-space` | pitfall 2 (`a b/c`) | errors |
| `pathchk-P-hyphen` | pitfall 1, both forms | errors |
| `pathchk-empty` | `''` with no option, `-p`, `-P` (pitfalls 1, 3) | errors |
| `pathchk-p-component` | pitfall 4, component | errors |
| `pathchk-p-name` | pitfall 4, whole name | errors |
| `pathchk-too-long` | pitfall 3, 256-character component without `-p` | errors |
| `pathchk-not-dir` | pitfall 3, `ENOTDIR` | errors |
| `pathchk-option-after-operand` | pitfall 6 | errors |
| `pathchk-several` | a good and a bad name: both checked, exit 1 | errors |
| `pathchk-missing-operand` | pitfall 7 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff pathchk` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests pathchk`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `pathchk -p` of 1000 names given as operands
- `pathchk` (file system checks) of 1000 names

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
