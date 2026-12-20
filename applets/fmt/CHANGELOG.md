# `fmt` changelog

## 0.1.0 — unreleased

- Initial implementation: paragraph reflow transcribed from GNU coreutils 9.4
  `src/fmt.c` (`[fresh]`; upstream uutils' Knuth–Plass engine is not reused — see
  UPSTREAM.md). Options `-c`, `-s`, `-t`, `-u`, `-p PREFIX`, `-w WIDTH`, `-g GOAL`, the
  obsolete `-WIDTH` (first option only), `--help`, `--version` and any number of FILE
  operands; width/goal values parsed as `xdectoint` does, with GNU's three message
  forms. Streaming, bounded memory (one chunk in, 8 KiB out, GNU's own `MAXWORDS`/
  `MAXCHARS` chunking), cancellation-aware at every write.
- Goldens recorded from GNU 9.4: 20 text, 9 errors, 15 edge, 12 pipeline, 8 structured
  cases; GNU differential 576/576 identical; 31 of 38 upstream uutils tests ported,
  7 excluded (options GNU 9.4 does not have).