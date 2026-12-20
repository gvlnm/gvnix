// basE91 — a gvnix extra (spec card §2.1), not GNU's: `basenc` has no such type. The
// reference is Ton Hospel's/the basE91 project's algorithm (Henke's site, the reference C
// `basE91_encode`/`basE91_decode`; the Python package at
// https://pypi.org/project/base91/ is a straight port of it, and its published vectors are
// the ones `tests/ref/encodings.py` checks). The shape:
//
// * Encode: bytes go into a bit queue; whenever it holds more than 13 bits, take 13 bits if
//   their value is above 88, else take 14 (the 14th bit being the queue's bit 13). Each take
//   emits two symbols, value % 91 and value / 91. The final queue emits one symbol, or two
//   when it holds more than 7 bits or its value is above 90.
// * Decode: two symbols make a value (second × 91 + first); the same 13/14-bit rule takes
//   bits out of it and bytes come out while more than 7 bits remain; a dangling symbol at end
//   of input emits its one byte.
//
// uucore has no basE91 code at all; the 94 printable symbols (0x21..0x7E minus `-`, `'` and
// `\`) are the alphabet Henke's reference prints, and the vectors below are the published
// ones (`foobar` → `dr/2s)uC`, …), checked by `tests/ref/encodings.py`.
//
// Differences from the Python port, both deliberate: garbage is an error (GNU's
// `basenc: invalid input` after the decodable prefix — the bytes decoded before the garbage
// are written), not skipped; with `-i` it is dropped like everywhere else. Newlines are
// skipped always, as in the other decoders here.

use crate::upstream::base_common::{self, Codec, Halt, finish_newline, wrap_write};

/// Henke's basE91 alphabet: the 94 printable ASCII characters except `-`, `'` and `\`.
pub const BASE91: &[u8] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!#$%&()*+,./:;<=>?@[]^_`{|}~\"";

/// `--base91` encoding.
pub struct Base91Encoder {
    wrap: usize,
    col: usize,
    queue: u32, // bits not yet emitted: < 22 (7 held + 14 taken at most)
    nbits: u32,
    out: Vec<u8>, // scratch: this chunk's symbols
}

impl Base91Encoder {
    /// `wrap == 0` means no line wrapping.
    pub fn new(wrap: usize) -> Base91Encoder {
        Base91Encoder {
            wrap,
            col: 0,
            queue: 0,
            nbits: 0,
            out: Vec::new(),
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        for &b in chunk {
            self.queue |= (b as u32) << self.nbits;
            self.nbits += 8;
            while self.nbits > 13 {
                let mut v = self.queue & 8191;
                if v > 88 {
                    self.queue >>= 13;
                    self.nbits -= 13;
                } else {
                    v = self.queue & 16383; // the 14th bit: bit 13 of the queue
                    self.queue >>= 14;
                    self.nbits -= 14;
                }
                self.out.push(BASE91[(v % 91) as usize]);
                self.out.push(BASE91[(v / 91) as usize]);
            }
        }
        if self.out.is_empty() {
            return Ok(());
        }
        let out = std::mem::take(&mut self.out);
        wrap_write(&mut self.col, self.wrap, &out, sink)
    }

    /// End of input: the final queue, then the closing newline.
    pub fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        if self.nbits > 0 {
            let v = self.queue;
            let mut tail = [0u8; 2];
            let mut n = 1;
            tail[0] = BASE91[(v % 91) as usize];
            if self.nbits > 7 || v > 90 {
                tail[1] = BASE91[(v / 91) as usize];
                n = 2;
            }
            wrap_write(&mut self.col, self.wrap, &tail[..n], sink)?;
        }
        finish_newline(self.wrap, &mut self.col, sink)
    }
}

/// `--base91` decoding.
///
/// `[fresh]`, the Python port's `decode` (Henke's reference C): two symbols per value, the
/// same 13/14-bit rule, bytes while more than 7 bits remain, one byte from a dangling symbol
/// at end of input. `[adapted]` garbage fails at once — the bytes decoded before it stay
/// written — instead of being skipped; with `-i` it is dropped.
pub struct Base91Decoder {
    ignore_garbage: bool,
    val: [u8; 256], // alphabet index of each byte, 255 outside
    /// The pending symbol of the pair being assembled: `None` when none.
    pending: Option<u8>,
    queue: u32,
    nbits: u32,
    out: Vec<u8>, // scratch: one byte at a time
}

