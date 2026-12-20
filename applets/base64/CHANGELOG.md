# `base64` changelog

## 0.1.0 — unreleased

- First implementation, from the pinned uutils 0.12.0 sources (08 §1.1): the codec is
  `base_common`'s `fast_encode_stream`/`fast_decode_stream` shape with GNU's character and
  group rules, and the argument definition is `base_app()`. See `UPSTREAM.md`.
- In scope and implemented: `-d/--decode`, `-i/--ignore-garbage`, `-w/--wrap=COLS`
  (default 76, `0` and anything above `IDX_MAX` off), one FILE operand with `-` as the
  stage input, and `--help`/`--version`.
- GNU's `-w` parse, including the part that is not an error: a column above `IDX_MAX` turns
  wrapping off (`NOTES.md` 1). A rejected value is reported without the `Try … --help` line,
  from `run()` (`NOTES.md` 5).
- Streaming: encode in whole 3-byte groups, decode in whole groups of four, both straight
  out of the read chunk; nothing scales with a numeric argument.
- `tests/golden/{text,errors,pipeline,structured,edge}` cases; the text and error
  expectations are recorded from the pinned GNU tool. `tests/gnu-diff.yaml`: 60 argument
  vectors over the 8 standard corpus inputs, as stdin and as an operand.
- All 24 upstream tests ported (none excluded); nine needed GNU's answer, not upstream's
  (`UPSTREAM.md`).
