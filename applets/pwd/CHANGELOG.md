# `pwd` changelog

## 0.1.0 — unreleased

- Initial implementation (job 136 scaffolded; jobs 154 and 166 completed): `-L`/`--logical`,
  `-P`/`--physical` with GNU's last-option-wins (including clusters), the
  `POSIXLY_CORRECT` default, `$PWD` validity by `(st_dev, st_ino)` through
  `RunCtx::fs`, the ignored-operand warning, `--help`/`--version`, and the single
  `pwd.read` action on the current directory. Option words follow glibc's permutation
  (job 166): `pwd x -L` selects the logical mode, `pwd x -q` is GNU's usage error, and
  only `POSIXLY_CORRECT` makes an option word after an operand into an operand — the
  optstring is `LP`, not `+LP` (NOTES.md). GNU coreutils 9.4 compatible except the
  deleted-cwd case in NOTES.md (core-side).
- `USAGE.md` (G11) documents the tool: the two names, the fields, `--sql`, `--emit`,
  routing, pipelines, and `explain`/`actions`.
