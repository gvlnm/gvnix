# `sed` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M5 |
| Kind | Transform |
| Input | Either |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU sed 4.9 |
| Upstream (`upstream`) | evaluate uutils/sed @ `3b464d115afddedf2271ff7b3d9564aa2103d752` (tag 0.3.0; `vendor/uutils-sed`) at M5; otherwise fresh. Behaviour reference: GNU sed 4.9 |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Stream editor. Its `:label`/`b`/`t` branching inspired the routing design; `w file` maps to ports.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-sed/` if vendored in C0.10. If it exists and matches GNU on `gnu-run` checks, treat it exactly like a uutils coreutils source (reuse mandatory). If not, write fresh code and say why in `UPSTREAM.md`.
- **Tests:** its test files, if vendored.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-n, --quiet` |  |
| `-e SCRIPT, -f FILE` |  |
| `-E, -r` | ERE |
| `-i[SUFFIX]` | in-place (**Write action**) |
| `-s` | separate files |
| `-z` |  |
| `-u, -l N` | accepted |
| `--posix` | GNU's extensions refused as GNU 4.9 refuses them (`z W R F T`, `first~step`, `addr,~N`, `0,/re/`, `s///i m`) |
| `addresses` | N, $, /re/, \%re%, first~step, addr1,+N, addr1,~N, 0,/re/, `!` |
| `commands` | s y d D p P n N g G h H x b t T : q Q = a i c r R w W l e(→ unsupported) F z { } # |
| `s flags` | g p N i I m M e(→ unsupported) w FILE |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- e command and s///e (Exec)
- `--sandbox` (we are always sandboxed for e)
- `--follow-symlinks`
- `--debug` (GNU's trace format; added 2026-11-15 by Claude, the card's owner)
- back-references inside a regex pattern (`\(a\)\1`): the core's regex engines have none (as the grep card)

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line, lineno |

### 4.2 Plan lowering

`opaque` (the special case `sed -n '/re/p'` → `PlanFragment::filter(line REGEXP re)`).

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `sed.read` | Read | Path(each operand); -f FILE |
| -i | `sed.write_inplace` | Write | Path(each operand) |
| w/W FILE, s///w FILE | `sed.write` | Write | Path(FILE) |
| r/R FILE | `sed.read` | Read | Path(FILE) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. `w /dev/stdout` and `w /dev/stderr` are special.
2. BRE vs ERE translation (shared core helper).
3. `-i` writes a temp file and renames it, preserving mode.
4. `$` with -s/-i is per file.
5. `N` at the last line prints the pattern space (GNU behaviour unless POSIXLY_CORRECT).

When in doubt: `cargo xtask gnu-run sed -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `sed-basic-stdin` | reads stdin | text |
| `sed-multi-operand` | more than one operand | text |
| `sed-s-basic` | `s/a/b/` | text |
| `sed-s-g` | `s/a/b/g` | text |
| `sed-n-p` | `-n /x/p` | text |
| `sed-d-range` | `2,4d` | text |
| `sed-step` | `0~2d` | text |
| `sed-hold` | `1!G;h;$!d` (tac) | text |
| `sed-branch` | `:a;N;$!ba;s/\n/,/g` | text |
| `sed-t` | `t` loop | text |
| `sed-y` | `y/abc/xyz/` | text |
| `sed-aic` | `a`, `i`, `c` | text |
| `sed-w-file` | `w out` | text |
| `sed-i-inplace` | `-i.bak` | text |
| `sed-E-groups` | `-E 's/(a)(b)/\2\1/'` | text |
| `sed-q` | `5q` | text |
| `sed-l` | `l` | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `sed-err-missing-file`, `sed-err-permission`, `sed-err-usage`, `sed-auth-denied`, plus one `sed-actions-<n>` case per row of §5
- structured (G6): `sed-jsonl`, `sed-describe`, `sed-sql-1`, `sed-sql-2`, `sed-select`, `sed-route`, `sed-unknown-field`, `sed-structured-input`
- pipeline (G7): `sed-middle-stage`, `sed-early-close`, `sed-bounded-mem`, `sed-pipefail`, `sed-cancel`, `sed-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff sed` runs these against the standard corpus:

- each command alone
- each address form with p

Also run the ported upstream tests (`cargo xtask uutils-tests sed`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `sed s/a/b/g {corpus:random-1mib}x100 > /dev/null`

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
