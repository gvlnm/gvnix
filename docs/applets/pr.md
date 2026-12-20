# `pr` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Transform |
| Input | text (files or stdin) |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/pr` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/pr`, vendored 2026-12-07) |
| Platforms | ALL |
| `bounded_memory` | false (`-m` and columns hold a page) |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Paginate or columnate files for printing: page headers with date, file name and page number, columns (`-COLUMN`, `-a`), merging (`-m`), numbering (`-n`), form feeds. The header's date is the file's modification time (stdin: the current time), in the format `%Y-%m-%d %H:%M` (`-D`), from `ctx.clock()` and the file metadata; goldens set the mtime with `touch -d` in their setup or use `-h`/`-t`/`-T`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/pr/`. Reuse is the first choice; where it differs from GNU coreutils 9.4 on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_pr.rs` (and `tests/fixtures/pr/` when it exists): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `+FIRST[:LAST]`, `--pages` |  |
| `-COLUMN, --columns` |  |
| `-a, --across` |  |
| `-c, --show-control-chars` |  |
| `-d, --double-space` |  |
| `-D, --date-format` |  |
| `-e[CHAR[WIDTH]]`, `--expand-tabs` |  |
| `-F, -f, --form-feed` |  |
| `-h, --header` |  |
| `-i[CHAR[WIDTH]]`, `--output-tabs` |  |
| `-J, --join-lines` |  |
| `-l, --length` |  |
| `-m, --merge` |  |
| `-n[SEP[DIGITS]]`, `--number-lines` |  |
| `-N, --first-line-number` |  |
| `-o, --indent` |  |
| `-r, --no-file-warnings` |  |
| `-s[CHAR]`, `--separator` |  |
| `-S[STRING]`, `--sep-string` |  |
| `-t, --omit-header` |  |
| `-T, --omit-pagination` |  |
| `-v, --show-nonprinting` |  |
| `-w, --width` |  |
| `-W, --page-width` |  |
| `--help`, `--version` | `--help`: GNU's text; `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

None.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| a file operand | `pr.read` | Read | Path(each file operand) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-07)

1. Default page: 66 lines = 5 header lines (2 blank, the header, 2 blank), 56 text lines, 5 trailer lines. The header is `DATE` + the file name centred + `Page N`, in 72 columns.
2. `-l 10`: a page length ≤ 10 leaves no room for header and trailer, so they are omitted, as with `-t` (the first 10 lines come out plain).
3. `-2 -t`: columns separated by tabs to the column width (`1\t\t\t\t    36`): GNU's tab output (`-i` default off, but column padding uses spaces, then the column separator); match exactly, many cases.
4. `+99` past the last page: `pr: starting page number 99 exceeds page count 2` on stderr, exit **0**.
5. `-m` merges files side by side, one column per file, truncated to the column width.
6. `-n`: 5-digit number + TAB (`    1\t1`).
7. A missing file: `pr: x: No such file or directory`, exit 1, the others still printed; `-r` silences the message.

When in doubt: `cargo xtask gnu-run pr -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `pr-default` | pitfall 1 (file with a fixed mtime) | text |
| `pr-short-page` | pitfall 2 | text |
| `pr-columns` | pitfall 3: -2 -3 -a | text |
| `pr-merge` | pitfall 5 | text |
| `pr-number` | pitfall 6 | text |
| `pr-header` | -h, -D, -t, -T | text |
| `pr-pages` | +2:3 and pitfall 4 | text |
| `pr-formfeed` | -F, -f | text |
| `pr-missing-file` | pitfall 7 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff pr` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests pr`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `pr -3` on a 64 MiB text file; `pr -m` of two 32 MiB files.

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
