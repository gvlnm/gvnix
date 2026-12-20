# `sync` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 6) |
| Kind | Effect |
| Input | None |
| Output | none |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/sync` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/sync`, vendored 2026-12-06) |
| Platforms | portable |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Flush cached writes to storage: with no FILE, every file system (`sync(2)`); with FILEs, each
one (`fsync`), only its data (`-d`, `fdatasync`) or its whole file system (`-f`, `syncfs`).
Everything goes through the core (api-0.123): `gvnix_applet_api::fs::sync_all_filesystems()`,
and `AuthFs::open_for_sync(path)` → `SyncHandle::{sync_all, sync_data, sync_file_system}` (the
open is GNU's: read-only, non-blocking, so a FIFO does not hang). Never `std::fs` or `libc`.
Template for the operand loop and the messages: `applets/mkfifo`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/sync/`. Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_sync.rs` (no fixtures): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `[FILE]…` | none: every file system; else each FILE, in order, all of them even after an error |
| `-d, --data` | only the data (`fdatasync`); needs a FILE |
| `-f, --file-system` | the file systems holding the FILEs (`syncfs`); with no FILE: every file system |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

No rows are produced: `sync` prints nothing on success.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| no FILE | `sync.all` | Write | None |
| FILE… | `sync.file` | Read | Path(each FILE); attrs mode (file, data, file-system) |

## 6. Platform notes

`-f` where there is no `syncfs` (macOS): every file system (the core does it). Windows: a FILE is
flushed (`sync_all`); no FILE: nothing to do, exit 0; NOTES.md.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-06)

1. `sync`, `sync -f` (no FILE), `sync f d` (a file and a directory), `sync -d f`, `sync -f f`:
   no output, exit 0.
2. `-d` with no FILE: `sync: --data needs at least one argument`, exit 1.
3. `-d` and `-f` together: `sync: cannot specify both --data and --file-system`, exit 1 (checked
   before the operands).
4. A missing FILE: `sync: error opening 'nosuch': No such file or directory`, exit 1; the other
   FILEs are still flushed (also with `-f`).
5. A FIFO: the open does not wait for a writer; the flush fails: `sync: error syncing 'sp':
   Invalid argument`, exit 1. No hang (a golden case with a FIFO operand, under a timeout).
6. The read-only open is refused (`EACCES`): try write-only; if that fails too, the message is
   the read-only open's error (the core does this: `open_for_sync`).

When in doubt: `cargo xtask gnu-run sync -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `sync-all` | no FILE | text |
| `sync-files` | a file and a directory | text |
| `sync-data` | `-d f` | text |
| `sync-file-system` | `-f f`, and `-f` with no FILE | text |
| `sync-data-no-file` | pitfall 2 | errors |
| `sync-data-and-fs` | pitfall 3 | errors |
| `sync-missing` | pitfall 4, with a good FILE after it | errors |
| `sync-fifo` | pitfall 5 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff sync` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests sync`, see §1.1).

## 10. Benchmarks (G10)

G10 waived: the time is the storage's, not the applet's. Record one timing in `NOTES.md` for
information (`sync` of 1000 small files given as operands).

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
