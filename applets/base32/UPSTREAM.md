# `base32` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/base32` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/base32`)

## What the upstream tree actually contains

`src/uu/base32/src/base32.rs` is 20 lines: `uu_app()` returns `base_common::base_app(...)`
and `uu_main()` calls `base_common::{parse_base_cmd_args, get_input, handle_input}`. The
code to reuse is `src/uu/base32/src/base_common.rs` itself (the file shared by
`base16`/`base32`/`base64`/`basenc`, vendored in M2). What `base_common` does not implement
itself is the codec: that is `uucore::encoding::Base32Wrapper`, a wrapper over
`data_encoding::BASE32` — the dependency spec card §11 allows, used here the same way.

## Approach per function

| Function / item | Upstream file | Approach | Reason |
|---|---|---|---|
| `options` (the ids `decode`, `ignore-garbage`, `wrap`, `file`) | `base_common.rs` | verbatim | pure; `args.rs` reads them through `upstream::base_common::options`, so the names are upstream's |
| `WRAP_DEFAULT` | `base_common.rs` | verbatim | 76, with upstream's comment |
| `base_app()` → `args::command()` | `base_common.rs` | approach 3 (argument definition), adapted | kept: ids, short/long names, `infer_long_args(true)`, the `COLS` value name, the `Append` operand used to detect the extra operand. changed: GNU 9.4's English help text and usage line instead of `uucore::translate!`; no `-D` visible alias for `-d` (GNU 9.4 answers `invalid option -- 'D'`); `--help`/`--version` as long-only flags because GNU rejects `-h`/`-V`; `allow_hyphen_values` on `-w`, because glibc reads `-w -1` as a value; `-w` declared `Append` so every value in argv order is seen (GNU reports the first bad one and keeps the last good one) |
| `Config::from()` → `args::parse()` | `base_common.rs` | adapted | same reads for `-d`, `-i`, the operands, and upstream's "a second operand is an error" check — with GNU 9.4's wording, and with GNU's `-w` parse instead of upstream's `parse::<usize>()` (`args::Wrap::parse`, see NOTES.md 1) |
| `alphabet_lookup()` (`encoding.rs`, `EncodingWrapper`) | `uucore::encoding` | verbatim | pure; same 256-bool table built from the same 32 alphabet bytes |
| `fast_encode::fast_encode_stream()` → `base_common::Encoder` | `base_common.rs` | adapted (08 §1.1 #2) | same shape as `applets/base64`'s copy (uutils builds both programs from the same file): encode whole 5-byte groups out of each read chunk, keep fewer than one group between chunks. changed: the line wrapper is GNU's column counter (`wrap_write` in `src/basenc.c`) instead of upstream's `LineWrapping` + `VecDeque`, because the byte stream is what the gates compare; the tail group goes through the same engine call; `io.out()` replaces `io::stdout()`, `Flow::Stop` replaces the `io::Error` path |
| `fast_decode::fast_decode_stream()` → `base_common::Decoder` | `base_common.rs` | adapted | same idea (buffer characters, decode aligned runs of eight in bulk, keep the tail), but the character filtering and the group rules are GNU's (see "Upstream differences"), and the bulk path scans runs of alphabet characters in the input instead of pushing one character at a time — G10 measured the one-at-a-time form at 4x GNU in `base64` |
| `decode_8` (GNU `lib/base32.c`) → `decodable8()`, `prefix_chars()` | not upstream | fresh | upstream has no equivalent: it decides validity through `pad_remainder`/`had_invalid_tail`, which accepts the truncated final groups GNU rejects. Transcribed from the GNU source because that is the rule that has to match byte for byte |
| `pad_remainder()` → `decode_prefix()` | `uucore::encoding` | adapted | the same trick — a canonical prefix becomes decodable by adding the `=` GNU requires there — applied to one group at a time |
| `Base32Wrapper` → `engine()` | `uucore::encoding` | adapted | the same `data-encoding` engine over the RFC 4648 §6 alphabet, but built from a `Specification` with `check_trailing_bits(false)`: GNU's `decode_8` shifts the five-bit values and never looks at what it discards (`printf 'MF====' \| base32 -d` gives `a`), which the crate's canonical `BASE32` constant refuses (NOTES.md "Findings") |
| `get_input()`, `handle_input()`, `DEFAULT_BUF_SIZE`, `fadvise` | `base_common.rs` | not used | reading is the core's (`StageIo::open_operands`, `Input::chunks`), and so is the flushing policy; `run.rs` calls `flush()` between reads, which is what `cat` does |
| `UResult`/`show_error!`/`USimpleError`/`UUsageError` | `uucore::error` | not used | `UsageError`, `io.soft_error`, `io.err_record` and `RunError` from the API (04 §5) |
| `uucore::translate!` localization | `base_common.rs` | not used | English text, as every applet here |

## Excluded upstream tests

None. All 16 tests of `tests/by-util/test_base32.rs` are ported to `tests/uutils.rs` under
their upstream names. Six are ported with GNU's answer instead of upstream's, each marked
`// gvnix:` at the point of the change:

| Test | What changed, and why |
|---|---|
| `test_version` | the banner is gvnix's, with the applet version (as `echo`, `uname`) |
| `test_decode` | `-D` dropped: not an option of GNU coreutils 9.4, our `gnu_ref` |
| `test_garbage` | the input is a base64 string and lowercase is not in the base32 alphabet at all, so GNU refuses the first character: no output, `invalid input` without upstream's `error: ` |
| `test_wrap_no_arg` | glibc's wording from the core's option table, not clap's "a value is required for …" |
| `test_wrap_bad_arg`, `test_base32_extra_operand` | ‘quoted’ — GNU quotes with the locale's quotes, upstream with `'` |

The other eleven are ported unchanged and pass.

## Upstream differences found (for Claude to report upstream)

Observed against GNU coreutils 9.4 in the reference container (`cargo xtask gnu-run base32 -- …`),
not inferred. None of them is a bug in uutils' own terms — uutils is not claiming
coreutils-compatible decode errors here — but each is a place where `base32`-compatible
tooling disagrees with GNU:

1. **A truncated final group is accepted.** `printf 'MFRG' | uu_base32 -d` … upstream's
   `pad_remainder` decodes what it can of a short tail; GNU's `decode_8` refuses before
   writing anything (`if (inlen < 8) return false;`). Same for `MFRGGZ` and `MFRGG==`.
2. **Non-canonical padding is accepted.** Upstream decodes through the wrapper's
   `DecodePaddingMode`, which tolerates the padding shapes `pad_remainder` produces; GNU
   checks the `=` positions one at a time (`decode_8`), so `MFR=====` is `invalid input`
   after `a` and `MFRG=AAA` after `ab`.
3. **`\r` is treated as a newline.** GNU's decoder copies "non-newline bytes" only
   (`get_8`), so `\r` is garbage that occupies the next slot of its group; upstream skips it.
4. **`-D` as a visible alias of `-d`.** GNU coreutils 9.4 has no `-D` — it answers
   `invalid option -- 'D'`.
5. **Error wording.** `base32: error: invalid input` (upstream) vs `base32: invalid input`
   (GNU); operand names quoted with `'` vs the locale's `‘` `’`; and `-w` with no value
   produces clap's message rather than glibc's `option requires an argument -- 'w'`.

Note: the alphabet itself is *not* a difference — uucore's `Base32Wrapper` uses `A–Z2–7`
with padding too, so upstream also refuses `mfrgg===`. The differences above are what
happens at the edges of a group, and in the messages.