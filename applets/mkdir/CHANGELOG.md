# `mkdir` changelog

## 0.1.0 — unreleased

- Initial implementation: `-p/--parents`, `-m/--mode`, `-v/--verbose`; `-Z` and
  `--context` refused (spec card §3).
- One action, `mkdir.create` (Write), with every operand as a `Path` resource and the
  `parents`/`mode` attributes (spec card §5).
- One field, `path` (`coreutils.mkdir@1`), present with `-v` only; the text is GNU's
  `mkdir: created directory '…'` line, rendered from the row (04 §9).
- The path walk, the mode rules and the diagnostics follow GNU's `src/mkdir.c`,
  `lib/mkdir-p.c`, `lib/mkancesdirs.c` and `lib/dirchownmod.c`; the argument table is
  uutils' `uu_app()` (see `UPSTREAM.md`).
- `-m` is GNU's algorithm, not an approximation of it: `leaf_mode` keeps `mode`, gnulib's
  `mode_bits` (the core's `gnu::parse_gnu_mode_bits`, api-0.48) and `keep_special`, and
  `final_mode` is `mkdir-p.c:134-138` plus `dirchownmod.c:115-118`, working from the mode
  `stat` reports for the new directory. Review round 1 found 104 of 1200 `-m` cases wrong
  (`g-s`, `u-s`, `-s`, `a-st`, `g-s,+t`, `g+s` under a setgid parent); the differential is
  now 0 differences. The same round added the errno to the `cannot stat …` and `cannot
  change permissions of …` messages.
- Errors are `gvnix.err@1` records carrying `errno`/`code`, so `--err_…` can route them.
- Golden suites: 25 text, 39 errors, 15 structured, 10 pipeline and 6 edge cases, plus
  the generated edge rows; every expectation recorded from the reference except the
  gvnix-only ones. 44 upstream tests ported, 6 excluded with reasons.
- Known difference: `mkdir -p` of a path longer than `PATH_MAX` (NOTES.md); the core has
  no directory-handle `mkdirat` yet (`CONTRACT_REQUEST.md`).
