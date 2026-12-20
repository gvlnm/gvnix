# `rmdir` notes

Reference: GNU coreutils 9.4 in `gvnix-gnu-ref`, and the unpacked `coreutils-9.4.tar.xz`
sources (`src/rmdir.c`). Everything not cited is **measured** with
`cargo xtask gnu-run rmdir -- …` or `cargo xtask golden rmdir --record-from-gnu <id>`.

## Known differences from GNU

None for the in-scope options (`-p`, `-v`, `--ignore-fail-on-non-empty`):

- `cargo xtask gnu-diff rmdir`: 30 argument vectors, 30 identical (stdout, normalized
  stderr, exit code). The matrix names real directories, a non-empty directory, a file and
  a symlink through a `files:` fixture, so the success paths, the error paths and the `-v`
  lines are all compared against the reference.
- `cargo xtask golden rmdir --suite text` / `--suite errors`: every expectation recorded
  from the reference (17 + 16 cases, including G4's `--rows path` pass).
- `cargo xtask uutils-tests rmdir`: 17 ported upstream tests pass, none unaccounted.

The one place GNU and uutils disagree — the verb of a `-p` parent's error (below) — we
follow GNU, not uutils.

## Deliberate deviations (approved by Claude)

1. **`--help` / `--version` print gvnix's text.** The option list is clap's rendering of
   GNU's table, in GNU's `long_options` order, so the ambiguity messages match
   (`--v` / `--ve` → "possibilities: '--verbose' '--version'", a gnu-diff row). The
   behaviour matches: both end option processing and exit 0. GNU's optstring for `rmdir` is
   `"pv"`, so `-h` and `-V` are invalid options for both (measured); the golden `errors`
   suite pins `rmdir-err-usage-h-short`.
2. **A `-p` parent's failure is worded `failed to remove directory '…'`, the operand's
   `failed to remove '…'`.** GNU does this (measured: `rmdir -p a/b/c` with `a/b`
   non-empty says `failed to remove directory 'a/b'`, while `rmdir a/b` says
   `failed to remove 'a/b'`); uutils calls the same `remove_single` for the operand and
   every parent and so words them alike. The ported `test_verbose_nested_failure` carries
   the reference's bytes with a `// gvnix:` marker, and `src/run.rs::report` chooses the
   verb from whether the path is the operand.
3. **`--ignore-fail-on-non-empty` stops the `-p` walk at the forgiven directory.** A
   non-empty parent that is forgiven is not followed by its own parents (measured: GNU
   prints nothing and exits 0, and the grandparent is left). uutils reaches the same result
   because the forgiven error is returned from `remove` and skipped in `uumain`, after the
   walk has already stopped at it.

## Open questions for review

None.