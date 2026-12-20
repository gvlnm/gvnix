# `pmap` changelog

## 0.1.0 — unreleased

- Initial implementation.
- Review round 1 (Claude, 2026-12-09): procps's operand grammar (`strtoul` base 0, the
  `/proc/` prefix, the bound, the usage text), the exit status as the OR of 1 and 42,
  the `{tgid}:   {escaped cmdline}` header, `-X`/`-XX` widths and the empty smaps, `-d`
  reading before its header, `-A`'s `strtoul(…, 16)` semantics, the `-r` warning, the
  usage text after an option error, and the reference's option checks before the rc
  refusal (details: NOTES.md, GATES.md).
- Review round 2 (Claude, 2026-12-09): the `-X`/`-XX` column widths corrected to procps's
  `integer_width` (one digit for zero, not two) and pinned to bytes captured from
  `/usr/bin/pmap` itself (fixture `proc-live`); non-UTF-8 command-line arguments stay in
  the header line with one `?` per invalid byte; `-h`/`--help` print procps's usage text
  on stdout with exit 0 (details: NOTES.md, PR.md).
