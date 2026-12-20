# `mknod` notes

## Known differences from GNU

None measured: every row of `tests/gnu-diff.yaml` is identical, including
`c 4294967295 4294967295` — review round 1 (job 223) added the `device == NODEV`
check `src/mknod.c` makes, so the pair at the 32-bit bound is now refused with
GNU's `invalid device 4294967295 4294967295` before the syscall, as the
reference's GNU 9.4 refuses it.

## Deliberate deviations (approved by Claude)

- `mknod --help` and `--version` print gvnix's text, not GNU's bytes, so they are
  not rows of `tests/gnu-diff.yaml` (as in `applets/ln`, `applets/hostid`,
  `applets/basename`): `help_text()` renders `command()`, whose usage lines,
  option rows and help strings are GNU's (`src/mknod.c`), with the options
  declared in GNU's order and no `Arguments:` section because the operands are
  hidden — GNU's help has none either. `version_text()` is the house
  `mknod (gvnix 0.1.0)` banner. Recognition is GNU's where glibc's option loop
  handles them (before the `-m` check, before the `-Z`/`--context` refusal,
  before the operands — measured: `mknod -m bogus --help`, `mknod -Z --help`
  and `mknod -Z --version` print the text, exit 0), stdout only, exit 0 (unit
  `version_is_the_house_banner`). One point is not GNU's measured behaviour of
  ours to reinvent: with both flags, GNU prints whichever the command line
  gives first (`mknod --version --help` prints the version); we do the same
  (`display_in_order`, as `applets/link`), unit
  `the_first_of_help_and_version_wins`. `--help` starts with GNU's `Usage:`
  line (unit `help_starts_with_the_usage_line`); what follows it is gvnix's.

## Open questions for review

- Bench row `mknod-1000-runs`: card §10 asks for "1000 runs of `mknod NAME p`"; the
  bench harness fixes hyperfine at 3 warm-up + 10 timed runs per row and has no
  run-count field, so the row is one `mknod NAME p` invocation with `writable: true`
  (a fresh copy restored before every timed run — every run creates the FIFO anew).
  `benches/bench.yaml` records the mapping.