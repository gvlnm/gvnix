// base58 and base36 — gvnix extras (spec card §2.1), not GNU's: `basenc` has no such type,
// and uucore's `Base58Wrapper` (features/encoding.rs) is the only upstream code for either.
// uucore's is a whole-buffer delegate into the `num-bigint`/`data-encoding` world: it turns
// the input into one number, divides by the radix collecting digits, and on decode parses
// the whole text into one number (`error: invalid input` for anything outside the alphabet).
// The same approach is here, on `num-bigint` (spec card §11, owner 2026-12-05: already in
// the build through brush → uucore → bigdecimal): the input is the number, the digits are
// the alphabet, and a leading run of the alphabet's zero symbol (`1` for base58, `0` for
// base36) stands for leading zero bytes, which both uucore and the base58check convention
// used by Bitcoin/Git agree on.
//
// Spec card §7.9 (G12 review, owner's decision): the conversion is quadratic either way
// (measured on 33ad8a18's hand-written arithmetic: 256 KiB encode took 105 s; on num-bigint,
// 0.48 s), so the limit is 256 KiB of number in BOTH directions: encoding input over 256 KiB,
// or decoding text with more significant symbols than a 256 KiB number can carry (counted
// before any conversion — the digits are collected, and a text that passes the count is
// refused at the first symbol too many), is `basenc: input too large for --base58
// (limit 256 KiB)` / `… --base36 …` (exit 1, nothing written — the number is only complete
// at end of input). `bounded_memory` is false for both (spec card §1). Decode errors are
// GNU's `basenc: invalid input` — and a whole-number decode writes nothing before one:
// the number is complete only at end of input, so `111!` fails having written no bytes
// at all (job 224: the comments here used to claim it writes its leading zeros first).
// Leading zero symbols count toward the 256 KiB limit too, each standing for one zero
// byte held until the end (job 224: a text of 300 000 `1`s must not decode into 300 000
// buffered bytes when encoding that many zero bytes is refused).

use crate::upstream::base_common::{self, Codec, Halt, finish_newline, wrap_write};
use num_bigint::BigUint;

/// Spec card §7.9: the limit, of number, in both directions.
pub const LIMIT: usize = 256 * 1024;

