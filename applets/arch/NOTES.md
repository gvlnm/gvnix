# `arch` notes

## Known differences from GNU

One, in the text gvnix prints for `--help`/`--version` — the usual house difference:

- **`--help`/`--version` print gvnix's text, not GNU's bytes** (`args::help_text()` renders
  `command()`, which carries GNU's usage line `arch [OPTION]...` and GNU's wording for both
  option rows; `version_text()` is an `arch (gvnix 0.1.1)` banner). This is the
  `uname`/`echo`/`sleep`/`dirname` precedent (uname NOTES.md, accepted in its review): G11
  asks for the in-scope options to be listed, not for GNU's package text, and naming gvnix in
  `--version` is what every other applet does. It is also why the gnu-diff matrix has no
  `--help`/`--version` row — comparing would compare gvnix's text with GNU's. Every argument
  vector that reaches `run()` without them prints exactly `uname -m`'s bytes (spec card §7
  pitfall 3: both read the machine from the one `ctx.uname()` call).

For everything else, what is observable was recorded from, or compared with, the pinned GNU
coreutils 9.4 in the reference container (`cargo xtask gnu-run arch -- …`, 2026-12-05):

- the 3 text goldens and 10 errors cases (`--record-from-gnu`): the plain call, `--`,
  ignored stdin, and the message text + exit code of every rejected argument (`x`, `-x`,
  `-h`, `-V`, `--definitely-invalid`, `--help=x`, `-- x`, `one two`, `-`, `a b`);
- a 12-row GNU differential matrix, all the usage paths: **12/12 identical** (stdout,
  normalized stderr, exit code). `operand: false` with one empty input, as the `uname`
  template's: `arch` reads no input and every operand is the same `extra operand` error;
- all 4 upstream uutils tests ported (`cargo xtask uutils-tests arch` → 4 ported,
  0 excluded, 0 unaccounted).

## Platform notes (spec card §6)

`arch` prints what the core's `ctx.uname()` gives for the machine field — the same value
`uname -m` reports — on every platform:

- **Linux:** `uname(2)`'s `machine`, NUL-terminated, never padded; `x86_64` on this pilot.
- **macOS/BSD:** `uname(2)`'s `machine` as the core hands it over. Where a platform's
  `struct utsname` space-pads its fields (Darwin does), the padding comes through — and GNU
  `arch` on that platform, which prints the same field, pads too, so byte-identity with
  `uname -m` (the card's rule) is what a faithful port keeps. The upstream `trim_ascii()`
  would break that identity, so it is dropped (UPSTREAM.md).
- **Windows:** there is no `uname(2)`; the core's `Sys::uname` synthesises the five fields
  (its `machine` names the Windows architecture). `arch` prints whatever the core gives,
  like the `uname` template does — this applet has no platform code of its own
  (`src/platform/` is the mandatory empty five files).

## Open questions for review

None.