# `tee` changelog

## 0.1.0 — unreleased

- Initial implementation for the in-scope surface of the spec card (`FILE…`, `-a`, `-i`,
  `-p`, `--output-error[=MODE]`): the stage's input is copied to its output and to every
  FILE operand, which are opened first, created when missing, truncated or appended.
- Option definition adapted from uutils `cli.rs` (`args::command()`), with GNU's long-option
  order and messages; `-h`/`-V` are refused as GNU's `"aip"` optstring refuses them, so
  `--help`/`--version` are long-only. `--help` prints in GNU's layout — usage line, summary,
  options, MODE block — as every other applet's does.
- `--output-error` MODE matching follows gnulib `argmatch` (exact match, otherwise an
  unambiguous prefix; the four-line "invalid/ambiguous argument" message), and `-p` shares
  one variable with `--output-error`, so the last of them in the argument vector wins
  (upstream reads two separate values — `UPSTREAM.md`, bug 1).
- The four MODEs (`warn`, `warn-nopipe`, `exit`, `exit-nopipe`) decide *report* and *stop*
  separately, as `fail_output` does; an output that fails is dropped, the rest of the copy
  goes on, the status is 1 unless every output succeeded.
- Open failures are always diagnosed but only end the run in the `exit` MODES; the default
  MODE ends the run of a broken pipe with status 141 and no message, like `SIGPIPE`
  (`write_answer`'s default row, pinned against a FIFO operand whose reader closes).
- A failed write to the stage's own output is answered where it happens, with
  `Output::take_error()` (api-0.16): GNU writes `descriptors[0]` first and the `exit` MODES
  leave the run there, so a FILE after stdout never sees that buffer.
- Reads are bounded to the reference's `BUFSIZ` (8 KiB) so that how much each output has
  received when another one fails matches GNU; stdout is flushed after every buffer.
- Goldens: text 15, errors 19, pipeline 13, edge 3 written by hand plus the `xtask`-generated
  shapes, structured 8 (2 pass — the `describe` declaration and a producer feeding `tee`; the
  other 6 skip until the core has `sql`/`route`/`emit`, which
  `docs/03-core-services-qwen.md` reserves for M3). Every recorded expectation of a GNU
  behaviour comes from GNU coreutils 9.4. `cargo xtask gnu-diff tee`: 736 cases, 0 different;
  `cargo xtask golden tee --suite edge`: 69/69.
- Upstream: 33 of 35 `test_tee.rs` tests ported, 2 excluded with reasons, 4 gvnix tests added;
  four ported tests carry the reference's assertion where upstream's differs.
- Benchmarks: `tee-card` is the spec card's row as written (`cat {corpus:random-1mib}
x100 | tee out1 out2` fed through the bench `stdin:` key, api-0.16), plus two rows over the
  operand path (13 and 300 FILE sinks).
