# `numfmt` changelog

## 0.1.0 — unreleased

- First implementation (M5.8 batch 7). Converts numbers to and from
  human-readable form, matching GNU coreutils 9.4: `--to=none|si|iec|iec-i`,
  `--from=none|auto|si|iec|iec-i`, `--from-unit`, `--to-unit`, `--round=up|down|from-zero|towards-zero|nearest`,
  `--padding=N`/`-N`, `--suffix`, `--grouping`, `-d/--delimiter`, `--field`,
  `--header=N`, `--format=%[0][-][N][.][N]f`, `--invalid=abort|fail|warn|ignore`,
  `-z/--zero-terminated`, `--debug`, `--version`, `--help`, and NUMBER operands.
  Every error message, exit status and quote (`‘…’` in a UTF-8 locale) is the
  reference's, and the order in which two bad arguments are complained about is
  the reference's, because option values are read by replaying argv the way
  glibc's `getopt_long` does (`args::parse_replay`) — `--padding -8`,
  `--field -,3` and `--format --%f--` take the next argument verbatim, `-d=X`
  is refused as a two-character value, and `-0`/`-8765432` are `invalid option`
  errors, exactly as on the reference.
- The arithmetic is exact scaled decimal (`src/ld.rs`), not `f64`: each
  operation rounds once, ties to even, mirroring the x87 `FADD`/`FSUB`/`FMUL`/
  `FDIV` GNU's `long double` compiles to. A mid-development double-rounding
  bug in `div` (`1.555` → `1.556`) and uutils' `f64` loss on 19-digit inputs
  are both pinned by unit tests and goldens. `--to=si 999999999999999999`,
  `--from=none` round trips and the `--to-unit` division table behave as the
  reference does.
- The conversion loop follows `numfmt.c`: suffix joins the number before
  padding (`strncat` into `buf`), auto-padding width is computed from the
  input text, only a record that ended with its delimiter gets a terminator on
  output, input lines are C strings (truncated at the first NUL everywhere,
  operands included), the field scanner is GNU's `field_sep` (`isblank || '\n'`,
  `system.h:163`), and `--invalid=fail` keeps converting and exits 1 at the end.
- `--format` follows C `printf`: a `%0Wf` width counts the sign and pads after
  it (`%018.2f -9869647` → `-00000009869647.00`), a width that overflows
  `long` is `invalid format … (width overflow)`, a precision past 16 fails the
  record (`failed to prepare value '…' for printing`), and `--format='%d'` and
  friends are refused with the reference's grammar line.
- Memory is bounded by the record, not the input or the arguments
  (`bounded_memory: true`): `--padding` fill is streamed in 64 KiB chunks, the
  record reader rescans only bytes appended since its last search (a 64 MiB
  line reads in linear time), and no allocation is sized by an option value
  beyond the record itself.
- Plan: text → `gvnix.text@1`, `opaque`; one `numfmt.convert` action (Read) per
  the spec card §4/§5.
- Tests: 76 unit tests; 150 of the 192 upstream tests ported under their
  upstream names (`tests/uutils.rs`) with the GNU 9.4 expectation asserted
  wherever uutils' own expectation encodes uutils' behaviour, and 42 excluded
  with the measurement that excludes them (`UPSTREAM.md`); golden suites of 67
  text, 44 error, 295 edge, 3 pipeline and 3 structured cases, every GNU-
  observable expectation recorded from the pinned 9.4 container with
  `golden --record-from-gnu`; an 800-case differential matrix
  (`tests/gnu-diff.yaml`, 0 different); four §10 benchmark rows
  (`benches/bench.yaml`) against the reference; and two fuzz targets.
- Docs: `USAGE.md` shows the command as GNU's and in a pipeline; `NOTES.md`
  records the design decisions; every upstream deviation is measured in
  `UPSTREAM.md`.
