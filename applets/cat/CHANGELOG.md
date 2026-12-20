# `cat` changelog

## 0.1.1 — unreleased

- `-V` is an invalid option, as in GNU cat (clap's default version flag had added it); the
  `--version` text is the core's (api-0.137, 08 §2).

## 0.1.0 — unreleased

- Initial implementation: every GNU option (`-AbeEnstTuv`, long forms), operands with `-`
  repeated, line numbers and squeezing across files, `-E` showing CR LF as `^M$`, GNU error
  messages and exit codes, "input file is output file", bytes fast path.
- Reference applet for the playbook (08); all 53 upstream uutils tests ported.
