# `shuf` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5 |
| Kind | Transform |
| Input | Either |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/shuf` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/shuf`) |
| Platforms | ALL |
| `bounded_memory` | false |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operand) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Write a random permutation of the input lines, of the `-e` arguments, or of the numbers
`LO..HI` (`-i`). Owner's request (2026-11-12): `shuf -i 1-16000 -n 100 --sql …` works, and a
seeded run is reproducible.

`bounded_memory` is false because GNU holds the whole input to permute it (as GNU does).
With `-i` or with `-n K` and no `-r`, memory must not scale with the range or the input:
`-i 1-1000000000 -n 3` holds 3 numbers, not 10⁹ (GNU uses a sparse permutation for `-i`
and reservoir sampling for `-n` on input; match both properties).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/shuf/` (`shuf.rs`, `nonrepeating_iterator.rs`, `compat_random_source.rs`, `random_seed.rs`). Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Random numbers:** never `rand`/`getrandom` or upstream's RNG crates (card §11). Without `--random-source`, draw from `ctx.rng()` (api-0.37), which is seeded by the core's `--seed N` / `GVNIX_SEED` and from the OS otherwise. With `--random-source=FILE`, read bytes from FILE the way GNU does (`compat_random_source.rs` is upstream's port of GNU's `randread`; check it against GNU byte for byte, it is what makes `--random-source` outputs identical to GNU's).
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_shuf.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason. Tests that assert only "is a permutation of" stay as such; tests that pin exact output must use `--random-source` or `GVNIX_SEED`.
- Run `cargo xtask upstream shuf --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-e, --echo` | each ARG is an input line |
| `-i, --input-range=LO-HI` | the numbers LO through HI are the input lines; `LO = HI + 1` is an empty input |
| `-n, --head-count=COUNT` | at most COUNT lines; with `-r`, exactly COUNT |
| `-o, --output=FILE` | write to FILE (opened after the input is read, so it may name the input) |
| `--random-source=FILE` | random bytes from FILE; too few bytes is GNU's error `shuf: FILE: end of file` |
| `-r, --repeat` | lines may repeat; without `-n`, endless (stops on a closed downstream or cancel) |
| `-z, --zero-terminated` | NUL as the line delimiter |
| `[FILE]` | one input file (`-` = stdin); a second operand is GNU's "extra operand" error |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.shuf@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `line` | Str | Free | ALL | the line as GNU prints it (`-i`: the number in decimal) |
| 2 | `n` | U64 | Free | ALL | with `-i`: the number as an integer; NULL otherwise |
| 3 | `index` | U64 | Free | ALL | 1-based position of the line in the input (line number, `-e` argument number, or `n - LO + 1` for `-i`) |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default, `-e` | line, index |
| `-i` | line, n, index |

### 4.2 Plan lowering

`opaque` (a random order is no plan operation; `-n K` is not `limit K` of the input).

### 4.3 Pushdown support

None. `--sql "WHERE n % 2 = 0"` filters **after** the shuffle, so `shuf -i 1-16000 -n 100
--sql "WHERE n > 8000"` prints the drawn numbers above 8000 (fewer than 100), as a pipe into
`grep` would. Say so in USAGE.md.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| FILE operand (not `-e`, not `-i`) | `shuf.read` | Read | Path(FILE) |
| `--random-source=FILE` | `shuf.read` | Read | Path(FILE) |
| `-o FILE` | `shuf.write` | Write | Path(FILE) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Exact output is pinned only with `--random-source` (then it must equal GNU's byte for byte) or `GVNIX_SEED`/`--seed` (then it is gvnix's own, stable across builds and platforms; goldens `skip_gnu`). Never golden an unseeded run except as "is a permutation".
2. `-i` parsing: `LO-HI` with GNU's messages for `1-`, `-5`, `5-1` (`invalid input range: ‘5-1’`), `a-b`, overflow; `5-4` is an empty input (exit 0); `-i` with `-e` is `cannot combine -e and -i options` + the Try line, with a FILE an `extra operand`; `-i` twice is `multiple -i options specified`. All exit 1.
3. `-n 0` prints nothing and exits 0 without opening FILE (`shuf -n 0 /nonexistent` → exit 0, measured on GNU 9.4); `-n` larger than the input prints the whole permutation.
4. `-r` without `-n` is endless: check `ctx.cancelled()` and `Flow::Stop`; `shuf -r -e a | head -3` ends. `-r` with an empty input is GNU's error `shuf: no lines to repeat`.
5. A last line without a terminator gets one on output, as GNU.
6. Memory: `-i` uses a sparse permutation (upstream `nonrepeating_iterator.rs`), never a `Vec` of the range; `-n K` on input keeps K lines (reservoir) when GNU does. The reviewer runs `shuf -i 1-4000000000 -n 5` and `seq 1e7 | shuf -n 3` and measures RSS.
7. Error records carry `errno`/`code` (build them with `.io(&e)`, 04 §8).

When in doubt: `cargo xtask gnu-run shuf -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`) for every case that uses `--random-source` (put a fixed bytes file in the case); seeded cases are `skip_gnu`.

| Case id | What it covers | Suite |
|---|---|---|
| `shuf-basic-stdin` | reads stdin, `--random-source` | text |
| `shuf-file` | FILE operand, `--random-source` | text |
| `shuf-e` | `-e a b c`, `--random-source` | text |
| `shuf-i` | `-i 1-20`, `--random-source` | text |
| `shuf-n` | `-n 3`, `--random-source` | text |
| `shuf-r` | `-r -n 10 -e a b`, `--random-source` | text |
| `shuf-z` | `-z`, `--random-source` | text |
| `shuf-o-inplace` | `-o same-file` | text |
| `shuf-seeded` | `GVNIX_SEED=7 shuf -i 1-10` (skip_gnu, gvnix's own fixed order) | structured |
| `shuf-i-sql` | `GVNIX_SEED=7 shuf -i 1-16000 -n 100 --sql "WHERE n > 8000"` (skip_gnu) | structured |
| `shuf-random-source-short` | too few random bytes | errors |
| `shuf-r-empty` | `-r` on empty input | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `shuf-err-missing-file`, `shuf-err-permission`, `shuf-err-usage`, `shuf-auth-denied`, plus one `shuf-actions-<n>` case per row of §5
- structured (G6): `shuf-jsonl`, `shuf-describe`, `shuf-sql-1`, `shuf-sql-2`, `shuf-select`, `shuf-route`, `shuf-unknown-field`, `shuf-structured-input` (all seeded)
- pipeline (G7): `shuf-middle-stage`, `shuf-early-close`, `shuf-bounded-mem`, `shuf-pipefail`, `shuf-cancel`, `shuf-panic-isolation` (`bounded-mem` with `-i` or `-n`, see §1)
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff shuf` runs these against the standard corpus, every row with the same `--random-source` file:

- each flag alone
- -n 1, -n 5, -n 0 with FILE, -e and -i
- -r -n 20 with FILE, -e and -i
- -z with FILE and -e

Also run the ported upstream tests (`cargo xtask uutils-tests shuf`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB. GNU 9.4 needs ~2 MiB for both `shuf -i 1-4000000000 -n 5` and `seq 1e6 | shuf -n 3`.

- `shuf --random-source={corpus:random-1mib-x100} {corpus:numbers-1e6}`
- `shuf --random-source={corpus:random-1mib-x100} -i 1-1000000000 -n 1000`

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports (`RunCtx::rng()` replaces upstream's `rand`).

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
