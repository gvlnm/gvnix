# `groups` changelog

## 0.1.1 — unreleased

Polish from the G12 review of 0.1.0 (approved with notes):

- The group list and every look-up behind it run only when the settled output mask
  carries `groups` (docs/04 §2.2). `groups --select user` on a process with a nameless
  gid no longer prints `cannot find name for group ID …` and no longer exits 1: the
  settled mask is now the query's field list and no others (`src/plan.rs`,
  `schema::settled`), and `run` gates the list and the name look-ups on it. Each of the
  three fix points is pinned by `src/run.rs`'s `a_mask_without_groups_looks_nothing_up`
  (which fails without the fix) and by the `plan.rs`/`schema.rs` mask tests.
- `--help` no longer shows an `Arguments: [USERNAME]…` section: GNU's help has none
  (measured in the reference image); the usage line still names the operand, and the
  operand is `.hide(true)` as `hostid`, `nproc` and `uname` hide theirs.
- `AppletMeta.version` is `env!("CARGO_PKG_VERSION")` (the `applets/cut` line), so
  `gvnix groups --version` says 0.1.1.
- NOTES.md: the Windows line the spec card §6 asks for.

## 0.1.0 — unreleased

- Initial implementation.
