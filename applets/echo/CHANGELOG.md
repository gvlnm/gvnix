# `echo` changelog

## 0.1.0 — unreleased

- Initial implementation from uutils `src/uu/echo` @ `dc1efd89`: the option scan
  (`Options`, `is_flag`, `filter_flags`, the `POSIXLY_CORRECT` rules) is reused verbatim in
  `src/upstream/echo.rs`; `run()` follows upstream `execute()`.
- Based on `api-0.2`, then merged `api-0.3` so `parse()` scans `ParseCtx::args` — the
  arguments exactly as given. Before that a *leading* `--` was unreachable (clap removes it);
  this was this applet's contract request, now resolved.
- Every in-scope behaviour of spec card §2: `-n`, `-e`, `-E`, single and combined clusters
  (`-neE`), arguments as data (an unknown option such as `-x` or `--sql` is printed),
  `--help`/`--version` only as the sole argument, `\c` stopping all further output,
  `\0NNN`/`\xHH` decoding through the API's `EscapeDecoder::echo()`, and operand bytes
  kept verbatim (UTF-8, NUL, invalid UTF-8).
- `VERBATIM_ARGS = true`: gvnix options are honoured only after the `--gvnix` marker
  (`echo a b --gvnix --emit jsonl`), and the core removes nothing from the arguments (04 §8).
- Schema `gvnix.text@1` with only `line` present (spec card §4.1); bytes output; plan
  lowering `opaque`; one action `echo.print` (Read, no resources).
- 65 upstream uutils tests ported, none excluded, all pass; 24 golden text cases (all
  recorded from GNU), 9 pipeline cases, 5 error/action/auth cases, 9 structured cases
  (skipped until M3/M4), 50-row GNU diff matrix — 50/50 identical; 16 generated edge cases
  and 600 s of fuzzing on both targets clean.
