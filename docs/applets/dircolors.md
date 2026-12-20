# `dircolors` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Source |
| Input | a dircolors file (optional) |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/dircolors` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/dircolors`, vendored 2026-12-07) |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the shell commands that set `LS_COLORS` from GNU's built-in database or a file. The built-in database and the `-p` text are GNU 9.4's, verbatim (the upstream copy; check it byte for byte against `dircolors -p` in the reference). `gvnix ls --color` reads the same `LS_COLORS`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/dircolors/`. Reuse is the first choice; where it differs from GNU coreutils 9.4 on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_dircolors.rs` (and `tests/fixtures/dircolors/` when it exists): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-b, --sh, --bourne-shell` |  |
| `-c, --csh, --c-shell` |  |
| `-p, --print-database` |  |
| `--print-ls-colors` |  |
| `FILE` | `-` is stdin |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None.

## 4. Schema

Text schema; rows mode: `{ key: Str, value: Str }` per entry of the resulting `LS_COLORS` (`di`, `*.c`, …).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |
| rows requested | key, value |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| a file operand | `dircolors.read` | Read | Path(FILE) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-07)

1. Shell from `$SHELL` when neither `-b` nor `-c` (a name ending in `csh` → csh syntax); with `SHELL` unset: `dircolors: no SHELL environment variable, and no shell type option given`, exit 1.
2. `TERM`/`COLORTERM` lines: entries after them apply only when `$TERM` matches one of the globs. With `TERM` unset, a file `DIR 01;34` / `TERM xterm` / `.c 01;32` gives `LS_COLORS='di=01;34:'` (the `.c` entry is skipped).
3. With no matching `TERM` at all, the built-in database gives `LS_COLORS='';` (the reference run has `TERM` unset); goldens set `TERM=xterm-256color` to get the full string.
4. `--print-ls-colors`: each entry as `ESC[<value>m<key>\t<value>ESC[0m`, one per line.
5. An unknown keyword is reported only in an applying section: after `TERM *`, `dircolors: b:2: unrecognized keyword BOGUS`, exit 1; outside one (no `TERM` matched) it is skipped silently, exit 0.
6. `-p` with a file operand: `dircolors: extra operand 'f'`, `file operands cannot be combined with --print-database (-p)`, then the Try line, exit 1.

When in doubt: `cargo xtask gnu-run dircolors -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `dircolors-default-term` | pitfall 3 with TERM=xterm-256color, -b and -c | text |
| `dircolors-no-term` | pitfall 3 | text |
| `dircolors-print-db` | `-p` verbatim | text |
| `dircolors-file-term` | pitfall 2 | text |
| `dircolors-print-ls` | pitfall 4 | text |
| `dircolors-shell-env` | pitfall 1 | text |
| `dircolors-bad-keyword` | pitfall 5 | errors |
| `dircolors-p-with-file` | pitfall 6 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff dircolors` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests dircolors`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `dircolors -b` (start-up bound); `dircolors -p`.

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
