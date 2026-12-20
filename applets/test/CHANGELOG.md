# `test` changelog

## 0.1.0 — unreleased

- Initial implementation: the POSIX `test` expression grammar with GNU coreutils 9.4's
  extensions (`!`, `-a`, `-o`, `( … )`, `= == !=`, `-n -z`, `-eq -ne -lt -le -gt -ge`,
  `-l STRING` as an integer operand, all file tests, `-nt -ot -ef`), GNU's messages and
  exit codes (0/1/2), a lone `--help`/`--version` silent with exit 0 as GNU is (G11
  waived for `test`, NOTES.md), the action `test.read` (Read, Path of each file
  operand), and the `[ … ]` logic kept for the unregistered `[` applet.
- G12 review round 1 (Claude): GNU's `--help`/`--version` silence (S1); expressions
  nested more than 256 `(` levels deep answer exit 2 with one line instead of overloading
  the stack, and `Expr` drops iteratively (S2); `-t` for descriptors other than 0 and 1
  recorded as a limitation (S3); the GNU-derived parser moved to `src/parser.rs` under
  its GPL-3.0-or-later header (08 §2) with uutils' `Integer` kept under `src/upstream/`
  with its MIT header; syntax-error messages take the program name from `ParseCtx::prog`
  instead of a hard-coded `test:`; the non-UTF-8 operand message cases are back in
  `tests/g12_review.rs`.