# `base64` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/base64` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/base64`)

## What the upstream tree actually contains

`src/uu/base64/src/base64.rs` is 20 lines: `uu_app()` returns `base_common::base_app(...)`
and `uu_main()` calls `base_common::{parse_base_cmd_args, get_input, handle_input}`. The
code to reuse is therefore `src/uu/base32/src/base_common.rs` (the file shared by
`base16`/`base32`/`base64`/`basenc`), which is vendored because `base32` is a dependency of
this pin (vendor/UPSTREAM.md). What `base_common` does not implement itself is the codec:
that is `uucore::encoding::Base64SimdWrapper`, a wrapper over the `base64` crate — the one
extra dependency spec card §11 allows, used here the same way.

## Approach per function

| Function / item | Upstream file | Approach | Reason |
|---|---|---|---|
| `options` (the ids `decode`, `ignore-garbage`, `wrap`, `file`) | `base_common.rs` | verbatim | pure; `args.rs` reads them through `upstream::base_common::options`, so the names are upstream's |
| `WRAP_DEFAULT` | `base_common.rs` | verbatim | 76, with upstream's comment |
| `base_app()` → `args::command()` | `base_common.rs` | approach 3 (argument definition), adapted | kept: ids, short/long names, `infer_long_args(true)`, the `COLS` value name, the `Append` operand used to detect the extra operand. changed: GNU 9.4's English help text and usage line instead of `uucore::translate!`; no `-D` visible alias for `-d` (GNU 9.4 answers `invalid option -- 'D'`); `--help`/`--version` as long-only flags because GNU rejects `-h`/`-V`; `allow_hyphen_values` on `-w`, because glibc reads `-w -1` as a value; `-w` declared `Append` so every value in argv order is seen (GNU reports the first bad one and keeps the last good one) |
| `Config::from()` → `args::parse()` | `base_common.rs` | adapted | same reads for `-d`, `-i`, the operands, and upstream's "a second operand is an error" check — with GNU 9.4's wording, and with GNU's `-w` parse instead of upstream's `parse::<usize>()` (`args::Wrap::parse`, see NOTES.md 1) |
| `alphabet_lookup()` | `base_common.rs` (`fast_decode`) | verbatim | pure; same 256-bool table built from the same 64 alphabet bytes |
| `fast_encode::fast_encode_stream()` → `base_common::Encoder` | `base_common.rs` | adapted (08 §1.1 #2) | same shape: encode whole 3-byte groups out of each read chunk, keep fewer than one group between chunks. changed: the line wrapper is GNU's column counter (`wrap_write` in `src/basenc.c`) instead of upstream's `LineWrapping` + `VecDeque`, because the byte stream is what the gates compare; the tail group goes through the same engine call; `io.out()` replaces `io::stdout()`, `Flow::Stop` replaces the `io::Error` path |
| `fast_decode::fast_decode_stream()` → `base_common::Decoder` | `base_common.rs` | adapted | same idea (buffer characters, decode aligned runs of four in bulk, keep the tail), but the character filtering and the group rules are GNU's (see "Upstream differences" 2 and 3), and the bulk path scans runs of alphabet characters in the input instead of pushing one character at a time — G10 measured the one-at-a-time form at 4x GNU |
| `decode_4` (GNU `lib/base64.c`) → `decodable()` | not upstream | fresh | upstream has no equivalent: it decides validity through `pad_remainder`/`had_invalid_tail`, which accepts the truncated final groups GNU rejects. Transcribed from the GNU source because that is the rule that has to match byte for byte |
| `pad_remainder()` → `decode_prefix()` | `uucore::encoding` | adapted | the same trick — a valid 2- or 3-character prefix becomes decodable by adding the `=` GNU requires there — applied to one group at a time |
| `Base64SimdWrapper` → `ENGINE`, `CONFIG` | `uucore::encoding` | adapted | the same `base64`-crate engine over the RFC 4648 standard alphabet; `decode_allow_trailing_bits(true)` and `RequireCanonical` are GNU's rules, both measured (NOTES.md 2) |
| `get_input()`, `handle_input()`, `DEFAULT_BUF_SIZE`, `fadvise` | `base_common.rs` | not used | reading is the core's (`StageIo::open_operands`, `Input::chunks`), and so is the flushing policy; `run.rs` calls `flush()` between reads, which is what `cat` does |
| `UResult`/`show_error!`/`USimpleError`/`UUsageError` | `uucore::error` | not used | `UsageError`, `io.soft_error`, `io.err_record` and `RunError` from the API (04 §5) |
| `uucore::translate!` localization | `base_common.rs` | not used | English text, as every applet here |

## Excluded upstream tests

None. All 24 tests of `tests/by-util/test_base64.rs` are ported to `tests/uutils.rs` under
their upstream names. Seven are ported with GNU's answer instead of upstream's, each marked
`// gvnix:` at the point of the change:

| Test | What changed, and why |
|---|---|
| `test_version` | the banner is gvnix's, with the applet version (as `echo`, `uname`) |
| `test_decode_short` | `aQ`: GNU writes `i` and then reports `invalid input`, exit 1; upstream succeeds |
| `test_multi_lines` | only for the `aQ\n\n\n` input, same rule; the complete-group input is unchanged |
| `test_decode` | `-D` dropped: not an option of GNU coreutils 9.4, our `gnu_ref` |
| `test_decode_padded_block_followed_by_unpadded_tail` | the bytes are as upstream, the status is GNU's (the tail is a truncated group) |
| `test_decode_unpadded_stream_without_equals` | GNU rejects an unpadded tail; the test's name is exactly what GNU refuses |
| `test_garbage` | GNU's wording is `invalid input` without `error: `, and the decodable prefix is written first |
| `test_wrap_no_arg` | glibc's wording from the core's option table, not clap's "a value is required for …" |
| `test_wrap_bad_arg`, `test_base64_extra_operand` | ‘quoted’ — GNU quotes with the locale's quotes, upstream with `'` |

`test_read_error` and `test_base64_file_with_trailing_slash` are ported unchanged and pass.

## Upstream differences found (for Claude to report upstream)

Observed against GNU coreutils 9.4 in the reference container (`cargo xtask gnu-run base64 -- …`),
not inferred. None of them is a bug in uutils' own terms — uutils is not claiming
coreutils-compatible decode errors here — but each is a place where `base64`-compatible
tooling disagrees with GNU:

1. **A truncated final group is accepted.** `printf 'aQ' | uu_base64 -d` exits 0; GNU
   writes `i` and reports `invalid input` (exit 1). Same for `MTIzNA` (unpadded tail) and
   for `MTIzNA==MTIzNA`.
2. **`\r` is treated as a newline.** GNU's decoder copies "non-newline bytes" only
   (`get_4`), so `\r` is garbage that occupies the next slot of its group:
   `printf 'aGVsbG8C\r' | base64 -d` writes `hello\x02` *and* reports `invalid input`.
3. **Non-alphabet bytes are dropped rather than grouped.** `printf 'aGVsbG8!' | base64 -d`
   gives `hello` (5 bytes) and then `invalid input` in GNU; upstream prints `hel`.
4. **`-D` as a visible alias of `-d`.** GNU coreutils 9.4 has no `-D` — it answers
   `invalid option -- 'D'`.
5. **Error wording.** `base64: error: invalid input` (upstream) vs `base64: invalid input`
   (GNU); operand names quoted with `'` vs the locale's `‘` `’`; and `-w` with no value
   produces clap's message rather than glibc's `option requires an argument -- 'w'`.
