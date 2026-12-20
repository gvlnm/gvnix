# `basenc` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 5) |
| Kind | Transform |
| Input | Bytes |
| Output | Bytes |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 (the GNU encodings); gvnix-native extras (§2.1, owner 2026-12-05) |
| Upstream (`upstream`) | uutils/coreutils `src/uu/basenc` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/basenc`, vendored 2026-12-05), with `uucore`'s `features/encoding.rs`. Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true for every encoding except `--base58` and `--base36` (whole-number encodings: the whole input is one number; capped, §7.9) |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operand) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Encode or decode data in one of several text encodings: GNU's eight, plus the binary-to-text
encodings GNU lacks (owner, 2026-12-05): Ascii85, RFC 1924 base85, base58, base36, basE91.
`applets/base64` (merged) is the model for the stream, wrap and decode code; GNU's `basenc`
is `base64`'s program with a choice of alphabet.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/basenc/` and `src/uucore/src/lib/features/encoding.rs`
  (its `Format` already has GNU's eight and `Base58`, a uutils extension). Reuse is the first
  choice; where uutils differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md`
  says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_basenc.rs`: port every test for an
  in-scope flag or exclude it in `UPSTREAM.md` with the reason.
- Run `cargo xtask upstream basenc --tests` first.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `--base64` | RFC 4648 §4 (as `base64`) |
| `--base64url` | RFC 4648 §5 (`-` and `_`) |
| `--base32` | RFC 4648 §6 |
| `--base32hex` | RFC 4648 §7 |
| `--base16` | hex, upper case (decode: upper case only, as GNU 9.4, §7.3) |
| `--base2msbf` | bits as `0`/`1`, most significant bit of each byte first |
| `--base2lsbf` | bits as `0`/`1`, least significant bit first |
| `--z85` | ZeroMQ Z85 (input length a multiple of 4 to encode, 5 to decode) |
| `-d, --decode` | decode |
| `-i, --ignore-garbage` | when decoding, skip characters outside the alphabet |
| `-w, --wrap=COLS` | wrap encoded lines after COLS characters (default 76; 0: no wrapping) |
| `FILE` | one operand; none or `-`: standard input |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2), with the extras listed in `--help` after `--z85` |

### 2.1 gvnix extras (not in GNU; owner 2026-12-05)

Same rules as the GNU encodings unless the row says otherwise: `-d`, `-i`, `-w` apply; the
last encoding option given wins; a newline in the input to `-d` is always skipped.

