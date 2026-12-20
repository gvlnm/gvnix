# `grep` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5 |
| Kind | Transform |
| Input | Either |
| Output | Rows |
| Compatible with (`gnu_ref`) | GNU grep 3.11 |
| Upstream (`upstream`) | evaluate uutils/grep @ `2ff48db61cb0588a89115461db1c0baf686bce83` (tag 0.2.0; `vendor/uutils-grep`), otherwise fresh. Behaviour reference: GNU grep 3.11. Regex via the `regex` re-export; BRE/ERE translated by the core helper `posix_regex` |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print lines that match patterns.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none. Fresh implementation; reuse shared helpers from the prelude. `UPSTREAM.md` just says "fresh" with the reason.
- **Tests:** none (GNU grep's own test-suite cases may be adapted as golden cases).

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-E, -F, -G` | ERE, fixed strings, BRE (default) |
| `-e PATTERNS, -f FILE` | patterns |
| `-i, --no-ignore-case` |  |
| `-v, --invert-match` |  |
| `-w, -x` | word / line match |
| `-c, --count` |  |
| `-l, -L` | files with / without matches |
| `-m, --max-count=NUM` |  |
| `-o, --only-matching` |  |
| `-q, -s` | quiet / suppress file errors |
| `-n, -b, -H, -h, --label` | line number, byte offset, filename |
| `-A, -B, -C NUM` | context |
| `-r, -R, --include, --exclude, --exclude-dir` | recursion |
| `-a, -I, --binary-files` | binary handling |
| `-z, -Z` | NUL data / NUL after file name |
| `--color=never` | accepted |
| `--line-buffered` | accepted |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `-P` (PCRE)
- back-references `\1` in BRE/ERE (reject with a clear error)
- `--color=always`
- `-T`
- `-U`

## 4. Schema

Schema id: `gvnix.grep@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `file` | Path | Free | ALL | file name |
| 2 | `lineno` | U64 | Free | ALL | line number |
| 3 | `byte_offset` | U64 | Free | ALL | byte offset of line (or match with -o) |
| 4 | `line` | Str | Free | ALL | the line |
| 5 | `match` | Str | Free | ALL | matched text (-o) |
| 6 | `kind` | Str | Free | ALL | match / context / separator |
| 7 | `count` | U64 | Free | ALL | -c count per file |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | file, line, kind |
| -n | + lineno |
| -b | + byte_offset |
| -o | + match |
| -c | file, count |

### 4.2 Plan lowering

A single `-e`/positional pattern with no context, -c, -l, -L, -o, or -m options, on structured or text input → `PlanFragment::filter(line REGEXP p)` (with `NOT` for -v). Everything else → `opaque`.

### 4.3 Pushdown support

None (it is the filter).

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `grep.read` | Read | Path(each operand); -f FILE |
| -r/-R | `grep.read` | Read | attr recursive; sub-paths via authorize_path |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Exit codes: 0 if any line is selected, 1 if none, 2 on error **even if there were matches** (unless -q and a match occurred).
2. Filename prefix is the default with more than one file, or with -r.
3. Context separators `--` between groups; `-A/-B/-C` merge overlapping groups.
4. Binary files: `Binary file x matches` (3.11 wording; record from GNU).
5. BRE: `\(` `\)` `\{` `\}` `\|` `\+` `\?` are GNU extensions; `*` at the start is literal.
6. `-w`: word constituents are letters, digits, underscore.
7. `-r` with no operand searches `.`; doesn't follow symlinks (but -R does).

When in doubt: `cargo xtask gnu-run grep -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `grep-basic-stdin` | reads stdin | text |
| `grep-multi-operand` | more than one operand | text |
| `grep-basic` | simple match | text |
| `grep-i` | `-i` | text |
| `grep-v` | `-v` | text |
| `grep-w` | `-w` | text |
| `grep-x` | `-x` | text |
| `grep-c` | `-c` multi-file | text |
| `grep-l` | `-l` | text |
| `grep-L` | `-L` | text |
| `grep-n-H` | `-nH` | text |
| `grep-o` | `-o` | text |
| `grep-m2` | `-m 2` | text |
| `grep-A1` | `-A 1` | text |
| `grep-C1-merge` | `-C 1` overlapping | text |
| `grep-E-alt` | `-E 'a\|b'` | text |
| `grep-F` | `-F 'a.b'` | text |
| `grep-bre-ext` | BRE `\(a\)\{2\}` | text |
| `grep-r` | `-r` tree | text |
| `grep-include` | `-r --include='*.txt'` | text |
| `grep-binary` | binary file match | text |
| `grep-q` | `-q` exit code | text |
| `grep-exit2-with-match` | missing file + match | text |
| `grep-z` | `-z` | text |
| `grep-backref-reject` | back-reference rejected | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `grep-err-missing-file`, `grep-err-permission`, `grep-err-usage`, `grep-auth-denied`, plus one `grep-actions-<n>` case per row of §5
- structured (G6): `grep-jsonl`, `grep-describe`, `grep-sql-1`, `grep-sql-2`, `grep-select`, `grep-route`, `grep-unknown-field`, `grep-structured-input`
- pipeline (G7): `grep-middle-stage`, `grep-early-close`, `grep-bounded-mem`, `grep-pipefail`, `grep-cancel`, `grep-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff grep` runs these against the standard corpus:

- the golden set
- -c -v
- -l -i
- -on
- -bo

Also run the ported upstream tests (`cargo xtask uutils-tests grep`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `grep ERROR {corpus:log-1gb}`, output to a pipe (`output_pipe: true`): with stdout on
  /dev/null GNU stops at the first match (`dev_null_output`: a behaviour gvnix matches),
  but then the row would time almost nothing
- `grep -c -E 'a|b' {corpus:random-1mib-x100}`, output to a pipe (`-c` stops early on
  /dev/null too)
- `grep -rn TODO {corpus:tree-10k}`, `exit_code: 1` (the tree's files are empty: no line is
  selected, the walk and the opens are what is timed)

## 11. Allowed extra dependencies

- aho-corasick (only if needed for -F with many patterns)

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
