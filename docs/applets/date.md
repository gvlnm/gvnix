# `date` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/date` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/date`) |
| Platforms | ALL (-s: Linux only in pilot) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print or set the system date and time. **The canonical action example**: `date` is Read, `date -s` is Admin.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/date/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_date.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream date --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `+FORMAT` | via `format_gnu_time` |
| `-d, --date=STRING` | via `parse_gnu_date` (pilot subset) |
| `-f, --file=DATEFILE` | one date per line |
| `-I[FMT], --iso-8601[=FMT]` | date, hours, minutes, seconds, ns |
| `-R, --rfc-email` |  |
| `--rfc-3339=FMT` | date, seconds, ns |
| `-r, --reference=FILE` | file's mtime |
| `-s, --set=STRING` | set the clock (**Admin**) |
| `-u, --utc, --universal` |  |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `--debug`
- free-form `-d` strings beyond the `parse_gnu_date` pilot subset

## 4. Schema

Schema id: `coreutils.date@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `time` | Time | Free | ALL | the instant |
| 2 | `text` | Str | Free | ALL | the formatted output |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | time, text |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| default | `date.read` | Read | None |
| -r FILE | `date.read` | Read | Path(FILE) |
| -f FILE | `date.read` | Read | Path(FILE) |
| -s/--set | `date.set_clock` | Admin | Clock |

## 6. Platform notes

`-s`: `linux.rs` uses clock_settime (needs CAP_SYS_TIME); others unsupported. Tests run `-s` only under `GVNIX_TEST_FAKE_CLOCK=1` (core fake sys).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Use `ctx.now()`; golden tests pin it with `GVNIX_TEST_NOW` and GNU uses faketime.
2. Default format: `%a %b %e %H:%M:%S %Z %Y` in the C locale.
3. GNU strftime extensions: `%-d`, `%_H`, `%0e`, `%^a`, `%#Z`, `%:z`, `%::z`, `%N`, `%s`, `%q`.
4. `-d` and `-s` together: `-s` wins with that date (record from GNU).

When in doubt: `cargo xtask gnu-run date -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `date-multi-operand` | more than one operand | text |
| `date-default` | default format | text |
| `date-u` | `-u` | text |
| `date-fmt-basic` | `+%Y-%m-%d` | text |
| `date-fmt-ext` | `+%-d %_H %^a %:z %N` | text |
| `date-I` | `-I` | text |
| `date-Iseconds` | `-Iseconds` | text |
| `date-R` | `-R` | text |
| `date-rfc3339` | `--rfc-3339=seconds` | text |
| `date-d-iso` | `-d 2020-02-29T12:00:00Z` | text |
| `date-d-epoch` | `-d @86400` | text |
| `date-d-relative` | `-d '2 days ago'` | text |
| `date-r` | `-r file` | text |
| `date-f` | `-f datefile` | text |
| `date-bad-date` | error | errors |
| `date-s-action` | actions case for `-s` | errors (actions) |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `date-err-missing-file`, `date-err-permission`, `date-err-usage`, `date-auth-denied`, plus one `date-actions-<n>` case per row of §5
- structured (G6): `date-jsonl`, `date-describe`, `date-sql-1`, `date-sql-2`, `date-select`, `date-route`, `date-unknown-field`
- pipeline (G7): `date-middle-stage`, `date-early-close`, `date-bounded-mem`, `date-pipefail`, `date-cancel`, `date-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff date` runs these against the standard corpus:

- every strftime directive
- -I with each FMT
- --rfc-3339 with each FMT

Also run the ported upstream tests (`cargo xtask uutils-tests date`, see §1.1).

## 10. Benchmarks (G10)

G10 waived for this applet (trivial or side-effect only). Record one timing in `NOTES.md` for information.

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
