# `hostid` notes

## Known differences from GNU

None for in-scope behaviour. Every case in the errors suite (22), the structured suite (11),
the pipeline suite (11), the edge suite (52) and the GNU differential matrix (22 argument
cases) matches the pinned GNU coreutils 9.4 in the reference container: the exact bytes of
every usage error, including glibc's `invalid option -- 'x'`, the `‘…’` quoting of
`extra operand ‘…’`, `unrecognized option`, the "Try `hostid --help' for more information."
line and exit 1; the eight-lowercase-hex-digit output; and the option loop's order (a bad
option is reported before `--help` answers, `--help` before an operand is named, `--` ends
options). What the suites cannot compare on a shared runner — the identifier itself, which
belongs to the machine each side runs on — is pinned with `GVNIX_TEST_HOSTID` and tagged
`[hook]` in the text suite, and compared for real by the G5 differential, which runs both
tools in the same container (spec card §7 pitfall 3).

## Deliberate deviations (approved by Claude)

- `hostid --help` and `hostid --version` print gvnix's text, not GNU's bytes: `help_text()`
  renders `command()` (GNU's summary line "Print the numeric identifier (in hexadecimal) for
  the current host.", its `Usage: hostid [OPTION]` without the `...`, its two option rows in
  GNU's order, no `Arguments:` section because the operand is hidden, exactly as GNU's help
  has none), and `version_text()` is a `hostid (gvnix 0.1.0)` banner in the `nproc`/`echo`/
  `dirname` shape. G11 asks for the in-scope options to be listed, not GNU's wording, so the
  two rows whose *bytes* are the help/version text are kept out of the G5 matrix; their
  **recognition** is GNU's exactly. Measured and pinned: `--help`/`--version` are handled
  inside the option loop and end option processing there, so `hostid --help --definitely-
  invalid` and `hostid x --help` print the help and exit 0 while `hostid --definitely-
  invalid --help` is an error (`errors.yaml: hostid-help-*`, `hostid-version-*`; the help
  cases' `stdout:` is dropped for the reason above).
- GNU 9.4's `hostid` recognises **no short option at all** — measured: `-x`, `-h` and `-V`
  are each `invalid option -- '…'`, exit 1 — so `--help` and `--version` are long-only. That
  is implemented and recorded (`errors.yaml: hostid-err-no-short-help`, `-version`; the
  `gnu-diff.yaml` rows `["-h"]`, `["-V"]`, `["-a", "1"]`).
- The text suite's cases are hand-written from the hook, not recorded from GNU: the identifier
  belongs to the machine each side runs on, and the runner rejects `skip_gnu` in the `text`
  suite of an applet with a GNU tool (xtask/src/golden.rs, as for `nproc`). Each pins
  `GVNIX_TEST_HOSTID` and asserts the bytes the hook's value produces; the suite spans every
  shape GNU prints (all digits, high bit, full width, one digit, leading zeros). The real
  `gethostid` — the part the hook replaces — is what the G5 matrix compares, in the shared
  reference container.
- `hostid` is not a `VERBATIM_ARGS` applet, so the gvnix options (04 §8) are recognised
  anywhere in its arguments: `hostid --emit jsonl`. A consequence, shared with every
  non-verbatim applet and harmless here because `hostid` takes no operands: an argument that
  happens to spell a reserved option belongs to the core, not to `hostid`'s own "extra
  operand" check.
- Inside a gvnix pipeline a downstream stage that stops reading is not an error: `hostid`
  stops and succeeds (02 §8, `pipeline.yaml: hostid-early-close`). Standalone, a stdout whose
  reader went away gives 141, as SIGPIPE does for GNU `hostid`.
- Windows: the applet compiles for the Windows targets (G1, `x86_64-pc-windows-msvc` and
  `-gnu` in the gate run), and nothing in `src/` is platform-specific — the identifier comes
  from `RunCtx::host_id()`, whose `#[cfg]` code is the core's. No Windows behaviour is
  claimed or tested; there is no Windows runner (spec card §12, future track F7).

## What the differential can and cannot compare

GNU 9.4 has no hook: `GVNIX_TEST_HOSTID` is gvnix-only. But G5's differential runs **both**
tools inside the same reference container, so the bare row `[]` compares the real
`gethostid` byte for byte (measured: both sides print `00000000` there — the container has no
`/etc/hostid` and its host name resolves to nothing; on a machine with an address it is the
same number on both sides). That is why the matrix has no `envs:` block: pinning the value
from one side only (GNU ignores the hook) would make the two sides differ, and pinning it on
both is not possible. The golden `text` suite therefore carries the hook-pinned shapes, and
the matrix carries the real number's agreement.

## Timing (spec card §10: G10 applies, one benchmark row)

`hostid-1` (no arguments) is the whole of `hostid`'s work — one number to stdout — so its
wall time is process startup on both sides; the ratio CI reports for it is startup noise. The
deep stage's numbers are the record (spec card §10 asks for the row, and `benches/bench.yaml`
carries it with the default thresholds: wall ≤ 1.5× GNU, RSS ≤ 2× GNU + 8 MiB).

## Open questions for review

1. **The spec card §7 pitfall 3 says "hooked values are `skip_gnu`", but the golden runner
   rejects `skip_gnu` in the `text` suite** of an applet with a GNU tool
   (xtask/src/golden.rs; the same wall stopped `nproc`, whose NOTES.md documents the
   workaround). The text cases are hand-written from the hook and tagged `[hook]` instead —
   the same treatment `nproc`'s 18 hook cases got, and they passed every gate. If the card
   means the hook cases should carry `skip_gnu`, the runner rule (not this applet) is what
   would have to change; nothing is unimplemented either way.