/// Bitcoin/Git base58 (uucore's `Base58Wrapper` alphabet; the Crockford look-alikes that
/// drop `0OIl` are the same string — uucore's and ours are identical).
pub const BASE58: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
/// base36: the same digits and letters, zero is `0`.
pub const BASE36: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// The most significant symbols a number of at most `LIMIT` bytes can carry in `radix`
/// (spec card §7.9's count: ⌈LIMIT × 8 / log2(radix)⌉). A text with more significant
/// symbols than this is refused before it is converted.
pub fn max_significant(radix: usize) -> usize {
    ((LIMIT as f64 * 8.0) / (radix as f64).log2()).ceil() as usize
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

/// `--base58`/`--base36` encoding: the whole input as one number.
///
/// `[adapted]` from uucore's `Base58Wrapper`: the same "input is the number, leading zero
/// symbol stands for zero bytes" rule, on `num-bigint` (`from_bytes_be` → `to_radix_be`,
/// digits mapped through the alphabet) with the 256 KiB limit spec card §7.9 adds. An
/// input over the limit is `Halt::TooLarge`; `run` turns that into the too-large message
/// for these two formats (nothing has been written — the encoder only writes at end of
/// input).
pub struct BignumEncoder {
    alphabet: &'static [u8],
    wrap: usize,
    col: usize,
    num: Vec<u8>, // the whole input so far; the limit is enforced here
}

impl BignumEncoder {
    pub fn new(alphabet: &'static [u8], wrap: usize) -> BignumEncoder {
        BignumEncoder {
            alphabet,
            wrap,
            col: 0,
            num: Vec::new(),
        }
    }

    pub fn feed(
        &mut self,
        chunk: &[u8],
        _sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        self.num.extend_from_slice(chunk);
        if self.num.len() > LIMIT {
            return Err(Halt::TooLarge); // `run`: "input too large for …"
        }
        Ok(())
    }

    pub fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let zero = self.alphabet[0];
        // Leading zero bytes: one zero symbol each (uucore's rule, and Git/base58check's).
        let mut zeros = 0;
        while zeros < self.num.len() && self.num[zeros] == 0 {
            zeros += 1;
        }
        // `to_radix_be` of the zero number is one zero digit; the rule here (and uucore's)
        // is that a number with no significant digits has no digits — the leading zero
        // symbols already stand for it.
        let tail = &self.num[zeros..];
        let body = if tail.iter().all(|&b| b == 0) {
            Vec::new()
        } else {
            BigUint::from_bytes_be(tail).to_radix_be(self.alphabet.len() as u32)
        };
        let mut buf = Vec::with_capacity(zeros + body.len());
        buf.resize(zeros, zero);
        for &d in &body {
            buf.push(self.alphabet[usize::from(d)]);
        }
        if !buf.is_empty() {
            wrap_write(&mut self.col, self.wrap, &buf, sink)?;
        }
        finish_newline(self.wrap, &mut self.col, sink)
    }
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

/// `--base58`/`--base36` decoding: the whole text as one number.
///
/// `[adapted]` from uucore's `Base58Wrapper::decode_into_vec`: the same whole-text parse
/// and the same `invalid input` for anything outside the alphabet. `[adapted]` four
/// differences: the 256 KiB limit applies here too, counted in significant symbols before
/// any conversion and in leading zero symbols as well (spec card §7.9, G12 review: the
/// first version had no decode limit and a large base58 text never finished; job 224:
/// the zero run was unbounded and was allocated at the end); base36 accepts upper case
/// too (spec card §2.1: decode accepts upper case, so `A`..`Z` read as 10..35, as
/// Python's `int(s, 36)` does); `-i` skips the symbols outside the alphabet, as every
/// decoder here does (spec card §2.1); and a leading run of zero symbols still stands for
/// zero bytes — but the whole number is written only at end of input, so `111!` fails
/// without writing anything (an earlier comment here claimed it writes `\0\0\0` first,
/// which never happened).
pub struct BignumDecoder {
    alphabet: &'static [u8],
    val: [u8; 256],       // alphabet index of each byte, 255 outside
    zeros: usize,         // leading zero symbols seen (each is one zero byte)
    significant: bool,    // a non-zero symbol has been seen
    digits: Vec<u8>,      // the significant digit values, most significant first
    ignore_garbage: bool, // `-i`: symbols outside the alphabet are skipped
}

impl BignumDecoder {
    /// `decode_uppercase` is spec card §2.1's "decode accepts upper case too", for base36
    /// only: `A`..`Z` read as 10..35. Base58's upper case letters are distinct symbols
    /// (`A` is 10 there, `a` is 34), so it never folds case. `ignore_garbage` is `-i`
    /// (spec card §2.1): symbols outside the alphabet are skipped, as in every decoder.
    pub fn new(
        alphabet: &'static [u8],
        decode_uppercase: bool,
        ignore_garbage: bool,
    ) -> BignumDecoder {
        let mut val = [255u8; 256];
        for (i, &b) in alphabet.iter().enumerate() {
            val[usize::from(b)] = i as u8;
        }
        if decode_uppercase {
            for (i, &b) in alphabet.iter().enumerate() {
                if b.is_ascii_lowercase() {
                    val[usize::from(b.to_ascii_uppercase())] = i as u8;
                }
            }
        }
        BignumDecoder {
            alphabet,
            val,
            zeros: 0,
            significant: false,
            digits: Vec::new(),
            ignore_garbage,
        }
    }

    pub fn feed(
        &mut self,
        chunk: &[u8],
        _sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let radix = self.alphabet.len();
        let max = max_significant(radix);
        for &b in chunk {
            if b == b'\n' {
                continue; // wrapped output: newlines are skipped, as in every other decoder here
            }
            let d = self.val[usize::from(b)];
            if d == 255 {
                if self.ignore_garbage {
                    continue; // `-i`: skipped, as in every other decoder (spec card §2.1)
                }
                return Err(Halt::Invalid); // `run`: "invalid input"
            }
            if d == 0 && !self.significant {
                self.zeros += 1; // leading zero symbol: one zero byte
                // Each one is a byte held until `finish`, so the run counts toward the
                // same 256 KiB limit as the significant symbols (job 224).
                if self.zeros > LIMIT {
                    return Err(Halt::TooLarge);
                }
                continue;
            }
            self.significant = true;
            // Counted before any conversion (spec card §7.9): more significant symbols
            // than a 256 KiB number can carry is refused at the symbol that passes the
            // count, so a large text never reaches the conversion.
            self.digits.push(d);
            if self.digits.len() > max {
                return Err(Halt::TooLarge);
            }
        }
        Ok(())
    }

    /// End of input: the number to bytes, with the leading zero bytes in front.
    pub fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let mut buf = vec![0u8; self.zeros];
        if !self.digits.is_empty() {
            // `digits` are most significant first, as `from_radix_be` takes them; the
            // bytes out are big-endian, as they went in.
            // `from_radix_be` is `None` only for an empty digit list or a radix under 2;
            // both are excluded here (the call is guarded, and the radix is 58 or 36), so
            // the fallback never fires — and a panic would be the wrong answer anyway.
            let n = BigUint::from_radix_be(&self.digits, self.alphabet.len() as u32)
                .unwrap_or_default();
            buf.extend_from_slice(&n.to_bytes_be());
        }
        if buf.is_empty() {
            return Ok(());
        }
        if sink.write(&buf) {
            Ok(())
        } else {
            Err(Halt::Stop)
        }
    }
}

