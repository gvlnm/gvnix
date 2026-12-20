# `sleep` changelog

## 0.1.0 — unreleased

- First implementation (M2). Delays for the sum of its NUMBER[SUFFIX] operands, matching GNU
  coreutils 9.4 exactly: `s`/`m`/`h`/`d` suffixes (lower case only), fractions, `.5` and `5.`
  forms, decimal exponents (`1e-2`, `1E+2`), hexadecimal floats in the C99 form
  (`0x1.8p3` = 12), `inf`/`infinity` in any case as an endless interval, several operands
  summed with saturation, and leading C whitespace skipped (including the vertical tab).
  `nan`, negatives, uppercase suffixes, trailing whitespace and any other junk are rejected.
- Every argument error is GNU's text with GNU's exit code 1: `missing operand`, and one
  `invalid time interval ‘x’` line per bad operand, in operand order, with GNU's quoting
  (`‘\t0.1s \n ’`, `‘\377’`) — and, as in GNU, no delay happens at all.
- Options are only `--help` and `--version` (long-only, as GNU's; `-h`/`-V` are
  `invalid option`), declared in GNU's `long_options` order, with GNU's optstring behaviour:
  no `+`, so an option after an operand is still an option, and `--` ends option processing.
- The delay goes through `ctx.sleep` (spec card §7.1), so SIGINT stops it: `sleep 30` and
  `sleep inf` inside a pipeline both end within 1.5 s of the signal with 130.
- Reuses upstream uutils' `parse_time::from_str` — the same suffix table, saturation
  (`Duration::MAX`), sub-nanosecond floor (1 ns), and accept/reject set — with its numeric
  core rewritten in exact integer arithmetic because `bigdecimal`/`num-traits` are not allowed
  in an applet (04 §1, spec card §11). `command()` and `run()` start from upstream's
  `uu_app()`/`sleep()`. See UPSTREAM.md; the IEEE sign rule (a negative operand is valid
  exactly when its magnitude rounds to `0.0`, so `-1e-500` is accepted and `-3e-324` is not)
  is implemented exactly and pinned row by row.
- Actions: one action, `sleep.wait` (class `Read`, no resources — nothing is opened).
  Schema: `gvnix.text@1` with an **empty** present mask (spec card §4.1: no output); plan
  lowering `opaque`, no pushdown.
- Tests: 38 golden text cases, 23 errors cases, 15 pipeline cases (including three
  cancellation cases and an unread-upstream case), a 91-row GNU differential matrix
  (`operand: false`, one input: the arguments are the interface), the generated edge suite,
  and 600 s of fuzzing on two targets. 23 of the 25 upstream uutils tests are ported, five of
  them from `#[rstest]` tables; the two `kill_with_custom_signal` ones are excluded because
  naming `nix::sys::signal::Signal` is not allowed in an applet crate (CONTRACT_REQUEST.md
  asks `gvnix-test` to re-export `nix`). G10 is waived by the spec card; the measured timings
  are in NOTES.md.
- Found while fuzzing: a written-out exponent (`5486048024e999…`) saturated the exponent
  counter and the tie-point comparison added it unsaturated (add-with-overflow panic). Fixed,
  with a regression test.
