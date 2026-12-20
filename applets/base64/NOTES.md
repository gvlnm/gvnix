# `base64` notes

## Known differences from GNU

None. Every behaviour below matches the pinned GNU coreutils 9.4; the notes record how it
was established and where the interesting code is.

1. **`-w` has three outcomes, not two.** `basenc.c` reads the column with an unsigned parse
   that stops at `IDX_MAX`, and what it does above that is turn wrapping off — not report
   an error. Measured at the boundary in the reference container:

   | `-w` | GNU |
   |---|---|
   | `9223372036854775807` (`INT64_MAX`) | wraps, and the output ends with a newline |
   | `9223372036854775808` | no wrapping at all, and **no** final newline — byte-identical to `-w 0` |
   | `999999999999999999999999` | same |
   | `+10`, `0076`, `-w ' 10'` | accepted (leading blanks and `+` are `strtol`'s) |
   | `-1`, `1e3`, `1_0`, `0x10`, `10x`, `` | `invalid wrap size: ‘…’`, exit 1, no `Try` line |

   `args::Wrap::parse` implements exactly that, accumulating saturated so a 30-digit column
   costs nothing (08 §2, "memory in proportion to the data, never to the number"). The two
   boundary values are golden cases (`base64-w-idx-max`, `base64-w-above-idx-max`) and two
   matrix rows.
2. **Which padding and which trailing bits GNU accepts.** Measured, and encoded in
   `ENGINE`'s config plus `decodable()`:

   | input | GNU output, status |
   |---|---|
   | `aG==` | `h`, 0 — the bits it discards are never looked at |
   | `aGVx` | `heq`, 0 — same, in a complete group |
   | `aG=x` | `h`, 1 — `decode_4` requires `in[3] == '='` once it sees `in[2] == '='` |
   | `A===`, `=`, `====` | nothing, 1 |
   | `ab` | `i`, 1 — the byte is written *and then* the input is refused |
   | `abc` | two bytes, 1 |
   | `aGVsbG8\n=` | `hello`, 0 — a newline is not a character of a group |

   `DecodePaddingMode::RequireCanonical` is what keeps `decode_prefix`'s own padding
   canonical; `decodable()` already applies the rule, and the two are kept in step by the
   comment on `ENGINE`.
3. **The newline at the end of an encode is decided by the column counter**, not by the
   input. `basenc.c`: `if (wrap_column && current_column > 0) fputc ('\n', out);`. So
   `base64 -w 4` on `abc` prints exactly one newline (the wrap logic completed the line and
   reset the column, so the final step adds nothing), `-w 4` on `abcd` prints two, and
   empty input prints nothing. `base64-w4-exact-column` and `base64-w4-two-columns` pin it.
4. **Two reports are not about the operand.** A missing file is `base64: <path>: <strerror>`
   (`io.soft_error`), but a *read* failure is `base64: read error: <strerror>` with no path
   at all — that is how a directory operand shows up (`base64: read error: Is a directory`),
   and it is why `run.rs` returns a `RunError` there instead of a soft error. `cat` looks
   different for the same operand (`cat: d: Is a directory`) because GNU `cat` reports that
   one from its own open path; both were checked in the reference container.
5. **`invalid wrap size` is not a usage error.** GNU prints it without the
   `Try 'base64 --help' for more information.` line the core adds to every `UsageError`, so
   it is reported from `run()` through the error port with exit 1 — the same choice `seq`
   makes for a rejected `-f`. The order is GNU's: the option loop runs before the operand
   check, so `base64 -w x a b` blames `x` (`base64-err-wrap-and-extra-operand`), and a
   `--help` *after* a bad `-w` is never reached (`base64-err-wrap-before-help`) while a
   `--help` *before* it cuts the rest of argv (04 §2, api-0.4).
6. **`-i` and `-d` are independent flags, not a mode.** `-i` alone changes nothing (it is a
   decode option), and `-di`/`-id` behave the same. What `-i` does is remove every byte
   that is neither in the alphabet nor `=` *before* characters are grouped — which is a
   different result from "ignore errors": `aGVs-bG8g-d29y-bGQK` decodes to `hel` and then
   fails without `-i`, and to `hello world\n` with it.
7. **No text fast path, and no `TextFormatter`.** `base64` writes bytes through
   `io.out().bytes()` like `cat`, so there is one code path: G4/G7's `GVNIX_TEST_FORCE_ROWS`
   pass runs the same bytes and agrees (verified for the whole text and pipeline suites with
   `golden base64 --force-rows`).

## Deliberate deviations (approved by Claude)

1. **`--help` and `--version` print gvnix's text**, as in every applet. They are therefore
   not in the G5 matrix; a row where glibc reaches the option first (`["x", "--help"]`) was
   removed for that reason, and rows where it does not (`["-x", "--help"]`,
   `["-w", "x", "--help"]`) are kept. The behaviour, as opposed to the bytes, is pinned by
   `run::tests::help_and_version_print_and_succeed`.
2. **The G10 decode row decodes `long-line-64mib`, not the spec card's
   `{corpus:b64-100mib}`.** There is no `b64-*` corpus item (the corpus is Claude's to
   define, `xtask/src/corpus.rs`), and `long-line-64mib` is 64 MiB of `x` — a base64
   alphabet character, a whole number of groups — so the row does decode 64 MiB of valid
   input end to end. See "Open questions" 1.

## Findings worth keeping

- **The character-at-a-time decoder was 4x GNU** (`xtask bench base64` before the fix:
   236 ms vs 59 ms on the 64 MiB row). Upstream's own loop is character-at-a-time too, and
   it is not the shape the G10 threshold allows. The current `Decoder::feed` scans runs of
   alphabet characters and decodes every whole group of a run straight out of the input
   chunk — no per-character work and no copy — and handles only newlines, `=` and garbage
   one at a time. After the change: **decode x0.67, encode x0.74, `-w 10` encode x1.04**
   (all three rows of `benches/bench.yaml`, wall time against GNU in the same container).
  Peak RSS stayed at ~3.3–3.8 MiB against GNU's ~1.5–1.8 MiB, i.e. well inside 2x + 8 MiB:
   bounded memory here is a property of the run loop, and the codec keeps < 4 characters and
   one chunk of scratch between reads.
- **Chunk-boundary independence is tested directly**, not only through golden cases:
  `upstream::base_common::tests::encoding_does_not_depend_on_the_chunk_boundaries` and
  `…decoding_does_not_depend_on_the_chunk_boundaries` run every case at read sizes 1, 2, 3,
  4, 5, 7, 64 and 999 and require identical output. That is the property the core's
  `Input::chunks()` makes unpredictable, and the one the bulk decode path can break.
- **`-w` needs `ArgAction::Append`, not a single value.** glibc answers each occurrence
  where it appears, so `-w x -w 5` is an error even though the last value would be fine.
  With clap's default (`Set` + `args_override_self`) only the last value is visible and that
  case silently succeeds. `args::tests::option_order_follows_argv` pins it.

## Open questions for review

1. Should the corpus grow a `b64-*` item so the G10 decode row can be the one the spec card
   asks for? The current row measures the same thing (a full-length decode of valid
   base64), but through a corpus item whose purpose is a long single line.
2. The structured (G6) expectations are hand-written for M3/M4: because `base64` emits
   bytes, `--emit jsonl` shows rows of the *text schema over its own output* (`line`,
   `lineno`) — the same shape `cat`'s structured cases assert. If a bytes transform should
   instead expose something else (one row per whole output, or a `bytes` field), the seven
   cases in `tests/golden/structured.yaml` need re-baselining at M3.
3. `base64 -d` on a *huge* single-line input holds one chunk of decoded bytes in
   `Decoder::out`, sized to the longest run asked for so far. That is proportional to the
   read chunk, not to the input, which is what 08 §2 wants; noting it here because it is the
   only buffer the codec keeps.