impl Base91Decoder {
    pub fn new(ignore_garbage: bool) -> Base91Decoder {
        let mut val = [255u8; 256];
        for (i, &b) in BASE91.iter().enumerate() {
            val[usize::from(b)] = i as u8;
        }
        Base91Decoder {
            ignore_garbage,
            val,
            pending: None,
            queue: 0,
            nbits: 0,
            out: vec![0; 1],
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        for &b in chunk {
            if b == b'\n' {
                continue; // newlines are skipped, as in the other decoders
            }
            let c = self.val[usize::from(b)];
            if c == 255 {
                if self.ignore_garbage {
                    continue;
                }
                return Err(Halt::Invalid); // the bytes decoded so far stay written
            }
            match self.pending.take() {
                None => self.pending = Some(c),
                Some(p) => {
                    let v = u32::from(p) + u32::from(c) * 91;
                    self.queue |= v << self.nbits;
                    self.nbits += if (v & 8191) > 88 { 13 } else { 14 };
                    while self.nbits > 7 {
                        self.out[0] = (self.queue & 255) as u8;
                        self.queue >>= 8;
                        self.nbits -= 8;
                        if !sink.write(&self.out) {
                            return Err(Halt::Stop);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// End of input: a dangling symbol emits its one byte (the Python port's `if v + 1`).
    pub fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        if let Some(v) = self.pending.take() {
            self.out[0] = ((self.queue | (u32::from(v) << self.nbits)) & 255) as u8;
            if !sink.write(&self.out) {
                return Err(Halt::Stop);
            }
        }
        Ok(())
    }
}

impl Codec for Base91Encoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Base91Encoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Base91Encoder::finish(self, sink)
    }
}

impl Codec for Base91Decoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Base91Decoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Base91Decoder::finish(self, sink)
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

    fn dec(
        make: fn(bool) -> Box<dyn Codec>,
        data: &[u8],
        ig: bool,
        chunk: usize,
    ) -> (Vec<u8>, bool) {
        let mut d = make(ig);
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

    fn b91e(wrap: usize) -> Box<dyn Codec> {
        Box::new(Base91Encoder::new(wrap))
    }
    fn b91d(ig: bool) -> Box<dyn Codec> {
        Box::new(Base91Decoder::new(ig))
    }

    /// Henke's published vectors (the ones `tests/ref/encodings.py` checks too), plus the
    /// empty input.
    #[test]
    fn published_vectors() {
        for (input, want) in [
            ("foobar".as_bytes(), "dr/2s)uC".as_bytes()),
            (b"f", "LB".as_bytes()),
            (b"fo", "drD".as_bytes()),
            (b"foo", "dr.J".as_bytes()),
            (b"foob", "dr/2Y".as_bytes()),
            (b"fooba", "dr/2s)A".as_bytes()),
            (b"", "".as_bytes()),
        ] {
            let (got, ok) = enc(b91e, 76, input, usize::MAX);
            assert!(ok);
            assert_eq!(&got[..got.len().saturating_sub(1)], want, "{input:?}"); // minus the newline
        }
        // `TPwJh>Io2Tv!lE` for "hello world" (the Python package).
        assert_eq!(
            enc(b91e, 76, b"hello world", usize::MAX).0,
            b"TPwJh>Io2Tv!lE\n"
        );
        // Decoding them back.
        for (text, want) in [
            ("dr/2s)uC".as_bytes(), "foobar".as_bytes()),
            (b"LB", b"f"),
            (b"drD", b"fo"),
            (b"", b""),
        ] {
            assert_eq!(dec(b91d, text, false, usize::MAX), (want.to_vec(), true));
        }
    }

    /// The chunk boundaries must not be visible, and the round trip must hold.
    #[test]
    fn round_trips_do_not_depend_on_the_chunk_boundaries() {
        let data: Vec<u8> = (0u32..300).map(|i| (i * 29 + i / 9) as u8).collect();
        for wrap in [0, 1, 11, 76, 1000] {
            for chunk in [1, 2, 3, 5, 17, 999] {
                let (encoded, ok) = enc(b91e, wrap, &data, chunk);
                assert!(ok, "wrap {wrap}, {chunk}-byte chunks");
                let want = dec(b91d, &encoded, false, usize::MAX);
                assert_eq!(want.0, data, "wrap {wrap}, {chunk}-byte chunks");
                assert!(want.1);
                for dchunk in [1, 3, 7, 999] {
                    assert_eq!(dec(b91d, &encoded, false, dchunk), want);
                }
            }
        }
        // Newlines in the encoded text are skipped; a character outside the alphabet fails
        // after the pairs decoded so far (`'` is outside; `!` is symbol 62, not garbage).
        assert_eq!(
            dec(b91d, b"dr/2s)uC", false, usize::MAX),
            (b"foobar".to_vec(), true)
        );
        assert_eq!(
            dec(b91d, b"dr/2s)u'", false, usize::MAX),
            (b"foob".to_vec(), false)
        );
        // With `-i` the garbage is dropped; the dangling `u` emits its one byte (`dr/2s)u`
        // is the encoding of `fooba`, the `C` of `foobar` having been the eighth symbol).
        assert_eq!(
            dec(b91d, b"dr/2s)u'", true, usize::MAX),
            (b"fooba".to_vec(), true)
        );
    }

    /// A deterministic generator (xorshift64*, the one `bignum.rs` uses), so failures
    /// reproduce; no new dependency (spec card §9 asks for a seeded generator).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
    }

    /// Spec card §9 (job 224): a unit test per extra round-trips 1000 random inputs of
    /// 0..300 bytes (encode → decode = the input). basE91 round-trips exactly (Henke's
    /// algorithm is bijective on the alphabet); the previous test pinned one vector.
    #[test]
    fn round_trips_1000_random_inputs() {
        let mut r = Rng(0x0b91_9100_0002_2400 + 224);
        for round in 0..1000 {
            let len = (r.next() % 301) as usize;
            let mut input = Vec::with_capacity(len);
            for _ in 0..len {
                input.push(r.next() as u8);
            }
            // wrap 76 (the default), fed in 13-byte chunks.
            let (encoded, ok) = enc(b91e, 76, &input, 13);
            assert!(ok, "round {round} (len {len}): encode failed");
            let (decoded, ok) = dec(b91d, &encoded, false, usize::MAX);
            assert!(ok, "round {round} (len {len}): decode failed");
            assert_eq!(decoded, input, "round {round}, len {len}");
        }
    }
}
