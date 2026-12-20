# `stty` notes

## Known differences from GNU

None on Linux. (`cdtrdsr` and `TIOCEXT` do not exist there — glibc defines neither — so
GNU 9.4 refuses `stty cdtrdsr` exactly as gvnix does, and sets `extproc` through `c_lflag`
through `tcsetattr` exactly as gvnix does; measured, `extproc`/`-extproc` are procdiff
cases.)

## Deliberate deviations (approved by Claude)

- **Card §3's refusals.** GNU accepts what gvnix 0.1 does not implement; gvnix refuses it
  with `stty: ‘ARG’: … is not supported in gvnix 0.1`, exit 1, nothing changed, instead of
  accepting it. One line per row of card §3:
  - setting a speed (`9600`, `ispeed N`, `ospeed N`, and any bare baud name):
    `stty: ‘ARG’: setting the line speed is not supported in gvnix 0.1`. Golden case
    `stty-speed-not-supported`.
  - `evenp`, `parity`, `oddp` (and `-…`), `pass8`, `litout` (and `-…`):
    `stty: ‘ARG’: this setting is not supported in gvnix 0.1`. Golden case
    `stty-parity-not-supported`.
  - `tabs`, `-tabs`, `decctlq`, `-decctlq`, `lcase`, `LCASE` (and `-…`), `crt`, `dec`:
    the same message. Golden case `stty-combo-not-supported`.
  These are the only words GNU accepts and gvnix 0.1 refuses; they are absent from
  tests/procdiff.yaml for the same reason (the two tools must never disagree there).
- **The device in `stty: …` messages is quoted GNU's `quotef` way** (the core's
  `quote_name(ShellEscape)`: bare when the name is safe, `'…'` when it is not) — not the
  locale's quotes, which are `quote()`'s and used for setting words. Measured against GNU
  9.4; identical output, noted here because the two quoting functions are easy to mix up.

## Open questions for review

None.

## Platform

- **Linux only in 0.1** (card §11). Elsewhere every core terminal call is `Unsupported`
  and stty reports `stty: 'standard input': <the error>`, exit 1; the golden and procdiff
  suites run on Linux only.