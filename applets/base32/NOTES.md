# `base32` notes

## Known differences from GNU

None. Every behaviour below matches the pinned GNU coreutils 9.4; the notes record how it
was established and where the interesting code is.

1. **`-w` has three outcomes, not two.** `basenc.c` reads the column with an unsigned parse
   that stops at `IDX_MAX`, and what it does above that is turn wrapping off — not report
   an error. Measured at the boundary in the reference container (the same `basenc.c` code
   path as `base64`):

   | `-w` | GNU |
   |---|---|
   | `9223372036854775807` (`INT64_MAX`) | wraps, and the output ends with a newline |
   | `9223372036854775808` | no wrapping at all, and **no** final newline — byte-identical to `-w 0` |
   | `999999999999999999999999` | same |
   | `+10`, `0076`, `-w ' 10'` | accepted (leading blanks and `+` are `strtol`'s) |
   | `-1`, `1e3`, `1_0`, `0x10`, `10x`, `` | `invalid wrap size: ‘…’`, exit 1, no `Try` line |

   `args::Wrap::parse` implements exactly that, accumulating saturated so a 30-digit column
   costs nothing (08 §2, "memory in proportion to the data, never to the number"). The two
   boundary values are golden cases (`base32-w-idx-max`, `base32-w-above-idx-max`) and two
   matrix rows.
2. **Which padding, which trailing bits, and which case GNU accepts.** Measured, and encoded
   in `engine()`'s spec plus `decodable8()`:

   | input | GNU output, status |
   |---|---|
   | `MF======` | `a`, 0 — the bits it discards are never looked at |
   | `MFRG====` | `ab`, 0 — same, in a complete group |
   | `MFRGGZJN` | `abce-`, 0 — a whole group needs no padding |
   | `MFR=====` | `a`, 1 — `decode_8` requires the rest `=` once it sees `=` at 2 |
   | `MFRG=AAA` | `ab`, 1 — `=` at 4 requires the rest `=` |
   | `MFRG`, `MFRGG`, `MFRGGZ`, `MFRGG==`, `MFRGGZJ` | nothing, 1 — `decode_8`'s `if (inlen < 8) return false;` is before any byte is written |
   | `mfrgg===`, `MfRgG===` | nothing, 1 — `B32()` has no lowercase entries |
   | `MFR!!G===` | `a`, 1 — garbage participates in its group |
   | `MFRG\nG===\n` | `abc`, 0 — a newline is not a character of a group |

   `check_trailing_bits(false)` in the engine spec is what keeps `MF======` decodable (the
   crate's canonical `BASE32` refuses it: non-zero trailing bits); `decodable8()` applies
   the padding rule, and the comment on `engine()` keeps the two in step.
3. **The newline at the end of an encode is decided by the column counter**, not by the
   input. `basenc.c`: `if (wrap_column && current_column > 0) fputc ('\n', out);`. So
   `base32 -w 4` on `abc` prints exactly one newline (spec card §7 pitfall 4), `-w 1` on
   `ab` prints one newline per character, and empty input prints nothing.
   `base32-w4-exact-column` and `base32-w4-two-bytes` pin it. 76 is not a multiple of 8, so
   a full default column ends mid-group: 95 bytes encode to two exact 76-column lines and
   the closing rule adds nothing (`run::tests::the_default_wrap_is_76`).
4. **Two reports are not about the operand.** A missing file is `base32: <path>: <strerror>`
   (`io.soft_error`), but a *read* failure is `base32: read error: <strerror>` with no path
   at all — that is how a directory operand shows up (`base32: read error: Is a directory`,
   golden case `base32-err-is-a-directory`), and it is why `run.rs` returns a `RunError`
   there instead of a soft error.
5. **`invalid wrap size` is not a usage error.** GNU prints it without the
   `Try 'base32 --help' for more information.` line the core adds to every `UsageError`, so
   it is reported from `run()` through the error port with exit 1 — the same choice `seq`
   makes for a rejected `-f`. The order is GNU's: the option loop runs before the operand
   check, so `base32 -w x a b` blames `x` (`base32-err-wrap-and-extra-operand`), and a
   `--help` *after* a bad `-w` is never reached (`base32-err-wrap-before-help`) while a
   `--help` *before* it cuts the rest of argv (04 §2, api-0.4).
6. **`-i` and `-d` are independent flags, not a mode.** `-i` alone changes nothing (it is a
   decode option), and `-di`/`-id` behave the same. What `-i` does is remove every byte
   that is neither in the alphabet nor `=` *before* characters are grouped — which is a
   different result from "ignore errors": `MFRG G===` decodes to `ab` and then fails
   without `-i`, and to `abc` with it. Note `-di` still *errors* on real garbage: compaction
   only drops bytes, it never repairs a misplaced `=` (unlike `base64`, where `-i` on
   `aGVs-bG8g-d29y-bGQK` recovers completely — spec card §7 pitfall 3 measured the
   compaction case, and `base32-lowercase` pins that compaction cannot fix case).
7. **No text fast path, and no `TextFormatter`.** `base32` writes bytes through
   `io.out().bytes()` like `cat`, so there is one code path: G4/G7's `GVNIX_TEST_FORCE_ROWS`
   pass runs the same bytes and agrees.

## Deliberate deviations (approved by Claude)

1. **`--help` and `--version` print gvnix's text**, as in every applet. They are therefore
   not in the G5 matrix; rows where glibc reaches the option first are absent, and rows
   where it does not (`["-x", "--help"]`, `["-w", "x", "--help"]`) are kept. The behaviour,
   as opposed to the bytes, is pinned by `run::tests::help_and_version_print_and_succeed`.
2. **The G10 decode row is a two-stage pipeline**, not a file of pre-encoded bytes: the
   bench harness has no setup field, so `benches/bench.yaml`'s `base32-decode` row encodes
   `{corpus:random-1mib-x100}` in stage one and decodes it in stage two, on both sides.
   The encode stage is identical on both sides, so the ratio still bounds the decode. See
   "Open questions" 1.

## Findings worth keeping

- **The engine needed a spec, not a constant.** `data_encoding::BASE32` is canonical: it
  refuses non-zero trailing bits, which GNU's `decode_8` accepts (`printf 'MF====' |
  base32 -d` gives `a`). The engine is therefore built from a `Specification` with
  `check_trailing_bits(false)`, pinned by `engine_alphabet_is_gnus` (which also asserts the
  canonical `BASE32` *does* refuse what ours accepts).
- **A partial group writes nothing at all** — the sharpest difference from `base64`. GNU's
  `decode_8` checks `inlen < 8` *before* writing a byte, so every short tail at end of
  input is `invalid input` with empty stdout; base64's `decode_4` writes its 2- and
  3-character tails first. `Decoder::finish` is five lines because of this, and
  `base32-invalid-tails` pins it.
- **Chunk-boundary independence is tested directly**:
  `upstream::base_common::tests::groups_straddle_chunk_boundaries` and the round-trip tests
  feed groups split across calls; the core's `Input::chunks()` boundaries are unpredictable,
  and the bulk decode path is where a group could be lost.
- **`-w` needs `ArgAction::Append`, not a single value.** glibc answers each occurrence
  where it appears, so `-w x -w 5` is an error even though the last value would be fine.
  With clap's default (`Set` + `args_override_self`) only the last value is visible and that
  case silently succeeds. `args::tests::option_order_follows_argv` pins it.
- **G10 measured**: encode ×0.83, the two-stage decode row ×1.03, `-w 10` encode ×1.13
  (wall, against GNU in the same container); peak RSS 7.1–14.1 MiB against limits of
  11.8–15.8 MiB. The decode row's RSS is the sum of the two pipeline stages, as the
  harness defines it.

## Open questions for review

1. Should the corpus grow a pre-encoded base32 item so the G10 decode row can time the
   decode alone? The current two-stage row measures the same thing, but through an encode
   stage that is identical on both sides.
2. The structured (G6) expectations are hand-written for M3/M4: because `base32` emits
   bytes, `--emit jsonl` shows rows of the *text schema over its own output* (`line`,
   `lineno`) — the same shape `cat`'s structured cases assert. If a bytes transform should
   instead expose something else (one row per whole output, or a `bytes` field), the seven
   cases in `tests/golden/structured.yaml` need re-baselining at M3.
3. `base32 -d` on a *huge* single-line input holds one chunk of decoded bytes in
   `Decoder::out`, sized to the longest run asked for so far. That is proportional to the
   read chunk, not to the input, which is what 08 §2 wants; noting it here because it is the
   only buffer the codec keeps.