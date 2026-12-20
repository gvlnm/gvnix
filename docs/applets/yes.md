# `yes` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Source |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/yes` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/yes`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true (one line is built once and written again and again) |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Repeatedly output a line with all the STRING arguments separated by spaces, or `y`, until the output is closed. Its use is in pipelines (`yes | cmd`), so stopping cleanly when the consumer stops is the point.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/yes/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_yes.rs` (and `tests/fixtures/yes/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `STRING…` | the line's words, joined by one space; none: `y` |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope. Arguments are data: a word after `--` is a word (`yes -- -n` prints `-n`); options before it are GNU's.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

`lineno` stays absent: the lines are not the lines of any input.

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `yes.print` | Read | none |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. `yes a b` prints `a b`; `yes ''` prints empty lines (`\n` each).
2. `yes -- -n` prints `-n`; `yes --bogus`: `yes: unrecognized option '--bogus'` + the Try line, exit 1.
3. A closed output ends it quietly: in a pipeline whose reader stops (`yes | head -2`), stop at `Flow::Stop`, no message (the core's early-close rules, G7 `early-close`).
4. A failing output: `yes > /dev/full` prints `yes: standard output: No space left on device`, exit 1.
5. It never ends on its own: every test bounds it (a `head`, a byte cap); G9's edge rows cut stdout at 1 MiB, which is fine (exit 141 after the cut).
6. Throughput matters (`yes` feeds benchmarks and fills files): write large blocks of the repeated line, not one line per write, as GNU does.

When in doubt: `cargo xtask gnu-run yes -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `yes-default` | `yes \| head -n 3` (pipeline case: `y` ×3) | pipeline |
| `yes-words` | `yes a b \| head -n 2` | pipeline |
| `yes-empty-string` | `yes '' \| head -n 2` (two empty lines) | pipeline |
| `yes-dashdash` | `yes -- -n \| head -n 2` | pipeline |
| `yes-bad-option` | `--bogus` | errors |
| `yes-full` | output to `/dev/full` (pitfall 4) | errors |

**`yes` never ends: every case must bound it** (corrected 2026-12-02: the two rows above
lacked their `| head`). A pipeline case ends with `| head -n N` (or `-c N`); a case that
must run `yes` alone (`--sql`, `--select`, a `--port`) also pipes into `head`. No case may
rely on a timeout or a signal to stop `yes`: they are slow and timing-dependent. The edge
suite's generated stdin cases ignore stdin for `yes` and must be bounded the same way.

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff yes`: every case bounded by a byte cap (`head -c`), as §8.

Also run the ported upstream tests (`cargo xtask uutils-tests yes`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- pipeline row: `yes | head -c 1G` against GNU's (`gvnix_stages`/`gnu_stages`, 05 §G10)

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
