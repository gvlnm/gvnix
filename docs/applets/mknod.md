# `mknod` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 6) |
| Kind | Effect |
| Input | None |
| Output | none |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/mknod` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/mknod`, vendored 2026-12-06) |
| Platforms | UNIX |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Make block or character special files, or FIFOs. **`applets/mkfifo` (merged) is the template**
for `-m MODE` (the core's mode parser; an explicit mode set exactly, umask not applied), `-Z`
and the errors; change only what this card says. The node is made through the core:
`AuthFs::mknod(path, kind, mode, rdev)` with `rdev = gvnix_applet_api::fs::makedev(major,
minor)` (api-0.123), so the auth policy sees it (class Write). Never `std::fs` or `libc`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/mknod/`. Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_mknod.rs` (no fixtures): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason (device nodes: "needs root").

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `NAME TYPE [MAJOR MINOR]` | TYPE `b` (block), `c` or `u` (character), `p` (FIFO); MAJOR and MINOR required for b/c/u, refused for p |
| `MAJOR`, `MINOR` | `0x`/`0X` hexadecimal, a leading `0` octal, else decimal; each must fit 32 bits |
| `-m, --mode=MODE` | as mkfifo: `a=rw` − umask by default; an explicit mode is set exactly |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them (as `mkfifo`'s card).

- `-Z` (GNU 9.4 without SELinux accepts and ignores it; gvnix refuses it, as mkfifo)
- `--context[=CTX]`

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

No rows are produced: `mknod` prints nothing on success.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `mknod.create` | Write | Path(NAME); attrs type, mode, major, minor |

## 6. Platform notes

Windows: no special files: an error with the core's message (`makedev` is `None`); NOTES.md.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image as uid 1000, 2026-12-06)

1. `mknod p p` makes a FIFO `prw-r--r--` (umask 022); `-m 600`: `prw-------`; `-m a=rw,u+x`:
   `prwxrw-rw-` (an explicit mode is not masked: set it exactly afterwards, as mkfifo).
2. Exists: `mknod: p: File exists`, exit 1 — the name bare (no quotes, no "cannot create").
3. A device unprivileged: `mknod: c1: Operation not permitted`, exit 1 (`c 1 3`, `b 7 0`,
   `u 1 3`, `c 0x1 3`): the numbers parsed, the system call refused. Golden cases record this.
4. Operand counts, each exit 1 with the Try line `Try 'mknod --help' for more information.`:
   - none: `mknod: missing operand`;
   - `NAME`: `mknod: missing operand after ‘p’`;
   - `NAME b|c|u` (or an unknown TYPE such as `z`) without numbers: `mknod: missing operand after
     ‘c’` then `Special files require major and minor device numbers.`;
   - `NAME c 1`: `mknod: missing operand after ‘1’` (no second line);
   - `NAME p 1 2`: `mknod: extra operand ‘1’` then `Fifos do not have major and minor device
     numbers.`
   Record `mknod x z 1 2` (an unknown TYPE with numbers) from GNU as well.
5. Bad numbers, exit 1, nothing made: `mknod: invalid minor device number ‘abc’`; `mknod:
   invalid major device number ‘4294967296’` (over 32 bits).
6. A bad mode: `mknod: invalid mode`, exit 1, nothing made (parse before anything is made).
7. Messages quote operands with ‘’ (`missing operand after ‘p’`) but print the file name bare
   in system errors (pitfalls 2-3).

When in doubt: `cargo xtask gnu-run mknod -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `mknod-fifo` | pitfall 1, default mode (a stat/ls-style check) | text |
| `mknod-mode` | `-m 600` | text |
| `mknod-mode-symbolic` | `-m a=rw,u+x` | text |
| `mknod-exists` | pitfall 2 | errors |
| `mknod-char-not-permitted` | pitfall 3, `c 1 3` and `u 1 3` | errors |
| `mknod-block-not-permitted` | pitfall 3, `b 7 0`, and `c 0x1 3` (hex parsed) | errors |
| `mknod-missing-operand` | pitfall 4, every form | errors |
| `mknod-fifo-extra` | pitfall 4, `p 1 2` | errors |
| `mknod-unknown-type` | `z`, with and without numbers | errors |
| `mknod-bad-number` | pitfall 5, both | errors |
| `mknod-bad-mode` | pitfall 6 | errors |
| `mknod-context` | `-Z`: unsupported | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

Unit tests (G3): the number parser (hex, octal, decimal, 32-bit bound) and that `rdev` is
`makedev(major, minor)` for a device (the system call itself needs root).

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff mknod` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests mknod`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- 1000 runs of `mknod NAME p` (one name per run: mknod takes one NAME)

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
