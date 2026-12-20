# `pathchk` notes

Reference: GNU coreutils 9.4 in the reference image (`gvnix-gnu-ref`), and the vendored
uutils sources where cited. Everything not cited is **measured** with
`cargo xtask gnu-run pathchk -- …` or `cargo xtask golden pathchk --record-from-gnu <id>`.

## Known differences from GNU

None for the in-scope surface (`NAME…`, `-p`, `-P`, `--portability`, `--help`,
`--version`).

Everything else matches:

- `cargo xtask gnu-diff pathchk`: every row of `tests/gnu-diff.yaml` identical (stdout,
  normalized stderr, exit code) — 22 rows, 0 different, including the empty name in all
  three modes, the portability messages with GNU's `‘‘`/`''` quoting, `ENOTDIR` with the
  name quoted GNU's `quotef` (bare when the name needs no quoting, quoted with a space
  or a single quote), the option-after-operand row and the unknown-option rows.
- `cargo xtask golden pathchk --suite all`: every expectation recorded from the reference
  (`--record-from-gnu`); the `skip_gnu` cases (structured) are written from the spec card
  and checked by the gates. The control-byte and quote quoting of names (`pathchk-edge-*`)
  are recorded from GNU too.
- `cargo xtask uutils-tests pathchk`: the 9 ported upstream tests pass; all nine upstream
  tests are ported, none excluded (UPSTREAM.md), plus two gvnix tests of our own
  (`gvnix_quotef_names_the_error`, `gvnix_invalid_byte_is_quoted_as_gnu_quotes_it`).
- `cargo xtask bench pathchk`: both rows of card §10 within the thresholds (after the
  start-up deduction: x0.42 and x1.05 of GNU's wall, RSS within 2x + 8 MiB).

## Deliberate deviations

1. **`--version` prints gvnix's text** (`pathchk (gvnix 0.1.0)`), not GNU's
   (`pathchk (GNU coreutils) 9.4`): the `b2sum`/`basename`/`date` convention — gvnix does
   not impersonate the GNU package. `--help` is GNU's bytes **verbatim** (measured,
   pinned by `src/args.rs`), so neither flag is a gnu-diff row; their exit code and the
   fact that they end option processing are pinned by the errors suite and the args tests.
2. **No `-h` and no `-V`.** GNU has neither (measured: both are `invalid option -- 'h'`
   / `'V'`, exit 1), and neither do we — the option table is GNU's (optstring `pP`,
   api-0.4).
3. **The `statfs` name limits are cached per run.** GNU asks the file system once per
   limit and keeps the answer; our first version did one `statfs` per name and was x2.13
   of GNU's run on the bench row (card §10, `pathchk` of 1000 names). `FsLimits` caches
   the answer per directory above the operands — the same assumption GNU makes (the
   limits cannot change meaningfully within one run), bounded by the distinct directories
   among the operands, so memory stays with the data (card: `bounded_memory`).

## Open questions for review

1. **Non-UTF-8 operands are not reachable through `xtask`.** `cargo xtask gnu-run`
   carries arguments as UTF-8 strings, so the invalid-UTF-8 name
   (`std::ffi::OsString::from_vec(vec![0xFF, 0xFE])`) is covered by the ported upstream
   test `test_pathchk_non_utf8_paths` (it passes: the bytes go through `lstat`, fail with
   ENOENT, and the name is silent) and by `src/upstream/pathchk.rs` operating on
   `as_encoded_bytes()` throughout. An invalid byte inside a `-p` name is quoted GNU's
   way — the single byte as `\377`, not a replacement character — pinned by the unit
   test in `src/upstream/pathchk.rs` and by the `OsString` test
   `gvnix_invalid_byte_is_quoted_as_gnu_quotes_it`; GNU's own behaviour there
   (`‘\377’`, owner-measured, job 222) cannot be re-measured through `xtask`, which
   refuses non-UTF-8 arguments. The shell-escape quoting is pinned for the UTF-8 shapes
   (`a b`, tab, `'`).
2. **The component limit message quotes with GNU's `quote()` (`‘‘`), the name messages
   with `quoteaf` (`''`).** Both are measured (spec card §7), but the two quoting styles
   side by side in one message pair (`limit 255 exceeded … file name '…'` vs
   `limit 14 exceeded … component ‘…’`) is GNU's own asymmetry, kept deliberately.
3. **A file-system component check is skipped where no directory above can be asked.**
   Without `-p` (`-p` never touches the file system: its component limit is the POSIX
   14), a name that does not exist is component-checked against the `statfs` `name_max`
   of the deepest existing directory above it; when no directory above can be asked
   (`deepest_dir_name_max` returns `None` — an unsupported platform with no `statfs`),
   the check is skipped rather than guessed at. On Linux the working directory is always
   askable, so this only matters on a platform with no `statfs`.