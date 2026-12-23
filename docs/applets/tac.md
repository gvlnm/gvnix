# `tac` — Applet Spec Card

> Source of truth for scope. Read together with [CONTRIBUTING.md](../../CONTRIBUTING.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Transform |
| Input | Either |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/tac` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/tac`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | false (a record ends only at the next separator, and the last record comes first: a regular file is read from its end in blocks, as GNU does; standard input and any other non-seekable input is first copied to a temporary file in `$TMPDIR` (GNU's `copy_to_temp`, removed at exit) and then read the same way, so memory stays at the read buffer; only a single record longer than the buffer grows it, as in GNU; owner/Claude 2026-12-04, after G10: holding stdin cost 108 MB against GNU's 1.8 MB) |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Write each FILE (or standard input) to standard output, last record first. A record ends with the separator (newline by default); with `-b` the separator starts it.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/tac/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_tac.rs` (and `tests/fixtures/tac/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; none or `-`: standard input |
| `-b, --before` | the separator is attached before its record instead of after |
| `-r, --regex` | **step 2 (a later tac, not in gvnix 0.1.1: owner 2026-12-23); refused until then.** The separator is a regular expression: GNU's `re_compile_pattern` syntax (measure which: `tac -r -s '[0-9]+'` treats `+` as an operator). Use the core's `gvnix_applet_api::gnu::PosixRegex` with the dialect that matches; say which in NOTES.md |
| `-s, --separator=STRING` | the separator; `-s ''` (empty) is accepted: measure and match |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

`lineno` stays absent: the records are reversed, so no input numbering survives.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `tac.read` | Read | Path(each operand) |

## 6. Platform notes

Linux, macOS, Windows: the same. Reading a regular file from its end uses `seek`; a non-seekable input (pipe, FIFO, terminal) is buffered.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. A last record without a final separator stays attached to the record before it: `printf 'a\nb\nc' | tac` prints `cb\na\n` (no separator added).
2. `-b`: `printf 'a\nb\n' | tac -b` prints `\n\nba`.
3. `-s ,`: `printf 'a,b,c,' | tac -s ,` prints `c,b,a,`.
4. `-r -s '[0-9]+'`: `printf 'a1b22c' | tac -r -s '[0-9]+'` prints `c2b2a1` (GNU's regex search runs backwards and finds the shortest match at each step: measure more shapes and match them).
5. Errors: `tac: failed to open '/nonexist' for reading: No such file or directory`, exit 1, and the other operands are still written in order (stderr first in a terminal; compare stdout and stderr separately).
6. Binary input and invalid UTF-8 pass through byte for byte.

When in doubt: `cargo xtask gnu-run tac -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `tac-basic` | lines of a file | text |
| `tac-stdin` | standard input | text |
| `tac-no-trailing-nl` | last line without newline (pitfall 1) | text |
| `tac-before` | `-b` | text |
| `tac-separator` | `-s ,` | text |
| `tac-multi-file` | two files, each reversed on its own | text |
| `tac-empty` | empty input | text |
| `tac-missing-file` | pitfall 5, with a good file after it | errors |

Required with step 2 (`-r`, not scheduled; owner 2026-12-03 option A: 0.1.0 is plain tac and refuses `-r`): `tac-regex` (`-r -s '[0-9]+'`, text), its GNU answer already recorded in the applet's NOTES.md.

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff tac` runs the golden set against the standard corpus.

Also run the ported upstream tests (`cargo xtask uutils-tests tac`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `tac {corpus:random-1mib}x100`
- stdin: the same file through `stdin:` (the buffered path)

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
