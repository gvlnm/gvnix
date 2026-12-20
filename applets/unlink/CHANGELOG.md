# `unlink` changelog

## 0.1.1 — unreleased

- `--help` no longer shows an `Arguments:` section listing the hidden `FILE` operand
  (`[file]...  FILE` read as if several files were allowed); the operand is hidden in the
  clap command, as in `hostid`, so the help matches GNU 9.4's (which has no `Arguments:`
  section). No behaviour change beyond the help text.

## 0.1.0 — unreleased

- Initial implementation (spec card `docs/applets/unlink.md`, M5.8 batch 5): remove one
  `FILE` operand through the core (`ctx.fs().remove_file`, `ActionClass::Delete`), with
  GNU 9.4's diagnostics — `missing operand`, `extra operand ‘…’`,
  `cannot unlink ‘…’: <strerror>` — and `--help`/`--version` (gvnix's texts, NOTES.md 1).
  A symbolic link is removed as itself; a directory is EISDIR and never removed; no
  options beyond the two long ones, no recursion (GNU's optstring is empty: `-h`/`-V` are
  invalid options).