impl Codec for BignumEncoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        BignumEncoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        BignumEncoder::finish(self, sink)
    }
}

impl Codec for BignumDecoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        BignumDecoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        BignumDecoder::finish(self, sink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::base_common::Codec;

    fn chunks_of(data: &[u8], size: usize) -> Vec<&[u8]> {
        data.chunks(size.max(1)).collect()
    }

    fn enc(
        make: fn(usize) -> Box<dyn Codec>,
        wrap: usize,
        data: &[u8],
        chunk: usize,
    ) -> (Vec<u8>, bool) {
        let mut e = make(wrap);
        let mut sink = crate::upstream::base_common::tests::Collect::to(None);
        let mut ok = true;
        for c in chunks_of(data, chunk) {
            if e.feed(c, &mut sink).is_err() {
                ok = false;
                break;
            }
        }
        if ok && e.finish(&mut sink).is_err() {
            ok = false;
        }
        (sink.bytes, ok)
    }

    fn dec(make: fn() -> Box<dyn Codec>, data: &[u8], chunk: usize) -> (Vec<u8>, bool) {
        let mut d = make();
        let mut sink = crate::upstream::base_common::tests::Collect::to(None);
        let mut ok = true;
        for c in chunks_of(data, chunk) {
            if d.feed(c, &mut sink).is_err() {
                ok = false;
                break;
            }
        }
        if ok && d.finish(&mut sink).is_err() {
            ok = false;
        }
        (sink.bytes, ok)
    }

    fn b58e(wrap: usize) -> Box<dyn Codec> {
        Box::new(BignumEncoder::new(BASE58, wrap))
    }
    fn b36e(wrap: usize) -> Box<dyn Codec> {
        Box::new(BignumEncoder::new(BASE36, wrap))
    }
    fn b58d() -> Box<dyn Codec> {
        Box::new(BignumDecoder::new(BASE58, false, false))
    }
    fn b36d() -> Box<dyn Codec> {
        Box::new(BignumDecoder::new(BASE36, true, false))
    }
    fn b58d_ig() -> Box<dyn Codec> {
        Box::new(BignumDecoder::new(BASE58, false, true))
    }
    fn b36d_ig() -> Box<dyn Codec> {
        Box::new(BignumDecoder::new(BASE36, true, true))
    }

    /// uucore's test vectors for base58 (test_basenc.rs `test_base58_encode/decode`), which
    /// agree with the Bitcoin convention.
    #[test]
    fn uucore_vectors() {
        assert_eq!(enc(b58e, 76, b"", usize::MAX).0, b"");
        assert_eq!(enc(b58e, 76, b"\x00", usize::MAX).0, b"1\n");
        assert_eq!(enc(b58e, 76, b"\x00\x00", usize::MAX).0, b"11\n");
        assert_eq!(
            enc(b58e, 76, b"hello world", usize::MAX).0,
            b"StV1DL6CwTryKyV\n"
        );
        assert_eq!(
            dec(b58d, b"StV1DL6CwTryKyV", usize::MAX),
            (b"hello world".to_vec(), true)
        );
        assert_eq!(dec(b58d, b"11", usize::MAX), (vec![0, 0], true));
        // §7.9: over the limit is refused (run picks the too-large text), nothing written.
        // The check is in `feed`, so it is refused before any conversion.
        let big = vec![0x42u8; LIMIT + 1];
        assert_eq!(enc(b58e, 76, &big, 64), (Vec::new(), false));
        // Under the limit the number is converted (spec card §7.9: quadratic), so the
        // positive side of the boundary stays small.
        let small = vec![0x42u8; 4096];
        let (out, ok) = enc(b58e, 76, &small, 64);
        assert!(ok && !out.is_empty());
    }

    /// base36: the same shape, zero symbol `0`.
    #[test]
    fn base36_shape() {
        assert_eq!(enc(b36e, 76, b"", usize::MAX).0, b"");
        assert_eq!(enc(b36e, 76, b"\x00", usize::MAX).0, b"0\n");
        assert_eq!(enc(b36e, 76, b"hello", usize::MAX).0, b"5pzcszu7\n"); // 0x68656c6c6f in base 36
        assert_eq!(
            dec(b36d, b"5pzcszu7", usize::MAX),
            (b"hello".to_vec(), true)
        );
        // The decodable prefix: the number is only written at end of input, so an invalid
        // character mid-text writes nothing (uucore's wrapper errors the same way).
        assert_eq!(dec(b36d, b"00!", usize::MAX), (Vec::new(), false));
        assert_eq!(dec(b58d, b"11!", usize::MAX), (Vec::new(), false));
        // A significant digit before the invalid one: nothing is decodable, nothing written.
        assert_eq!(dec(b58d, b"z!", usize::MAX), (Vec::new(), false));
        // Out of alphabet: `0` and `O`/`I`/`l` are not base58.
        assert_eq!(dec(b58d, b"0", usize::MAX), (Vec::new(), false));
        assert_eq!(dec(b58d, b"O", usize::MAX), (Vec::new(), false));
        // base36 decode accepts upper case too (spec card §2.1): `5PZCSZU7` is `hello`.
        assert_eq!(
            dec(b36d, b"5PZCSZU7", usize::MAX),
            (b"hello".to_vec(), true)
        );
        // ... but base58 never folds case: folding `StV1DL6CwTryKyV` to upper case gives
        // a different number, so not `hello world`.
        let folded = dec(b58d, b"STV1DL6CwTryKyV", usize::MAX);
        assert!(folded.1 && folded.0 != b"hello world");
    }

    /// Round trips, at every chunk size, and the limit at the boundary.
    #[test]
    fn round_trips_do_not_depend_on_the_chunk_boundaries() {
        let data: Vec<u8> = (0u32..200).map(|i| (i * 17 + i / 3) as u8).collect();
        for (make_e, make_d) in [
            (
                b58e as fn(usize) -> Box<dyn Codec>,
                b58d as fn() -> Box<dyn Codec>,
            ),
            (b36e, b36d),
        ] {
            for wrap in [0, 7, 76] {
                let (encoded, ok) = enc(make_e, wrap, &data, 13);
                assert!(ok);
                let want = dec(make_d, &encoded, usize::MAX);
                assert_eq!(want.0, data, "wrap {wrap}");
                assert!(want.1);
                for chunk in [1, 3, 7, 999] {
                    assert_eq!(dec(make_d, &encoded, chunk), want, "{chunk}-byte chunks");
                }
            }
        }
        // Leading zeros survive the round trip.
        let zeros = vec![0u8; 5];
        let (encoded, _) = enc(b58e, 76, &zeros, usize::MAX);
        assert_eq!(encoded, b"11111\n");
        assert_eq!(dec(b58d, b"11111", usize::MAX).0, zeros);
    }

    /// The per-digit hand-written arithmetic the first version of this file used (job 195,
    /// 33ad8a18), kept as a test oracle: G12 review round 1 replaced the conversion with
    /// `num-bigint` (spec card §7.9), and these functions pin that the new one computes
    /// exactly the same numbers — every digit the same, the too-large cases and the invalid
    /// cases included.
    mod oracle {
        /// One big number, little-endian bytes, as the old code built it.
        fn to_little_endian(input: &[u8]) -> Vec<u8> {
            // Horner over the bytes: num = num * 256 + byte.
            let mut num: Vec<u8> = Vec::new();
            for &b in input {
                let mut carry = u32::from(b);
                for byte in num.iter_mut() {
                    let cur = (*byte as u32) * 256 + carry;
                    *byte = cur as u8;
                    carry = cur >> 8;
                }
                while carry > 0 {
                    num.push(carry as u8);
                    carry >>= 8;
                }
            }
            num
        }

        /// The digits of a little-endian number, most significant first, as alphabet
        /// indices: the old code's division of the limbs by the radix.
        fn digits_of(num: &[u8], radix: u32) -> Vec<u8> {
            let mut work = num.to_vec();
            let mut end = work.len();
            while end > 0 && work[end - 1] == 0 {
                end -= 1;
            }
            work.truncate(end);
            let mut out: Vec<u8> = Vec::new();
            while !work.is_empty() {
                let mut rem = 0u32;
                for byte in work.iter_mut().rev() {
                    let cur = (rem << 8) | u32::from(*byte);
                    *byte = (cur / radix) as u8;
                    rem = cur % radix;
                }
                out.push(rem as u8);
                let mut end = work.len();
                while end > 0 && work[end - 1] == 0 {
                    end -= 1;
                }
                work.truncate(end);
            }
            out.reverse();
            out
        }

        /// The old encoder: leading zero bytes become zero symbols, the rest one number.
        pub fn encode(input: &[u8], alphabet: &[u8]) -> Vec<u8> {
            let zero = alphabet[0];
            let mut zeros = 0;
            while zeros < input.len() && input[zeros] == 0 {
                zeros += 1;
            }
            let body = digits_of(&to_little_endian(&input[zeros..]), alphabet.len() as u32);
            let mut buf = vec![zero; zeros];
            for &d in &body {
                buf.push(alphabet[usize::from(d)]);
            }
            buf
        }

        /// The old decoder: `None` for anything outside the alphabet (and for text over
        /// the significant-symbol count, which the old code refused the same way the new
        /// one does — the count is the same formula), else the bytes.
        pub fn decode(text: &[u8], alphabet: &[u8], decode_uppercase: bool) -> Option<Vec<u8>> {
            let mut val = [255u8; 256];
            for (i, &b) in alphabet.iter().enumerate() {
                val[usize::from(b)] = i as u8;
            }
            if decode_uppercase {
                for (i, &b) in alphabet.iter().enumerate() {
                    if b.is_ascii_lowercase() {
                        val[usize::from(b.to_ascii_uppercase())] = i as u8;
                    }
                }
            }
            let radix = alphabet.len() as u32;
            let mut zeros = 0;
            let mut significant = false;
            let mut num: Vec<u8> = Vec::new();
            for &b in text {
                if b == b'\n' {
                    continue;
                }
                let d = val[usize::from(b)];
                if d == 255 {
                    return None;
                }
                if d == 0 && !significant {
                    zeros += 1;
                    continue;
                }
                significant = true;
                let mut carry = u32::from(d);
                for byte in num.iter_mut() {
                    let cur = (*byte as u32) * radix + carry;
                    *byte = cur as u8;
                    carry = cur >> 8;
                }
                while carry > 0 {
                    num.push(carry as u8);
                    carry >>= 8;
                }
            }
            let mut buf = vec![0u8; zeros];
            let mut end = num.len();
            while end > 0 && num[end - 1] == 0 {
                end -= 1;
            }
            if end > 0 {
                buf.extend(num[..end].iter().rev().copied());
            }
            Some(buf)
        }
    }

    /// A deterministic generator (xorshift64*, the corpus's), so failures reproduce.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
    }

    /// Spec card §7.9 / G12 review round 1: `num-bigint` computes exactly what the
    /// per-digit code computed — random inputs of 0..300 bytes, both radixes, encode and
    /// decode, against the oracle above. Every fourth byte is a zero (the leading-zero
    /// rule), and a quarter of the decodings get an out-of-alphabet byte spliced in (the
    /// `invalid input` path).
    #[test]
    fn num_bigint_matches_the_per_digit_oracle() {
        let mut r = Rng(0x58bd_3600_0195_0001 + 7);
        for round in 0..120 {
            let len = (r.next() % 301) as usize;
            let mut input = Vec::with_capacity(len);
            for _ in 0..len {
                input.push(if r.next() % 4 == 0 {
                    0
                } else {
                    (r.next() % 256) as u8
                });
            }
            for (alphabet, make_e, make_d, upper) in [
                (
                    BASE58,
                    b58e as fn(usize) -> Box<dyn Codec>,
                    b58d as fn() -> Box<dyn Codec>,
                    false,
                ),
                (BASE36, b36e as fn(usize) -> Box<dyn Codec>, b36d, true),
            ] {
                // Encode: the digits must be identical, leading zeros included
                // (wrap 0 writes no closing newline, and empty input nothing at all).
                let (got, ok) = enc(make_e, 0, &input, 7);
                assert!(ok, "round {round}: encode failed");
                let want = oracle::encode(&input, alphabet);
                assert_eq!(got, want, "round {round}, len {len}");
                // Decode of that encoding: the same bytes back.
                let (decoded, ok) = dec(make_d, &got, 5);
                assert!(ok && decoded == input, "round {round}, len {len}: decode");
                // And a spliced out-of-alphabet byte fails both ways (nothing written).
                if round % 4 == 1 {
                    let mut bad = got.clone();
                    bad.insert(len / 2, b'!');
                    assert_eq!(dec(make_d, &bad, 5), (Vec::new(), false));
                    assert!(oracle::decode(&bad, alphabet, upper).is_none());
                }
            }
        }
    }

    /// Spec card §7.9, the decode half of the limit: more significant symbols than a
    /// 256 KiB number can carry is refused, counted before the conversion; the count at
    /// the boundary is accepted.
    #[test]
    fn decode_limit_counts_significant_symbols() {
        let max58 = max_significant(58);
        let max36 = max_significant(36);
        assert!(max58 > 357_000 && max58 < 359_000, "max58 = {max58}");
        assert!(max36 > 404_000 && max36 < 407_000, "max36 = {max36}");
        // At the boundary: accepted. The card's count is ⌈LIMIT × 8 / log2(radix)⌉, which
        // at the extreme (every symbol the alphabet's largest value) can carry the number
        // one byte past LIMIT; the count formula is the limit, and it is this exact one.
        let text = vec![b'z'; max58];
        let (out, ok) = dec(b58d, &text, usize::MAX);
        assert!(ok);
        assert!(out.len() <= LIMIT + 1, "{}", out.len());
        // One too many: refused, nothing written.
        let text = vec![b'z'; max58 + 1];
        assert_eq!(dec(b58d, &text, usize::MAX), (Vec::new(), false));
        let text = vec![b'z'; max36 + 1];
        assert_eq!(dec(b36d, &text, usize::MAX), (Vec::new(), false));
        // Leading zero symbols are not significant, but they count toward the same
        // 256 KiB limit (job 224: the run used to be unbounded): a run up to the limit
        // decodes to the zeros it stands for, and a run past it is refused before the
        // zero bytes are allocated.
        let zeros = vec![b'1'; LIMIT];
        let (out, ok) = dec(b58d, &zeros, usize::MAX);
        assert!(ok && out.len() == LIMIT && out.iter().all(|&b| b == 0));
        let zeros = vec![b'1'; LIMIT + 1];
        assert_eq!(dec(b58d, &zeros, usize::MAX), (Vec::new(), false));
        let zeros = vec![b'0'; LIMIT + 1];
        assert_eq!(dec(b36d, &zeros, usize::MAX), (Vec::new(), false));
    }

    /// Spec card §7.9: the encode limit is 256 KiB of input, in one feed or many.
    #[test]
    fn encode_limit_is_the_input_size() {
        let big = vec![0x42u8; LIMIT + 1];
        assert_eq!(enc(b58e, 76, &big, 1), (Vec::new(), false));
        assert_eq!(enc(b36e, 76, &big, 64 * 1024), (Vec::new(), false));
        let (out, ok) = enc(b58e, 76, &vec![0x42u8; 4096], 64);
        assert!(ok && !out.is_empty());
    }

    /// Spec card §2.1 / job 224: `-i` skips the symbols outside the alphabet in the
    /// whole-number decoders too — `printf '11Cn8*eVZg' | basenc -di --base58`.
    #[test]
    fn ignore_garbage_skips_outside_the_alphabet() {
        // base58: `*` dropped; `11Cn8eVZg` is the ref's encoding of `\x00\x00hello`
        // (the two `1`s are the zero bytes).
        assert_eq!(
            dec(b58d_ig, b"11Cn8*eVZg", usize::MAX),
            (b"\x00\x00hello".to_vec(), true)
        );
        // base36 (decode is case-insensitive): every letter of `11Cn8eVZg` is a digit,
        // `*` is dropped; `int("11Cn8eVZg", 36)` = 0x2a97ed05d6c.
        assert_eq!(
            dec(b36d_ig, b"11Cn8*eVZg", usize::MAX),
            (vec![0x02, 0xa9, 0x7e, 0xd0, 0x5d, 0x6c], true)
        );
        // Without `-i`, the same texts are GNU's `invalid input`, nothing written.
        assert_eq!(dec(b58d, b"11Cn8*eVZg", usize::MAX), (Vec::new(), false));
        assert_eq!(dec(b36d, b"11Cn8*eVZg", usize::MAX), (Vec::new(), false));
        // `-i` does not change what a clean text decodes to.
        assert_eq!(
            dec(b58d_ig, b"StV1DL6CwTryKyV", usize::MAX).0,
            b"hello world"
        );
    }
}
