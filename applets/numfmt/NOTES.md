# `numfmt` notes

## Known differences from GNU

- `--grouping` is not locale-aware: GNU reads the `LC_NUMERIC` thousands separator
  (`LC_ALL=en_US.UTF-8 numfmt --grouping 1234567.891` prints `1,234,567.891`,
  measured against the reference container); the port never groups, as GNU does in
  the C, POSIX and C.UTF-8 locales, which have no thousands separator (gvnix's
  locales are those). The golden and gnu-diff cases therefore run under the
  C/POSIX locale only.

## Design

- **Exact arithmetic.** GNU computes in a `long double` (x87 80-bit on x86-64).
  `src/ld.rs` is a binary x87 emulation: one 64-bit significand and a
  power-of-two exponent (`Ld`), whose `add`/`sub`/`mul`/`div` round once per
  operation, ties to even — the same rounding the x87 instructions do — so
  17–19 significant-digit inputs behave exactly like GNU's and uutils' `f64`
  (which corrupts them) is not used.
- **Option parsing replays argv.** `src/args.rs::parse_replay` walks the raw
  argv the way glibc's `getopt_long` does (permuting, `-d=X` refusing a
  two-character value, `--field -,3` taking the next argument verbatim) so the
  order of validation, the `‘…’` quoting and the wording of every message are
  the reference's. clap's `Command` exists only for `--help`/`--version` text
  and the option table; its matches are never read (the applet declares
  `allow_hyphen_values` on the value options because the replay, not clap,
  decides what a value is).
- **Input lines are C strings.** Every record is truncated at its first NUL
  byte before parsing, matching `numfmt.c`'s `char *` handling.
- **The delimiter never scales memory.** `--padding` fill is streamed in 64 KiB
  chunks, and the record reader only rescans bytes appended since its last
  search, so a 64 MiB line or a million-wide padding costs O(input), not
  O(argument) (`bounded_memory: true` on the card).
- **`--format` follows C `printf` widths.** A `%0Wf` width counts the sign and
  pads after it; a 20-digit width overflows `long` and is refused
  (`invalid format … (width overflow)`); a precision past 16 fails the record
  (`failed to prepare value … for printing`), as GNU 9.4 does.

## Deliberate deviations (approved by Claude)

None.

## Open questions for review

None.
