# `rmdir` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/rmdir` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/rmdir`, vendored 2026-12-05). Reference: GNU
coreutils 9.4 (`gvnix-gnu-ref`, and the unpacked `coreutils-9.4.tar.xz` sources —
`src/rmdir.c`).

Commands used: `cargo xtask upstream rmdir --tests`, `cargo xtask uutils-tests rmdir`
(17 ported, 0 excluded), `cargo xtask gnu-diff rmdir` (30 rows, all identical),
`cargo xtask gnu-run rmdir -- …`, and `cargo xtask golden rmdir --record-from-gnu <id>`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Opts` (`ignore`, `parents`, `verbose`) | `src/uu/rmdir/src/rmdir.rs` | **verbatim** | The same three flags, read the same way in `parse()`. |
| `uu_app()` → `args::command()` | `src/uu/rmdir/src/rmdir.rs` (`uu_app`) | **reused with the I/O adapted** (08 §1.1 approach 3) | Kept: the option ids and short/long spellings (`-p/--parents`, `-v/--verbose`, `--ignore-fail-on-non-empty`), the `dirs` positional with `num_args(1..)` + `ArgAction::Append`, `infer_long_args(true)`. Changed: GNU's English help text instead of `translate!` (no uucore), `disable_help_flag`/`disable_version_flag` + `--help`/`--version` as `ArgAction::Help/Version` (GNU's optstring is `"pv"`, so `-h`/`-V` are invalid options — measured), `args_override_self(true)` (harmless for set-only flags), and **no `.required(true)` on the operands** — see "Upstream bugs found". |
| `uumain` (the option part) → `args::parse()` | `src/uu/rmdir/src/rmdir.rs` (`uumain`) | **adapted** | Same flags; GNU's `missing operand` + `Try 'rmdir --help'…` (`src/rmdir.c`) produced here as a `UsageError`, not clap's required-argument error. |
| `remove` / `remove_single` (`src/run.rs`) | `remove`, `remove_single` | **reused with the I/O adapted** | Kept the order — announce (`-v`), then remove the operand, then each `Path::parent` while `-p` — and the rule that the walk stops at the first unremovable directory. Changed: the removal is `ctx.fs().remove_dir` (class Delete), never `std::fs::remove_dir` (04 §7), and each parent is the operand's own text, never resolved, so a symlink is not followed (card §7 pitfall 8). |
| the "Symbolic link not followed" branch | `uumain`'s `#[cfg(unix)]` block | **adapted** | Same rule — an `ENOTDIR` on a name with a trailing separator that is a symlink to a directory (or dangles) is reported `Symbolic link not followed`, and the target is never removed. Reached through `ctx.fs().metadata`/`symlink_metadata` instead of `std::fs`, and the trailing separators are stripped by `run::strip_trailing_seps`. |
| `dir_not_empty`, `NOT_EMPTY_CODES`, `PERHAPS_EMPTY_CODES` | `src/uu/rmdir/src/rmdir.rs` | **verbatim** | The same errno sets (`ENOTEMPTY`/`EEXIST`; `EACCES`/`EBUSY`/`EPERM`/`EROFS` probed with a `read_dir`), so `--ignore-fail-on-non-empty` forgives exactly what GNU forgives. |
| verbose line (`text::RmdirText`) | `remove_single`'s `println!(… rmdir-verbose-removing-directory …)` | **adapted** | Same text and `quoteaf` quoting; written as a row rendered by the `TextFormatter` (04 §9), not `println!`, and emitted *before* the removal, as upstream does. |
| error records (`Remover::report`) | `show_error!(… rmdir-error-failed-to-remove …)` | **adapted** | GNU's wording and quoting, and — unlike upstream — the parent's failure worded `failed to remove directory '…'` (see "Upstream bugs found"); the record carries `errno`/`code` (04 §8) so `--err_…` can route it. |
| `strip_trailing_slashes_from_path` (`src/run.rs`) | same name | **adapted** | Strips trailing separators from the operand's bytes before the symlink check, so `symlink_metadata` does not follow the link. |
| `Error { error, path }` | `struct Error` | **adapted** | Carried as the `(io::Error, Path, is_operand)` the report step needs, then an `gvnix.err@1` record. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| _(none)_ | All 17 upstream `tests/by-util/test_rmdir.rs` tests are ported; `cargo xtask uutils-tests rmdir` reports 17 ported, 0 excluded, 0 unaccounted. |

## Upstream bugs found

1. **`.required(true)` on the operands (`uu_app`).** Upstream declares the `dirs`
   positional required, so `rmdir` with no operand answers clap's
   `error: the following required arguments were not provided:`. The reference answers
   `rmdir: missing operand` + `Try 'rmdir --help' for more information.` with exit 1
   (measured: `cargo xtask gnu-run rmdir`), which is also what GNU's source does. Ported
   as `tests/uutils.rs::test_no_arg` with the reference's expectation and the `// gvnix:`
   marker.
2. **The `-p` parent's error verb.** Upstream calls the same `remove_single` for the
   operand and for every parent, so a parent's failure is worded
   `rmdir: failed to remove 'a/b': Directory not empty`. GNU words the operand
   `failed to remove '…'` but a parent reached with `-p` `failed to remove directory '…'`
   (measured: `rmdir -p a/b/c` with `a/b` non-empty). `src/run.rs::report` chooses the verb
   from whether the path is the operand; the ported `test_verbose_nested_failure` carries
   the reference's bytes with a `// gvnix:` marker.