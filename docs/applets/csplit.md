# `csplit` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Effect |
| Input | text (one file or stdin) |
| Output | files + text rows (sizes) |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/csplit` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/csplit`, vendored 2026-12-07) |
| Platforms | ALL |
| `bounded_memory` | false (a `/REGEX/` with a negative offset holds lines) |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Split a file into pieces at line numbers and regular-expression matches (`N`, `/RE/[OFFSET]`, `%RE%[OFFSET]`, `{N}`, `{*}`), writing `xx00`, `xx01`, … and printing each piece's size. Files are created through `ctx.fs()` (`applets/split`, merged, is the template for writing pieces); regexes are the core's GNU BRE (`gnu::posix_regex`, as `grep -G`/`expr`).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/csplit/`. Reuse is the first choice; where it differs from GNU coreutils 9.4 on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_csplit.rs` (and `tests/fixtures/csplit/` when it exists): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `PATTERN…` | `N`, `/RE/[+-N]`, `%RE%[+-N]`, `{N}`, `{*}` |
| `-b, --suffix-format=FORMAT` | printf `%d %i %u %o %x %X` with flags and width |
| `-f, --prefix=PREFIX` |  |
| `-k, --keep-files` |  |
| `--suppress-matched` |  |
| `-n, --digits=DIGITS` |  |
| `-s, -q, --quiet, --silent` |  |
| `-z, --elide-empty-files` |  |
| `--help`, `--version` | `--help`: GNU's text; `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

None.

## 4. Schema

Text schema for the size lines; rows mode: `{ file: Str, bytes: U64 }`, one per piece.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |
| rows requested | file, bytes |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| an input file | `csplit.read` | Read | Path(INPUT) |
| always | `csplit.write` | Write | Path(PREFIX + '*'), attr suffix format |
| on an error without `-k` | `csplit.delete` | Delete | the pieces it created |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-07)

1. `csplit s 4` on `seq 10`: pieces `1..3` and `4..10`; prints `6` and `15` (their sizes).
2. `/5/ '{*}'`: repeat until no match; `%RE%` skips to the match without writing a piece.
3. A line number past the end: `csplit: '20': line number out of range`, exit 1. The sizes of the pieces written before it are still printed (`21`); without `-k` those pieces are then removed (no `xx*` left), with `-k` they stay.
4. `-z` leaves out empty pieces and numbers the kept ones consecutively (`csplit -z s /1/ /5/` on `seq 10`: `xx00` = lines 1-4, `xx01` = 5-10; prints `8`, `13`).
5. `-f pre -n 3 -b '%03d.txt'`: `pre000.txt`; `-b` overrides `-n`.
6. A pattern that is not a number or a regex: `csplit: 'x': invalid pattern`, exit 1, nothing written.

When in doubt: `cargo xtask gnu-run csplit -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `csplit-lineno` | pitfall 1 | text |
| `csplit-regex-repeat` | pitfall 2 | text |
| `csplit-skip` | `%RE%` | text |
| `csplit-offsets` | `/RE/+2`, `/RE/-1` | text |
| `csplit-elide` | pitfall 4 | text |
| `csplit-suffix` | pitfall 5 | text |
| `csplit-suppress` | `--suppress-matched` | text |
| `csplit-out-of-range` | pitfall 3, without and with `-k` | errors |
| `csplit-bad-pattern` | pitfall 6 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff csplit` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests csplit`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `csplit` of a 64 MiB file at `/^x/ '{*}'` with 1000 matches.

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
