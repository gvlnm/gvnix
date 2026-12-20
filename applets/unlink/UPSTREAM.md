# `unlink` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/unlink` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/unlink`, vendored 2026-12-05)

The whole upstream utility is `src/main.rs` (the `uucore::bin!` wrapper) and
`src/unlink.rs` (about 50 lines: `uumain` and `uu_app`). There is no `src/uu/unlink/src/`
subdirectory; the vendored tree holds `Cargo.toml`, `LICENSE`, `locales/` and `src/`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` (argument definition) | `src/unlink.rs` | adapted (08 §1.1 #3) | `src/args.rs::command()` starts from it: the one `FILE` operand and `infer_long_args(true)` are upstream's. Changed: `required(true).hide(true)` is dropped — gvnix reports the missing operand itself with GNU's wording (`missing operand` + the Try line, measured), and the operand must be listed for G11; clap's automatic `--help`/`--version` are disabled and redeclared as flags, because GNU has no `-h`/`-V` (empty optstring, measured) and clap's would add them. |
| `uumain()` | `src/unlink.rs` | fresh (08 §1.1 #4) | Its body is `matches.get_one::<OsString>(…).unwrap()` + `remove_file(path).map_err_context(…)`: it reads `std::fs` (banned by the card §1 and the lint), unwraps a count it never checks (GNU's `missing operand` / `extra operand` reports are the core's job here, and upstream's clap error text is not GNU's), and its error text is uucore's `translate!`, not GNU's `error (0, errno, "cannot unlink %s", quoteaf (…))`. `src/run.rs::run` is GNU's `unlink.c` instead — the same shape (one operand, one removal, one error) with the core's fs API and `ErrRecord`. |
| the removal itself | — | adapted through the core | `std::fs::remove_file(path)` → `ctx.fs().remove_file(path)` (the same call `rm` makes for an argument it removes). Both are `unlink(2)` on the path with the `Delete` policy check first; a symlink is removed as itself either way (pitfall 5). |

`src/upstream/` is therefore empty: there is no pure code to copy verbatim, and every
line of the 50-line utility touches I/O, `exit` or `std::fs`.

## Excluded upstream tests

None — all 7 tests of `vendor/uutils-coreutils/tests/by-util/test_unlink.rs` are ported
(see `tests/uutils.rs`). There is no `vendor/uutils-coreutils/tests/fixtures/unlink/`
directory upstream; the tests carry their fixtures inline (`at.touch`, `at.symlink_file`).

## Upstream bugs found

`test_unlink_multiple_files` pins uutils' own usage wording (`Usage`) rather than GNU's
diagnostic; a user comparing the two tools sees different text for the same mistake.
Worth reporting upstream (the fix belongs in the test and, if `uumain` is to match GNU,
in its operand handling — upstream never prints GNU's `missing operand`/`extra operand`
lines at all). The ported test asserts GNU's answer instead, marked `// gvnix:` in place:

| Upstream expectation | GNU 9.4 (what we do) |
|---|---|
| `stderr_contains("Usage")` — uutils' clap usage text | `extra operand ‘b’` + `Try 'unlink --help' for more information.`, exit 1, and neither file is removed (measured: `cargo xtask gnu-run unlink -- a b`) |