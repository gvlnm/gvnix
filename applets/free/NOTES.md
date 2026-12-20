# `free` notes

## Known differences from GNU

One: `-c ''` (and any unparseable value whose parser leaves errno at 0) — procps's
`strtol_or_err` appends a stale `strerror(errno)` when errno happens to be set by an
earlier call, so the same `-c ''` prints different tails depending on what ran before
(review round 1 #9: the reviewer's container appends stale errno text; this host prints
`free: failed to parse count argument: ''` with none). gvnix prints the message without
any errno tail, always; the stale text is not reproducible behaviour and is deliberately
not copied.

None: the output, the option grammar and every message are procps-ng 4.0.4's, which is
what the reference container pins and what the goldens and the differentials were built
against (`cargo xtask gnu-diff free`: 26 identical; `cargo xtask procdiff free`: 0
different, the two version cases comparing status and stderr).

One place the *spec card* and the reference disagree, and the reference won (card §7:
"the reference output wins"): the card's §3 says `used = total − free − buffers − cache`
(the procps 3.x formula), but 4.0.4's `library/meminfo.c:697-705` computes
`used = MemTotal − MemAvailable` (the unsigned difference reinterpreted as a `signed
long`; when it is negative — MemAvailable 0 or greater than MemTotal, or a wrapped huge
difference — it falls back to `MemTotal − MemFree`, still signed, cast back to unsigned
when printed). Measured with `--bytes` against the pinned `free`: `used` is
`total − available` exactly. The implementation follows `meminfo.c`; the card's line is
stale for 4.x. Review round 2 #4 added the arithmetic around it: the fields stay in kB
through the derivation and each printed value is multiplied by 1024 (`free.c:117`), the
multiply wrapping like C's — so a 2^54 kB MemTotal prints `0`, `used` `1` and
`available` `-1` as the reference does, not the parse-scaled `-9007199254740992` the
round-1 port printed.

## Deliberate deviations (approved by Claude)

- `-V`/`--version` print the core's version text (owner 2026-12-08, option A; 08 §2,
  api-0.137): `free from gvnix (procps-ng compatible) 4.0.4` — the procps-ng version it
  was tested against — and the licence block; procps prints `free from procps-ng 4.0.4`.
  gvnix's own version is `free --gvnix-version`.

- `--help` prints procps's own usage block (the 1155-byte `usage()` text, verified byte
  for byte against `free.c`'s) rather than a clap help; `--help`/`-V` exit 0, every
  option error prints the block to stderr after the message and exits 1, and no error
  ever carries the "Try 'free --help'…" line — procps does not print one.
- The option walk is hand-written (`src/args.rs`) rather than clap's: `getopt_long`
  reports in command-line order, keeps options after operands (glibc's permutation),
  refuses two unit options and stops at the first error — none of which clap models, and
  `free -V extra` must succeed. `ps` does the same.

## Open questions for review

None.