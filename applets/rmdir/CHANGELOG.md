# `rmdir` changelog

## 0.1.2 — Windows (experimental)

- On Windows, `--ignore-fail-on-non-empty` works.
- No change on Linux and macOS.

## 0.1.1 — regression tests for the uutils CVEs

- docs/etc/cve1.md (Zellic): a symlink to a directory with a run of trailing slashes —
  the goldens `zellic-rmdir-symlink-target-kept` (`lnk/` on a non-empty target) and
  `zellic-rmdir-symlink-double-slash` (`lnk//`), GNU's message and status with the
  target's content pinned by `expect.files`, and
  `src/run.rs::a_symlink_to_a_directory_with_many_slashes` (`//`, `///`, `////`: the
  operand echoed as typed, link and target untouched).

No behaviour change: the row was probed GNU-identical on 0.1.0 (docs/etc/cve1.md);
this test makes it permanent.

## 0.1.0 — unreleased

- Initial implementation: `-p/--parents`, `-v/--verbose`,
  `--ignore-fail-on-non-empty` (spec card §2).
- One action, `rmdir.delete` (Delete), with every operand as a `Path` resource — and with
  `-p`, every parent as well — and the `parents` attribute (spec card §5). Each row has a
  G3 unit test (`src/actions.rs`) and the G8 golden cases `rmdir-actions-*`.
- One field, `path` (`coreutils.rmdir@1`), present with `-v` only; the text is GNU's
  `rmdir: removing directory, '…'` line, rendered from the row (04 §9). No pushdown is
  declared (card §4.3), so a query never widens the mask.
- The removal goes through `ctx.fs().remove_dir` (class Delete); the `-p` walk uses
  `Path::parent` on the operand's own text, never resolved, so a symlink is never followed
  (card §7 pitfall 8). `--ignore-fail-on-non-empty` forgives a non-empty directory and
  stops the `-p` walk there, as GNU does. Diagnostics follow GNU's `src/rmdir.c`; the
  argument table is uutils' `uu_app()` (see `UPSTREAM.md`).
- A `-p` parent's failure is worded `failed to remove directory '…'` while the operand's is
  `failed to remove '…'` — GNU's wording, not uutils' (which words both alike); see
  `NOTES.md`.
- Errors are `gvnix.err@1` records carrying `errno`/`code`, so `--err_…` can route them.
- Golden suites: 17 text, 16 errors, 15 structured, 10 pipeline and 5 edge cases, plus the
  generated edge rows; every expectation recorded from the reference except the gvnix-only
  ones. 17 upstream tests ported, none excluded.
- Known difference: none for the in-scope options (`NOTES.md`); `--help`/`--version` print
  gvnix's text.