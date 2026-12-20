# `sort` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M5 |
| Kind | Transform |
| Input | Either |
| Output | pass-through (rows or text) |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/sort` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/sort`) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Sort lines or rows. Memory is bounded by spilling to disk (external merge sort).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/sort/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_sort.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream sort --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-b, -d, -f, -i` | ignore blanks / dictionary / fold case / ignore non-printing |
| `-g, -h, -M, -n, -V, -R` | general numeric / human / month / numeric / version / random (with --random-source) |
| `-k, --key=KEYDEF` | GNU key specs incl. per-key options; with structured input also field names: `-k size` |
| `-t, --field-separator` |  |
| `-r` |  |
| `-s, --stable` |  |
| `-u, --unique` |  |
| `-c, -C, --check` |  |
| `-m, --merge` |  |
| `-o, --output=FILE` |  |
| `-S, --buffer-size` |  |
| `-T, --temporary-directory` |  |
| `-z` |  |
| `--parallel=N` |  |
| `--files0-from=F` |  |
| `--debug` | key annotations |
| `--batch-size=NMERGE` | merge fan-in |
| `--sort=WORD` | general-numeric, human-numeric, month, numeric, random, version |
| `--random-source=FILE` | bytes for `-R` |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `--compress-program` (Exec)

Collation follows the locale (owner, 2026-11): compare with
`gvnix_applet_api::Collation::from_ctx(ctx)`, as `ls` does — byte order for `C`, `POSIX`,
`C.UTF-8` or no locale, the ICU collation tuned to glibc otherwise. `-f`, `-d`, `-i`, `-M`
and the last-resort comparison follow GNU's rules on top of it.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | pass-through of the input schema |

With structured input, `-k NAME` (a field name of the input schema; the global ordering
options such as `-r` apply to it) sorts by that field's typed value: numbers as numbers,
times as times, text by the collation. A numeric KEYDEF such as `-k 2,2n` on structured input
sorts by the rendered text line, as GNU would on the text.
### 4.2 Plan lowering

Keys that are whole fields (structured, `-k NAME`) or the whole line with no ordering option
other than `-r` → `PlanFragment::sort(keys, stable)`, so `explain` shows a Sort node.
Everything else (KEYDEF positions, `-n`/`-h`/`-V`/…, `-u`, `-c`, `-m`) → `opaque` with the
in-applet comparator.

### 4.3 Pushdown support

Pass-through projection.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `sort.read` | Read | Path(each operand) |
| -o FILE | `sort.write` | Write | Path(FILE) |
| spill | `sort.tmp` | Write | Path(-T dir or ctx.tmp_dir()) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. `-o` may name one of the inputs (sort reads everything before writing).
2. Last-resort comparison (whole line, byte order) unless -s.
3. `-n` doesn't handle `+` signs or thousands separators in the C locale.
4. `-h` order: K < M < G …
5. Spill files go in `-T` or `ctx.tmp_dir()` and are deleted on exit, cancel, and panic.
   Prefer unnamed temp files (`gvnix_ports::spill_pair`'s approach) where the platform has them.
6. Memory: `-S` (default: GNU's heuristic capped by a fixed budget, documented in NOTES.md)
   bounds the in-memory run; above it, sorted runs spill and are k-way merged (`--batch-size`
   fan-in, GNU default 16). Peak RSS must stay bounded on the 1 GiB case.
7. `-R` uses `--random-source` when given, else the run's seed (`--seed`/`GVNIX_SEED`, the
   core's) so a seeded run is reproducible; equal keys still group together.
8. `-c`/`-C`: GNU's message `sort: FILE:N: disorder: LINE`, exit 1; `-C` silent.
9. Error records carry `errno`/`code` (build them with `.io(&e)`, 04 §8).

When in doubt: `cargo xtask gnu-run sort -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `sort-basic-stdin` | reads stdin | text |
| `sort-multi-operand` | more than one operand | text |
| `sort-default` | lines | text |
| `sort-n` | `-n` | text |
| `sort-rn` | `-rn` | text |
| `sort-k2` | `-k2` | text |
| `sort-k2n-t` | `-t, -k2,2n` | text |
| `sort-u` | `-u` | text |
| `sort-s` | `-s -k1,1` | text |
| `sort-h` | `-h` | text |
| `sort-V` | `-V` | text |
| `sort-M` | `-M` | text |
| `sort-f` | `-f` | text |
| `sort-c-sorted` | `-c` | text |
| `sort-c-unsorted` | `-c` error | errors |
| `sort-m` | `-m` | text |
| `sort-o-inplace` | `-o same-file` | text |
| `sort-z` | `-z` | text |
| `sort-big-spill` | 1 GiB input with `-S 32M` | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `sort-err-missing-file`, `sort-err-permission`, `sort-err-usage`, `sort-auth-denied`, plus one `sort-actions-<n>` case per row of §5
- structured (G6): `sort-jsonl`, `sort-describe`, `sort-sql-1`, `sort-sql-2`, `sort-select`, `sort-route`, `sort-unknown-field`, `sort-structured-input`
- pipeline (G7): `sort-middle-stage`, `sort-early-close`, `sort-bounded-mem`, `sort-pipefail`, `sort-cancel`, `sort-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff sort` runs these against the standard corpus:

- each ordering flag alone and with -r
- -k with every per-key option
- -u with -k
- -t with -k

Also run the ported upstream tests (`cargo xtask uutils-tests sort`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `sort {corpus:numbers-1e6}`
- `sort -n {corpus:numbers-1e6}`
- `sort -S 64M {corpus:lines-1gb}`
- `sort -t ' ' -k2,2 -k1,1 {corpus:lines-1gb}` (keyed: 0.1.0 was 1.7× GNU's single-thread time, 33.6 s vs 19.8 s, found by the F16 benchmark; 0.1.1, with a cached first-key prefix and chunks sorted on `ctx.par_map`, measured 1.02–1.44× GNU at 8 threads: bench `sort-4`)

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
| G12 Review (Claude) | self-review + owner spot check | [ ] |
