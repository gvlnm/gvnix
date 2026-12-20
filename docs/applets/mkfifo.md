# `mkfifo` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 5) |
| Kind | Effect |
| Input | None |
| Output | none |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/mkfifo` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/mkfifo`, vendored 2026-12-05) |
| Platforms | UNIX |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Create named pipes. `applets/mkdir` (merged) is the template for the operands, `-m MODE` (the core's mode parser, as mkdir's) and the errors; the FIFO is made through the core: `gvnix_applet_api::fs::mknod(path, FileKind::Fifo, mode, 0)` (api-0.87), so the auth policy sees it (class Write). Never `std::fs` or `libc`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/mkfifo/`. Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_mkfifo.rs` (and `tests/fixtures/mkfifo/` when it exists; when neither exists, say so in `UPSTREAM.md`): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `NAME…` | operands, in order; at least one |
| `-m, --mode=MODE` | the permission bits (`a=rw` − umask by default); symbolic modes are relative to `a=rw`, as GNU: then the umask is not applied |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them (as `mkdir`'s card).

- `-Z`
- `--context[=CTX]`

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

No rows are produced: `mkfifo` prints nothing on success.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `mkfifo.create` | Write | Path(each NAME); attrs mode |

## 6. Platform notes

Windows: no FIFOs in the file system: every operand is an error with the core's message; NOTES.md.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-05)

1. Default mode with umask 022: `prw-r--r--`.
2. `-m 600`: `prw-------`; `-m a=rw,u+x`: `prwxrw-rw-` (the umask is not applied to an explicit mode).
3. A bad mode: `mkfifo: invalid mode`, exit 1, nothing created (parse before any operand).
4. Exists: `mkfifo: cannot create fifo 'p': File exists`, exit 1; the other operands are still tried.
5. A missing parent: `mkfifo: cannot create fifo 'nodir/x': No such file or directory`, exit 1.
6. No operand: `mkfifo: missing operand` + `Try 'mkfifo --help' for more information.`, exit 1.
7. GNU applies the mode with `mkfifo` then, if `-m` was given, `lchmod`s to the exact bits (so the umask cannot take bits away); do the same through the core (`set_mode`).

When in doubt: `cargo xtask gnu-run mkfifo -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `mkfifo-basic` | pitfall 1 (`ls -l` style check of the mode in a structured or stat case) | text |
| `mkfifo-mode` | `-m 600` | text |
| `mkfifo-mode-symbolic` | `-m a=rw,u+x` | text |
| `mkfifo-multi` | two names, one existing (pitfall 4) | text |
| `mkfifo-bad-mode` | pitfall 3 | errors |
| `mkfifo-no-parent` | pitfall 5 | errors |
| `mkfifo-missing-operand` | pitfall 6 | errors |
| `mkfifo-context` | `-Z`: unsupported | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff mkfifo` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests mkfifo`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `mkfifo` of 1000 names given as operands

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