| Flag | Encoding | Reference for tests |
|---|---|---|
| `--ascii85` | Adobe Ascii85: groups of 4 bytes → 5 chars `!`..`u`, `z` for a group of four zero bytes, a final partial group of n bytes → n+1 chars, the whole text inside `<~` … `~>`. Decode accepts the text with or without the delimiters and skips spaces, tabs and newlines (as Adobe's) | `python3 -c 'import base64,sys; …a85encode(data, adobe=True)'` / `a85decode(…, adobe=True)` |
| `--base85` | RFC 1924 alphabet (`0-9A-Za-z!#$%&()*+-;<=>?@^_\`{\|}~`), any length: a final partial group of n bytes → n+1 chars (as Python's `b85encode`, Git's binary patches) | `base64.b85encode` / `b85decode` |
| `--base58` | Bitcoin alphabet (`1-9A-HJ-NP-Za-km-z`): the input as one big-endian number, each leading zero byte → `1` (uutils' `Base58`) | `applets/basenc/tests/ref/encodings.py` (written in this job, 20 lines, reviewed) |
| `--base36` | `0-9a-z`, the input as one big-endian number, each leading zero byte → `0`; decode accepts upper case too | `applets/basenc/tests/ref/encodings.py` (`int.from_bytes` → digits) |
| `--base91` | basE91 (Joachim Henke's reference algorithm, 91-char alphabet `A-Za-z0-9!#$%&()*+,./:;<=>?@[]^_\`{\|}~"`), streamed | `applets/basenc/tests/ref/encodings.py`: a straight port of the reference C `basE91_encode`/`_decode`, plus its published test vector in a unit test |

Errors in the extras use GNU's words: `basenc: invalid input` (exit 1, after the valid prefix
was written, as GNU's decoders do).

## 3. Flags — out of scope (pilot)

None of GNU's. Not extras now: uuencode (a file format with `begin`/`end` headers: a later
`uuencode`/`uudecode` pair), yEnc, base32 Crockford, z-base-32, quoted-printable.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`, as
`base64`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | bytes |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `basenc.read` | Read | Path(operand) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4, 2026-12-05)

1. No encoding option: `basenc: missing encoding type` + `Try 'basenc --help' for more information.`, exit 1. Several: the **last** wins (`--base64 --base32` encodes base32).
2. `printf Hi | basenc --base2msbf` → `0100100001101001`; `--base2lsbf` → `0001001010010110`. Decode of a bit count that is not a multiple of 8 (`printf 1 | basenc -d --base2msbf`) → `basenc: invalid input`, exit 1.
3. `--base16` encodes upper case (`68656C6C6F`). Decode of lower case is invalid in 9.4: `printf 68656c6c6f | basenc -d --base16` writes `he` (the valid prefix) then `basenc: invalid input`, exit 1.
4. `--z85`: `printf abc | basenc --z85` → `basenc: invalid input (length must be multiple of 4 characters)`, exit 1, nothing written; `printf abcd | basenc --z85` → `vpA.S`.
5. `--base64url`: `printf 'hi?'` → `aGk_`.
6. `-w 4` wraps every encoding (`printf xyz | basenc --base32 -w 4` → `PB4X` / `U===`); the output ends with a newline unless it is empty.
7. Decode skips newlines; `-i` also skips every other character outside the alphabet (and `=` where padding is not allowed, as `base64 -i`).
8. Streaming: encode in whole groups (3 bytes for base64, 5 for base32, 4 for z85 and ascii85/base85, 1 for base16/base2), keep a partial group across reads; never hold the input (except §7.9).
9. `--base58`/`--base36` read the whole input (it is one number). The conversion is `num-bigint` (owner 2026-12-05, option A: already in the build through brush → uucore → bigdecimal): `BigUint::from_bytes_be` + `to_radix_be(58|36)` to encode, `from_radix_be` + `to_bytes_be` to decode, digits mapped through the alphabet, leading zero bytes ↔ leading zero symbols as now. Still quadratic (measured, release build: 256 KiB encode 0.48 s, decode 0.26 s; 1 MiB 7.4 s), so the limit is **256 KiB of number, in both directions** (G12 review 2026-12-05: the byte-at-a-time code took 105 s for 256 KiB, and decoding had no limit): encoding input over 256 KiB, or decoding text whose number would exceed 256 KiB (check the significant symbol count before converting: more than ⌈256 KiB × 8 / log2(radix)⌉ symbols), → `basenc: input too large for --base58 (limit 256 KiB)` (`--base36` likewise), exit 1, nothing written. Document the limit in `--help` and NOTES.md.
10. `--ascii85` encode of empty input: `<~~>` and a newline (as Python's `a85encode(b'', adobe=True)` plus the newline every encoding ends with); the other extras: nothing, as GNU's encoders.

When in doubt: `cargo xtask gnu-run basenc -- <args>`. GNU's output wins for GNU's options; for the extras, the reference in §2.1 wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`) for GNU's options. The extras' cases are `skip_gnu`, their expected output written by the reference command of §2.1 (put the command in the case's comment).

| Case id | What it covers | Suite |
|---|---|---|
| `basenc-base64` | `--base64` encode, stdin | text |
| `basenc-base64url` | §7.5 | text |
| `basenc-base32` | `--base32` | text |
| `basenc-base32hex-d` | `--base32hex -d` | text |
| `basenc-base16` | encode | text |
| `basenc-base16-d-lower` | §7.3 | text |
| `basenc-base2msbf` | §7.2 | text |
| `basenc-base2lsbf-d` | decode lsbf | text |
| `basenc-base2-bad-length` | §7.2 error | text |
| `basenc-z85` | encode 4n bytes | text |
| `basenc-z85-bad-length` | §7.4 | text |
| `basenc-missing-type` | §7.1 | text |
| `basenc-last-wins` | §7.1 | text |
| `basenc-w4` | §7.6 | text |
| `basenc-w0` | `-w 0` | text |
| `basenc-i` | `-di` with garbage | text |
| `basenc-binary` | all 256 byte values, base64 and base2msbf round trip | text |
| `basenc-ascii85` | extra; `hello` → `<~BOu!rDZ~>` | text (skip_gnu) |
| `basenc-ascii85-z` | extra; four zero bytes → `z` | text (skip_gnu) |
| `basenc-ascii85-d-bare` | extra; decode without `<~ ~>` and with spaces | text (skip_gnu) |
| `basenc-base85` | extra; `hello` → `Xk~0{Zv` | text (skip_gnu) |
| `basenc-base58` | extra; leading zero bytes | text (skip_gnu) |
| `basenc-base58-too-large` | §7.9, encode | text (skip_gnu) |
| `basenc-base58-decode-too-large` | §7.9, decode | text (skip_gnu) |
| `basenc-base36` | extra; decode of upper case | text (skip_gnu) |
| `basenc-base91` | extra; encode and decode | text (skip_gnu) |
| `basenc-extras-invalid` | extra; a character outside the alphabet → `invalid input` | text (skip_gnu) |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `basenc-err-missing-file`, `basenc-err-permission`, `basenc-err-usage`, `basenc-auth-denied`, plus one `basenc-actions-<n>` case per row of §5
- structured (G6): `basenc-jsonl`, `basenc-describe`, `basenc-sql-1`, `basenc-sql-2`, `basenc-select`, `basenc-route`, `basenc-unknown-field`
- pipeline (G7): `basenc-middle-stage`, `basenc-early-close`, `basenc-bounded-mem`, `basenc-pipefail`, `basenc-cancel`, `basenc-panic-isolation`
- edge (G9): generated by `xtask`

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff basenc` runs the golden set against the standard corpus, for each of
GNU's eight encodings, encode and decode (`-d` of the encoded corpus).

The extras: a unit test per extra round-trips 1000 random inputs of 0..300 bytes
(encode → decode = input), and `tests/golden` holds the reference-recorded cases of §8.

Also run the ported upstream tests (`cargo xtask uutils-tests basenc`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `basenc --base64 {corpus:random-1mib}x100 > /dev/null`
- `basenc --base32 {corpus:random-1mib}x100 > /dev/null`
- `basenc --base2msbf {corpus:random-1mib}x10 > /dev/null`
- `basenc --base16 -d` of the base16 of `random-1mib`x10 (generate it in the bench row's setup)
- extras: `--ascii85`, `--base85`, `--base91` over `random-1mib`x10: absolute, recorded (no GNU baseline), RSS bounded

## 11. Allowed extra dependencies

- `data-encoding` (uucore's; the RFC 4648 encodings and base2)
- `z85` if uucore uses it at the pin; Ascii85, base85 and base91 are written in the applet (small, no crate)
- `num-bigint` (`=0.4.8`, the version already in Cargo.lock) for `--base58`/`--base36` (§7.9; owner 2026-12-05)

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU & uutils compatibility (all upstream tests ported or excluded) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
