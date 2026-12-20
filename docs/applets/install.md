# `install` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 8) |
| Kind | Effect |
| Input | files |
| Output | files (+ `-v` text) |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/install` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/install`, vendored 2026-12-07) |
| Platforms | Unix (Windows: no modes/owners; NOTES.md) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Copy files and set their mode (default 0755), owner and group; create directories (`-d`, `-D`). Built from the core's copy, mode and owner APIs as `cp`, `chmod`, `chown` and `mkdir` use them (all merged: their `src/` are the templates). `-s` runs the strip program through `ctx.spawn_external` (its `Exec` action), as `env` and `find -exec` do.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/install/`. Reuse is the first choice; where it differs from GNU coreutils 9.4 on a `gnu-run` check, the reference wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_install.rs` (and `tests/fixtures/install/` when it exists): port every test for an in-scope flag or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-b`, `--backup[=CONTROL]`, `-S, --suffix` | as `cp`'s backups |
| `-c` | ignored |
| `-C, --compare` | skip when source and destination are equal (contents, mode, owner) |
| `-d, --directory` |  |
| `-D` | create the leading directories of DEST (and of `-t DIR`) |
| `-g, --group` |  |
| `-m, --mode` | numeric and symbolic |
| `-o, --owner` |  |
| `-p, --preserve-timestamps` |  |
| `-s, --strip`, `--strip-program` |  |
| `-t, --target-directory`, `-T, --no-target-directory` |  |
| `-v, --verbose` |  |
| `--debug` | as GNU's `cp --debug` |
| `--help`, `--version` | `--help`: GNU's text; `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |

## 3. Flags — out of scope (pilot)

`-Z`, `--context`, `--preserve-context` (SELinux): `install: SELinux is not supported`, exit 1 (NOTES.md).

## 4. Schema

Text schema for `-v`; rows mode: `{ source: Str, dest: Str, action: Str }` (`copy`, `mkdir`, `backup`).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |
| rows requested | source, dest, action |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| a source | `install.read` | Read | Path(each source) |
| always | `install.write` | Write | Path(each destination); attrs mode |
| `-d`, `-D` | `install.create_dir` | Write | Path(each directory created) |
| `-o`, `-g` | `install.set_owner` | Admin | Path(each destination); attrs uid, gid |
| `-s` | `install.exec` | Exec | the strip program |

## 6. Platform notes

Windows: modes and owners are refused with the core's `Unsupported`; NOTES.md.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-07)

1. `install a b` with `a` at 0600: `b` is **0755** (the default mode, not the source's).
2. `install -d d1/d2`: creates both, 0755; `-D a e/f/g` creates `e/f/` first.
3. `install a nodir/x`: `install: cannot create regular file 'nodir/x': No such file or directory`, exit 1.
4. `install a` alone: `install: missing destination file operand after 'a'` + the Try line, exit 1.
5. `-o root` as a user: `install: cannot change ownership of 'i': Operation not permitted`, exit 1 (the file was copied).
6. `-m 999`: `install: invalid mode '999'`, exit 1. `-v`: `'a' -> 'h'`; with `-b`: `'a' -> 'h' (backup: 'h~')`.
7. `-s` without `strip` on PATH: `install: cannot run 'strip': No such file or directory` + `install: strip process terminated abnormally`, exit 1.
8. `-C` with equal files: nothing written, mtime unchanged.

When in doubt: `cargo xtask gnu-run install -- <args>`. The reference's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from the reference (`--record-from-gnu`), except for `skip_gnu` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `install-default-mode` | pitfall 1 | text |
| `install-mode` | `-m 640`, `-m u=rw,go=r` | text |
| `install-dirs` | pitfall 2 | text |
| `install-target` | `-t DIR` with several sources | text |
| `install-verbose-backup` | pitfall 6 | text |
| `install-compare` | pitfall 8 | text |
| `install-no-dir` | pitfall 3 | errors |
| `install-missing-dest` | pitfall 4 | errors |
| `install-owner-denied` | pitfall 5 | errors |
| `install-bad-mode` | pitfall 6 | errors |
| `install-no-strip` | pitfall 7 (PATH without strip) | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff install` runs the golden set.

Also run the ported upstream tests (`cargo xtask uutils-tests install`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `install` of one 256 MiB file; `install -D` of 1000 small files.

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
