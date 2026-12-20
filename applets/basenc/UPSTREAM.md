# `basenc` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/basenc` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/basenc`, vendored 2026-12-05), with `uucore`'s `features/encoding.rs`. Behaviour reference: GNU coreutils 9.4

## What the upstream tree actually contains

`src/uu/basenc/src/basenc.rs` is a thin `uu_app()`/`uu_main()` over `uucore::encoding`'s
wrappers (`Base64SimdWrapper`, `Base32Wrapper`, `Base32HexWrapper`, `Base16Wrapper`,
`Base2MSBFWrapper`, `Base2LSBFWrapper`, `Z85Wrapper`, `Base58Wrapper`, `Base36Wrapper`).
The wrappers are whole-buffer (`encode_to_vec_deque`/`decode_into_vec`) and their engines
are crates: `base64_simd` (spec card §11 does not allow it for this applet), `data-encoding`
(allowed, but whole-buffer and all-or-nothing — no GNU decode rules), `z85` (padded
encoding, rejected lengths caught by hand). The GNU 9.4 decode rules that the gates compare
— the decodable prefix written before `invalid input`, the eight-character window, the
base32hex pass-through, the base64url `+`/`/` rejection, `-i`'s compaction — exist in
neither the wrappers nor the engines, so every codec here is written from the GNU source
(`src/basenc.c`, `lib/base32.c`, `lib/base64.c`), function by function, and each disputed
vector is measured with `cargo xtask gnu-run basenc -- …` before it is pinned. Fresh code is
not upstream's, so it lives beside the applet's logic (`src/rfc.rs`, `src/pos85.rs`,
`src/bignum.rs`, `src/base91.rs`); only the stream shape, the option ids and `WRAP_DEFAULT`
are in `src/upstream/base_common.rs`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `options` ids (`decode`, `ignore-garbage`, `wrap`, `file`), `WRAP_DEFAULT` | `base_common.rs` (shared by `base32`/`base64`) | verbatim | pure; `args.rs` reads them through `upstream::base_common::options`, so the names are upstream's |
| `alphabet_lookup()` | `base_common.rs` (`fast_decode`) | verbatim | pure; same 256-bool table built from the alphabet bytes |
| `wrap_write()` + final newline | not upstream (GNU `src/basenc.c`) | fresh | uucore wraps with `LineWrapping` on the whole output; GNU's column counter defers the newline after a reached column to the next call, which is observable when an error interrupts an encode (z85's length check: 30721 bytes through `--z85 -w 1` → 76799 bytes, not 76800 — measured) |
| RFC 4648 codecs (base64, base64url, base32, base32hex, base16, base2msbf, base2lsbf) | `uucore::encoding` wrappers | fresh | the wrappers are whole-buffer and all-or-nothing; GNU writes the decodable prefix of a failing block and keeps going (`do_decode`'s `fwrite` before the `!ok` check), rejects a partial window at end of input, and has the two decode wrappers below. Transcribed from the GNU source; every vector measured |
| `base32hex_decode_ctx_wrapper` | not upstream | fresh | GNU maps the hex digits onto the standard base32 alphabet and lets every other character pass through to the standard decoder — so `W`…`Z` decode as 22…25 without `-i`, and `-i`'s compaction (`isbase32hex \|\| '='`) drops them first. Measured: `WARN 3.14` → `b2b7` + `invalid input`; `WXYZMNPQ` → `b5f19b5f3a` |
| `base64url_decode_ctx_wrapper` | not upstream | fresh | `-`/`_` are translated back to `+`/`/`; a `+` or `/` anywhere in the buffer rejects the whole buffer (`*outlen = 0`). With `-i` the compaction drops them first, so the rejection must not run |
| `decode_8`/`decode_64`/`decode_4` group rules | GNU `lib/base32.c`, `lib/base64.c` | fresh | the window mechanics GNU actually runs: `=` pads only when the rest of the window is `=`, a garbage character fails at its position with `floor(5j/8)` bytes already written, newlines are skipped anywhere |
| z85 codec | `Z85Wrapper` + `z85` crate | fresh | the `z85` crate implements padded encoding and a padded decode (hence upstream's hand-rolled length check and the `#`-first rejection); GNU's `z85_decode_ctx` is a straight 5-to-4 decoder with its own garbage table. The alphabets agree (85 characters, `.`-`#`); the rules do not |
| Ascii85, RFC 1924 base85 | not upstream | fresh | no upstream implementation at all; Adobe's frame rules and the RFC 1924 alphabet hand-written, expected output from Python's `base64` (`a85encode(…, adobe=True)`, `b85encode`) and `tests/ref/encodings.py` |
| base58, base36 | `Base58Wrapper`/`Base36Wrapper` | fresh | same big-number idea (input as one big-endian number, leading zero bytes → one `1`/`0` each), on `num-bigint` (card §11, owner 2026-12-05 — G12 review round 1 replaced the hand-written arithmetic: 105 s per 256 KiB encode, and no decode limit); the limit is 256 KiB of number in both directions (card §7.9). uucore's 1024-byte-chunking bug is what `test_base58_large_file_no_chunking` guards against, and the port passes. base36 decode accepts upper case (card §2.1) |
| `Halt::TooLarge` | `base_common.rs` (`Halt`) | `[adapted]` | gvnix-only (card §7.9): the whole-number codecs refuse an input over 256 KiB of number, in both directions, and `run` reports it with its own message — a different word from `Invalid`, so the codec says which one it is |
| basE91 | not upstream | fresh | Henke's reference algorithm (`tests/ref/encodings.py` ports it; the published vectors are in its self-test) |
| `get_input()`/`handle_input()`, `DEFAULT_BUF_SIZE`, `fadvise` | `base_common.rs` | not used | reading is the core's (`StageIo::open_operands`, `Input::chunks`), and so is the flushing policy |
| `UResult`/`show_error!`/`USimpleError`/`UUsageError` | `uucore::error` | not used | `UsageError`, `io.soft_error`, `io.err_record` and `RunError` from the API (04 §5) |
| `uucore::translate!` localization | — | not used | English text, as every applet here |

## Excluded upstream tests

None. All 37 tests of `tests/by-util/test_basenc.rs` are ported to `tests/uutils.rs` under
their upstream names. Twelve carry a `// gvnix:` marker — GNU's wording, GNU's answers where
upstream and GNU differ, and the version banner; the table groups them:

| Test | What changed, and why |
|---|---|
| `test_version` | the banner is gvnix's, with the applet version (as `echo`, `uname`) |
| `test_z85_not_padded_decode`, `test_z85_not_padded_encode`, `test_base32_baddecode_keeps_prefix`, `test_base32hex_rejects_trailing_garbage` | GNU's wording is `invalid input` without `error: `; the bytes and statuses are upstream's |
| `test_invalid_input` | the Windows and WASI read-error branches are dropped; the Linux case is ported as-is |
| `test_base32_autopad_short_quantum`, `test_base32_autopad_multiline_stream`, `test_base32hex_autopad_short_quantum`, `test_base32hex_truncated_block_keeps_prefix` | upstream autopads a short base32/base32hex quantum at end of input (`MFRGG` → `abc`, `CPNMUO` → `foo`); GNU ends the stream inside an eight-character window, which `decode_8` refuses: the complete-window prefix is written, nothing for the partial window, exit 1 (all four measured) |
| `test_base16_decode_lowercase`, `test_base16_decode_and_ignore_garbage_lowercase` | GNU's `isbase16` is upper case only: without `-i` the lower-case letters are garbage (the decodable prefix `He` stays written, exit 1), with `-i` the compaction drops them and the rest decodes (`Hefb Wg&d!`, exit 0). Upstream accepts the whole lower-case string (measured) |

## Upstream differences found (for Claude to report upstream)

Observed against GNU coreutils 9.4 in the reference container (`cargo xtask gnu-run basenc -- …`),
not inferred. None of them is a bug in uutils' own terms — uutils is not claiming
coreutils-compatible decode errors here — but each is a place where `basenc`-compatible
tooling disagrees with GNU:

1. **A short final quantum is autopadded.** `printf 'MFRGG' | uu_basenc -d --base32` gives
   `abc`, exit 0; GNU writes nothing and reports `invalid input` (`decode_8` needs eight
   characters; the flush pass in `do_decode` finds fewer). Same for `C5H66`/`CPNMUO` under
   `--base32hex`.
2. **Lower-case base16 is accepted.** GNU's `isbase16` is `0-9A-F` only, so `48656c…` is
   garbage at the `c`: GNU writes `He` and exits 1; with `-i` the letters are dropped and
   the remainder decodes. Upstream decodes the whole lower-case string.
3. **base32hex decode is stricter than GNU's.** GNU's wrapper passes non-hex characters
   through to the standard base32 decoder, so `W`…`Z` decode as 22…25 (`WARN 3.14` →
   `b2b7` before the error); upstream rejects them at once.
4. **Error wording.** `basenc: error: invalid input` (upstream) vs `basenc: invalid input`
   (GNU).
