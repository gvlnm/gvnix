// ZeroMQ Z85, Adobe Ascii85 and RFC 1924 base85 — the three positional base-85 family
// encodings spec card §2 adds to GNU's eight (`--z85` is GNU's; `--ascii85` and `--base85`
// are gvnix extras).
//
// `[fresh]` (08 §1.1 approach 4): `--z85` is transcribed from GNU coreutils 9.4
// `src/basenc.c` (`z85_encode`, `z85_decode_ctx`, `isz85`, `z85_encoding`/`z85_decoding`),
// every rule measured against the pinned binary. uucore's `Z85Wrapper` delegates to the
// `z85` crate whole-buffer with no streaming and no group rules of its own (and its alphabet
// string is the same 85 symbols); spec card §11 allows the crate but not requiring it, and
// the arithmetic here is the same positional base-85 the crate does. Ascii85 and base85 have
// no uutils code at all; their rules are the ones the spec card's reference commands
// (Python's `base64.a85encode/a85decode/b85encode/b85decode`) produce, measured against
// Python 3.10 before being written down (see NOTES.md).

use crate::upstream::base_common::{
    self, Codec, Halt, alphabet_lookup, finish_newline, wrap_write,
};

/// The standard Z85 alphabet (GNU's `z85_encoding[85]`; `'='` is symbol 66).
pub const Z85: &[u8] =
    b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ.-:+=^!/*?&<>()[]{}@%$#";

/// RFC 1924 (spec card §2.1: Git's binary patches).
pub const BASE85: &[u8] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz!#$%&()*+-;<=>?@^_`{|}~";

/// GNU's `ENC_BLOCKSIZE`: `z85_encode` reports a bad length from inside the block encode,
/// so the block's output is lost while earlier blocks were already written. Matching that
/// means encoding in the same blocks (spec card §7.4: for any input under one block, a bad
/// length writes nothing at all).
const Z85_BLOCK: usize = 1024 * 3 * 10;

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

/// `--z85` encoding: four bytes to five symbols, in GNU's blocks.
pub struct Z85Encoder {
    wrap: usize,
    col: usize,
    pending: Vec<u8>, // input not yet encoded into a block; a multiple-of-4 take per block
    enc: Vec<u8>,     // scratch: one block's symbols
}

impl Z85Encoder {
    /// `wrap == 0` means no line wrapping.
    pub fn new(wrap: usize) -> Z85Encoder {
        Z85Encoder {
            wrap,
            col: 0,
            pending: Vec::new(),
            enc: Vec::new(),
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        self.pending.extend_from_slice(chunk);
        while self.pending.len() >= Z85_BLOCK {
            let block = self.pending.drain(..Z85_BLOCK).collect::<Vec<u8>>();
            self.encode_block(&block, sink)?;
        }
        Ok(())
    }

    /// End of input: a length that is not a multiple of 4 is GNU's
    /// `invalid input (length must be multiple of 4 characters)` — `run` picks that text for
    /// this format — and the partial block writes nothing (spec card §7.4).
    pub fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        if !self.pending.is_empty() {
            if self.pending.len() % 4 != 0 {
                return Err(Halt::Invalid);
            }
            let rest = std::mem::take(&mut self.pending);
            self.encode_block(&rest, sink)?;
        }
        finish_newline(self.wrap, &mut self.col, sink)
    }

    fn encode_block(
        &mut self,
        input: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let need = input.len() / 4 * 5;
        if self.enc.len() < need {
            self.enc.resize(need, 0);
        }
        // `z85_encode`: each quad is the big-endian value, taken out five symbols at a time
        // from the least significant end.
        for (o, q) in self.enc[..need]
            .chunks_exact_mut(5)
            .zip(input.chunks_exact(4))
        {
            let mut val = u64::from(q[0]) << 24
                | u64::from(q[1]) << 16
                | u64::from(q[2]) << 8
                | u64::from(q[3]);
            for j in (0..5).rev() {
                o[j] = Z85[(val % 85) as usize];
                val /= 85;
            }
        }
        wrap_write(&mut self.col, self.wrap, &self.enc[..need], sink)
    }
}

/// `--ascii85`/`--base85` encoding: four bytes to five symbols, a final partial group of n
/// bytes to n+1 symbols, and (Ascii85 only) `z` for a group of four zero bytes and the
/// `<~` … `~>` frame.
pub struct Pos85Encoder {
    ascii85: bool,
    wrap: usize,
    col: usize,
    began: bool,    // whether anything of the body is written (Ascii85: the `<~` frame)
    carry: Vec<u8>, // fewer than 4 bytes that do not complete a group yet
    enc: Vec<u8>,   // scratch: one group's symbols
}

impl Pos85Encoder {
    pub fn new(ascii85: bool, wrap: usize) -> Pos85Encoder {
        Pos85Encoder {
            ascii85,
            wrap,
            col: 0,
            began: false,
            carry: Vec::new(),
            enc: Vec::new(),
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let mut i = 0usize;
        if !self.carry.is_empty() {
            while i < chunk.len() && self.carry.len() < 4 {
                self.carry.push(chunk[i]);
                i += 1;
            }
            if self.carry.len() < 4 {
                return Ok(());
            }
            let full = std::mem::take(&mut self.carry);
            self.encode_group(&full, sink)?;
        }
        let rest = &chunk[i..];
        // `encode_group` takes exactly one group, so walk the whole groups one at a time.
        let mut off = 0usize;
        while rest.len() - off >= 4 {
            self.encode_group(&rest[off..off + 4], sink)?;
            off += 4;
        }
        if off < rest.len() {
            self.carry.extend_from_slice(&rest[off..]);
        }
        Ok(())
    }

    /// End of input: the partial group (n bytes to n+1 symbols), the `~>` frame, the newline.
    /// Ascii85's empty input is `<~~>` plus the newline (spec card §7.10, as Python's
    /// `a85encode(b'', adobe=True)`); base85's empty input is nothing, as GNU's encoders.
    pub fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        if self.ascii85 && !self.began {
            wrap_write(&mut self.col, self.wrap, b"<~", sink)?;
            self.began = true;
        }
        if !self.carry.is_empty() {
            let tail = std::mem::take(&mut self.carry);
            self.encode_tail(&tail, sink)?;
        }
        if self.ascii85 {
            wrap_write(&mut self.col, self.wrap, b"~>", sink)?;
        }
        finish_newline(self.wrap, &mut self.col, sink)
    }

    fn encode_group(
        &mut self,
        input: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        if self.ascii85 && !self.began {
            wrap_write(&mut self.col, self.wrap, b"<~", sink)?;
            self.began = true;
        }
        let mut val = 0u32;
        for &b in input {
            val = (val << 8) | u32::from(b);
        }
        if self.enc.len() < 5 {
            self.enc.resize(5, 0);
        }
        if self.ascii85 && val == 0 {
            // `z` stands for a group of four zero bytes (a85encode).
            self.enc[0] = b'z';
            wrap_write(&mut self.col, self.wrap, &self.enc[..1], sink)
        } else {
            self.digits(val, 5, sink)
        }
    }

    /// A final partial group of n (1..3) bytes: the value left-aligned to 32 bits, its five
    /// symbols, of which the first n+1 are written (a85encode/b85encode).
    fn encode_tail(
        &mut self,
        input: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let mut val = 0u32;
        for &b in input {
            val = (val << 8) | u32::from(b);
        }
        val <<= 8 * (4 - input.len());
        if self.enc.len() < 5 {
            self.enc.resize(5, 0);
        }
        self.digits(val, input.len() + 1, sink)
    }

    /// The top `count` symbols of the five-symbol representation of `val`. The digits are
    /// taken from the most significant end: a full group is all five, and a partial group is
    /// the top few (Python's `a85encode`/`b85encode` trim the least significant ones off).
    fn digits(
        &mut self,
        val: u32,
        count: usize,
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let alphabet: &[u8] = if self.ascii85 {
            &ASCII85_DIGITS
        } else {
            BASE85
        };
        let mut d = [0u8; 5];
        let mut v = val;
        for i in (0..5).rev() {
            d[i] = (v % 85) as u8;
            v /= 85;
        }
        for (slot, &sym) in self.enc[..count].iter_mut().zip(&d[..count]) {
            *slot = alphabet[sym as usize];
        }
        wrap_write(&mut self.col, self.wrap, &self.enc[..count], sink)
    }
}

/// Ascii85's digits: `!`..`u` in order (symbol = byte − 33).
const ASCII85_DIGITS: [u8; 85] = {
    let mut a = [0u8; 85];
    let mut i = 0;
    while i < 85 {
        a[i] = b'!' + i as u8;
        i += 1;
    }
    a
};

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

/// `--z85` decoding: five symbols to four bytes.
///
/// `[fresh]`, from `z85_decode_ctx` in GNU's `basenc.c`: a symbol outside the alphabet (or
/// outside printable ASCII) fails at once — the groups already written stay written; a value
/// that does not fit 32 bits is refused ("The Z85 spec and the reference implementation say
/// nothing about overflows. To be on the safe side, reject them."); a dangling symbol at end
/// of input is `invalid input` and writes nothing (the variant does not allow padding).
/// Newlines are always skipped; `=` is symbol 66 here, not padding (measured: `0000=` →
/// `\0\0\0B`).
pub struct Z85Decoder {
    ignore_garbage: bool,
    alpha: [bool; 256],
    val: [u8; 256],
    acc: Vec<u8>, // symbols of the group being assembled: < 5
    out: Vec<u8>, // scratch: one group's bytes
}

impl Z85Decoder {
    pub fn new(ignore_garbage: bool) -> Z85Decoder {
        Z85Decoder {
            ignore_garbage,
            alpha: alphabet_lookup(Z85),
            val: {
                let mut t = [0u8; 256];
                for (i, &b) in Z85.iter().enumerate() {
                    t[usize::from(b)] = i as u8;
                }
                t
            },
            acc: Vec::new(),
            out: vec![0; 4],
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        for &b in chunk {
            if b == b'\n' && !self.ignore_garbage {
                continue;
            }
            if self.ignore_garbage && !self.alpha[usize::from(b)] {
                continue; // the compaction keeps alphabet symbols only
            }
            if !self.alpha[usize::from(b)] {
                self.acc.clear();
                return Err(Halt::Invalid);
            }
            self.acc.push(self.val[usize::from(b)]);
            if self.acc.len() == 5 {
                let acc = std::mem::take(&mut self.acc);
                let mut val = 0u64;
                for &d in &acc {
                    val = val * 85 + u64::from(d);
                }
                if val > u32::MAX as u64 {
                    return Err(Halt::Invalid); // overflow: GNU rejects it
                }
                self.out[0] = (val >> 24) as u8;
                self.out[1] = (val >> 16) as u8;
                self.out[2] = (val >> 8) as u8;
                self.out[3] = val as u8;
                if !sink.write(&self.out) {
                    return Err(Halt::Stop);
                }
            }
        }
        Ok(())
    }

    /// End of input: a dangling symbol is `invalid input` and writes nothing.
    pub fn finish(&mut self, _sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        if self.acc.is_empty() {
            Ok(())
        } else {
            Err(Halt::Invalid)
        }
    }
}

/// `--ascii85`/`--base85` decoding.
///
/// `[fresh]`, the rules of Python 3.10's `a85decode(adobe=True)`/`b85decode`, each measured:
/// * Five symbols to four bytes; a value over 32 bits is `invalid input`.
/// * A final partial group of m symbols (1..4) is valid: the symbols are the top m of a
///   five-symbol group whose rest are symbol 84, and the first m−1 bytes are written (so a
///   single symbol writes nothing). This is what Python's `b'u'*4` append-and-trim does.
/// * Ascii85: `z` stands for four zero bytes, but only as a whole group (`z` inside a
///   partial group is `invalid input`); spaces, tabs and newlines are skipped anywhere (as
///   Adobe's). `<`, `>` and `=` are ordinary symbols everywhere except in the frame: a `<`
///   that is not followed by `~` is symbol 27 (measured: `a85decode(b'<BOu!rDZ~>')`), and
///   `=` is symbol 28 (measured: `a85decode(b'BOu!=rDZ~>')`).
/// * The frame (spec card §7.10: text may carry it or not): `<~` may prefix the text, `~>`
///   may close it. `~` is not a symbol and appears only in a closing `~>`; a `~` with
///   nothing valid after it is `invalid input`.
/// * Garbage at any other position fails at once; the groups already written stay written.
///   With `-i` every non-symbol is dropped instead — the frame characters stay structural,
///   so `<~BOu!rDZ~>` decodes to `hello` with or without `-i`.
pub struct Pos85Decoder {
    ascii85: bool,
    ignore_garbage: bool,
    alpha: [bool; 256],
    val: [u8; 256],
    /// Where the frame state machine is (Ascii85 only).
    st: Frame,
    acc: Vec<u8>, // symbols of the group being assembled: < 5
    out: Vec<u8>, // scratch: one group's bytes
}

/// `<~` … `~>` handling. `Lead` is before any symbol; `PendingLt` has seen a `<` at the
/// lead (`~` completes the pair, anything else made the `<` a symbol); `Tilde` has seen a
/// `~` (only `>` may follow); `Body` is the symbols, where `<` and `>` are ordinary symbols
/// and `~` starts a closing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    Lead,
    PendingLt,
    Tilde,
    Body,
}

impl Pos85Decoder {
    pub fn new(ascii85: bool, ignore_garbage: bool) -> Pos85Decoder {
        let alphabet: &[u8] = if ascii85 { BOXED_ASCII85 } else { BASE85 };
        Pos85Decoder {
            ascii85,
            ignore_garbage,
            alpha: alphabet_lookup(alphabet),
            val: {
                let mut t = [0u8; 256];
                for (i, &b) in alphabet.iter().enumerate() {
                    t[usize::from(b)] = i as u8;
                }
                t
            },
            st: Frame::Lead,
            acc: Vec::new(),
            out: vec![0; 4],
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let mut i = 0usize;
        while i < chunk.len() {
            let b = chunk[i];
            i += 1;
            // Ascii85 whitespace is skipped anywhere (Adobe's); newlines are skipped for
            // base85 too (spec card §2.1).
            if self.ascii85 && matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                continue;
            }
            if !self.ascii85 && b == b'\n' {
                continue;
            }
            // The frame is structural: `<`, `~`, `>` are handled here whatever `-i` is,
            // because they are delimiters, not body. A `<` at the lead that `~` does not
            // complete is symbol 27 and is emitted before `b` is processed.
            if self.ascii85 {
                match self.st {
                    Frame::PendingLt => {
                        self.st = Frame::Body;
                        if b == b'~' {
                            continue; // `<~` consumed
                        }
                        self.push_sym(self.val[usize::from(b'<')], sink)?;
                    }
                    Frame::Tilde => {
                        if b == b'>' {
                            self.st = Frame::Body;
                            continue;
                        }
                        if !self.ignore_garbage {
                            return Err(Halt::Invalid); // `~` with nothing valid after it
                        }
                        self.st = Frame::Body; // with `-i` the `~` is dropped like any other non-symbol
                    }
                    Frame::Lead => match b {
                        b'<' => {
                            self.st = Frame::PendingLt;
                            continue;
                        }
                        b'~' => {
                            self.st = Frame::Tilde;
                            continue;
                        }
                        _ => self.st = Frame::Body,
                    },
                    Frame::Body => {
                        if b == b'~' {
                            self.st = Frame::Tilde;
                            continue;
                        }
                    }
                }
            }
            // `z`: four zero bytes, but only as a whole group.
            if self.ascii85 && b == b'z' {
                if !self.acc.is_empty() {
                    return Err(Halt::Invalid); // "z within 5-tuple"
                }
                if !sink.write(&[0, 0, 0, 0]) {
                    return Err(Halt::Stop);
                }
                continue;
            }
            if !self.alpha[usize::from(b)] {
                if self.ignore_garbage {
                    continue; // the compaction drops every non-symbol
                }
                return Err(Halt::Invalid); // garbage: the groups written stay written
            }
            self.push_sym(self.val[usize::from(b)], sink)?;
        }
        Ok(())
    }

    /// One symbol into the group being assembled; a full group becomes four bytes.
    fn push_sym(&mut self, v: u8, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        self.acc.push(v);
        if self.acc.len() == 5 {
            let acc = std::mem::take(&mut self.acc);
            let mut val = 0u64;
            for &d in &acc {
                val = val * 85 + u64::from(d);
            }
            if val > u32::MAX as u64 {
                return Err(Halt::Invalid); // "Ascii85 overflow"/"base85 overflow"
            }
            self.out[0] = (val >> 24) as u8;
            self.out[1] = (val >> 16) as u8;
            self.out[2] = (val >> 8) as u8;
            self.out[3] = val as u8;
            if !sink.write(&self.out) {
                return Err(Halt::Stop);
            }
        }
        Ok(())
    }

    /// End of input: a partial group is valid (m symbols to m−1 bytes); a `~` left open is
    /// garbage. A `<` left open at the lead was symbol 27, so it takes the partial-group
    /// path like any other symbol.
    pub fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        if self.ascii85 && matches!(self.st, Frame::Tilde) {
            return Err(Halt::Invalid); // a `~` with nothing after it
        }
        if self.acc.is_empty() {
            return Ok(());
        }
        let m = self.acc.len();
        let mut val = 0u64;
        for &d in &self.acc {
            val = val * 85 + u64::from(d);
        }
        // The group's remaining symbols are 84 (Python pads with `u`/`~`).
        for _ in m..5 {
            val = val * 85 + 84;
        }
        if val > u32::MAX as u64 {
            return Err(Halt::Invalid);
        }
        // The first m−1 bytes of the four the full group would give.
        let keep = m - 1;
        if keep > 0 {
            self.out[0] = (val >> 24) as u8;
            if keep > 1 {
                self.out[1] = (val >> 16) as u8;
            }
            if keep > 2 {
                self.out[2] = (val >> 8) as u8;
            }
            if !sink.write(&self.out[..keep]) {
                return Err(Halt::Stop);
            }
        }
        Ok(())
    }
}

/// Ascii85's symbol table as a static: `!`..`u` plus `z` — the 85 digits of a group plus
/// the zero-group symbol. `pub` for `args::Format::is_alphabet`.
pub const fn ascii85_alphabet() -> [u8; 86] {
    let mut a = [0u8; 86];
    let mut i = 0;
    while i < 85 {
        a[i] = b'!' + i as u8;
        i += 1;
    }
    a[85] = b'z';
    a
}

pub static BOXED_ASCII85: &[u8] = &ascii85_alphabet();

impl Codec for Z85Encoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Z85Encoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Z85Encoder::finish(self, sink)
    }
}

impl Codec for Pos85Encoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Pos85Encoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Pos85Encoder::finish(self, sink)
    }
}

impl Codec for Z85Decoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Z85Decoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Z85Decoder::finish(self, sink)
    }
}

impl Codec for Pos85Decoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Pos85Decoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Pos85Decoder::finish(self, sink)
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

    fn z85e(wrap: usize) -> Box<dyn Codec> {
        Box::new(Z85Encoder::new(wrap))
    }
    fn a85e(wrap: usize) -> Box<dyn Codec> {
        Box::new(Pos85Encoder::new(true, wrap))
    }
    fn b85e(wrap: usize) -> Box<dyn Codec> {
        Box::new(Pos85Encoder::new(false, wrap))
    }
    fn z85d(ig: bool) -> Box<dyn Codec> {
        Box::new(Z85Decoder::new(ig))
    }
    fn a85d(ig: bool) -> Box<dyn Codec> {
        Box::new(Pos85Decoder::new(true, ig))
    }
    fn b85d(ig: bool) -> Box<dyn Codec> {
        Box::new(Pos85Decoder::new(false, ig))
    }

    /// GNU 9.4 vectors (spec card §7.4 and the job's probes).
    #[test]
    fn gnu_z85_vectors() {
        assert_eq!(enc(z85e, 76, b"abcd", usize::MAX).0, b"vpA.S\n");
        assert_eq!(enc(z85e, 76, b"", usize::MAX).0, b""); // nothing: on the 4-byte boundary
        // §7.4: three bytes is not a multiple of 4 — nothing written, `invalid input`.
        assert_eq!(enc(z85e, 76, b"abc", usize::MAX), (Vec::new(), false));
        // Decoding: `abcd` and the measured alphabet points (`0000=` → `\0\0\0B`, `=` is
        // symbol 66, not padding).
        assert_eq!(
            dec(z85d, b"vpA.S", false, usize::MAX),
            (b"abcd".to_vec(), true)
        );
        assert_eq!(
            dec(z85d, b"0000=", false, usize::MAX),
            (vec![0, 0, 0, 66], true)
        );
        assert_eq!(
            dec(z85d, b"0000.", false, usize::MAX),
            (vec![0, 0, 0, 62], true)
        );
        assert_eq!(
            dec(z85d, b"0000S", false, usize::MAX),
            (vec![0, 0, 0, 54], true)
        );
        assert_eq!(
            dec(z85d, b"0000#", false, usize::MAX),
            (vec![0, 0, 0, 84], true)
        );
        // A dangling symbol at end of input: `vpA.Sx` wrote `abcd`, then fails.
        assert_eq!(
            dec(z85d, b"vpA.Sx", false, usize::MAX),
            (b"abcd".to_vec(), false)
        );
        // Overflow: five `#` is 84*(85^4+85^3+85^2+85+1) > 2^32-1.
        assert_eq!(dec(z85d, b"#####", false, usize::MAX), (Vec::new(), false));
        // Newlines are skipped; garbage fails at once.
        assert_eq!(
            dec(z85d, b"vpA.S\n", false, usize::MAX),
            (b"abcd".to_vec(), true)
        );
        assert_eq!(
            dec(z85d, b"vpA.S\"", false, usize::MAX),
            (b"abcd".to_vec(), false)
        );
    }

    /// The extra encodings, against the values Python 3.10 produces (measured).
    #[test]
    fn python_vectors() {
        // `a85encode(b'hello', adobe=True)` → `<~BOu!rDZ~>`; empty → `<~~>`.
        assert_eq!(enc(a85e, 76, b"hello", usize::MAX).0, b"<~BOu!rDZ~>\n");
        assert_eq!(enc(a85e, 76, b"", usize::MAX).0, b"<~~>\n");
        // Four zero bytes → `z`.
        assert_eq!(enc(a85e, 76, &[0, 0, 0, 0], usize::MAX).0, b"<~z~>\n");
        // Partial groups: n bytes → n+1 symbols (a85encode(b'o') → `DZ`).
        assert_eq!(enc(a85e, 76, b"o", usize::MAX).0, b"<~DZ~>\n");
        // `b85encode(b'hello')` → `Xk~0{Zv`; `b85encode(b'')` → nothing.
        assert_eq!(enc(b85e, 76, b"hello", usize::MAX).0, b"Xk~0{Zv\n");
        assert_eq!(enc(b85e, 76, b"", usize::MAX).0, b"");
        // Decoding, with and without the frame, and with spaces (as Adobe's).
        assert_eq!(
            dec(a85d, b"<~BOu!rDZ~>", false, usize::MAX),
            (b"hello".to_vec(), true)
        );
        assert_eq!(
            dec(a85d, b"BOu!rDZ", false, usize::MAX),
            (b"hello".to_vec(), true)
        );
        assert_eq!(
            dec(a85d, b"<~ BOu! rDZ ~>", false, usize::MAX),
            (b"hello".to_vec(), true)
        );
        assert_eq!(
            dec(a85d, b"<~\nBOu!\nrDZ~\t>", false, usize::MAX),
            (b"hello".to_vec(), true)
        );
        // A partial group: m symbols to m−1 bytes; one symbol writes nothing.
        assert_eq!(dec(a85d, b"BO", false, usize::MAX), (b"h".to_vec(), true));
        assert_eq!(dec(a85d, b"B", false, usize::MAX), (Vec::new(), true));
        assert_eq!(
            dec(a85d, b"BOu!rD", false, usize::MAX),
            (b"hell".to_vec(), true)
        );
        // `z` as a whole group; inside a partial group it is invalid.
        assert_eq!(
            dec(a85d, b"<~z~>", false, usize::MAX),
            (vec![0, 0, 0, 0], true)
        );
        assert_eq!(dec(a85d, b"BOuz", false, usize::MAX), (Vec::new(), false));
        // base85: trailing bits are not checked (Python accepts `Xk~0{ZvX` → `hello\0`).
        assert_eq!(
            dec(b85d, b"Xk~0{Zv", false, usize::MAX),
            (b"hello".to_vec(), true)
        );
        assert_eq!(dec(b85d, b"X", false, usize::MAX), (Vec::new(), true));
        assert_eq!(
            dec(b85d, b"Xk~0{ZvX", false, usize::MAX),
            (b"hello\0".to_vec(), true)
        );
        // Overflow: five `u`/`~` exceed 32 bits.
        assert_eq!(dec(a85d, b"uvuvu", false, usize::MAX), (Vec::new(), false));
        assert_eq!(dec(b85d, b"~~~~~", false, usize::MAX), (Vec::new(), false));
    }

    /// The chunk boundaries must not be visible, and what the encoder breaks the decoder
    /// must put back.
    #[test]
    fn round_trips_do_not_depend_on_the_chunk_boundaries() {
        let data: Vec<u8> = (0u32..300).map(|i| (i * 13 + i / 5) as u8).collect();
        for wrap in [0, 1, 5, 76, 1000] {
            for (make_e, make_d) in [
                (
                    z85e as fn(usize) -> Box<dyn Codec>,
                    z85d as fn(bool) -> Box<dyn Codec>,
                ),
                (a85e, a85d),
                (b85e, b85d),
            ] {
                let (encoded, ok) = enc(make_e, wrap, &data, 13);
                assert!(ok, "wrap {wrap}");
                let want = dec(make_d, &encoded, false, usize::MAX);
                assert_eq!(want.0, data, "wrap {wrap}");
                assert!(want.1);
                for chunk in [1, 3, 5, 17, 999] {
                    assert_eq!(
                        dec(make_d, &encoded, false, chunk),
                        want,
                        "{chunk}-byte chunks"
                    );
                }
            }
        }
        // z85 needs a multiple-of-4 length; trim and re-check.
        let data4 = &data[..296];
        for chunk in [1, 3, 7, 999] {
            let (encoded, _) = enc(z85e, 76, data4, chunk);
            assert_eq!(dec(z85d, &encoded, false, usize::MAX).0, *data4);
        }
    }

    /// `-i` drops every non-symbol (the frame characters and `=` included); newlines are
    /// skipped without it.
    #[test]
    fn ignore_garbage_drops_everything_else() {
        assert_eq!(
            dec(a85d, b"<~BOu!rDZ~>", true, usize::MAX),
            (b"hello".to_vec(), true)
        );
        // '=' is an Ascii85 symbol (28), so `-i` keeps it: `BOu!=rDZ` → `hel7\xfdT`
        // (Python's `a85decode`, measured).
        assert_eq!(
            dec(a85d, b"BOu!=rDZ", true, usize::MAX),
            (b"hel7\xfdT".to_vec(), true)
        );
        // A real non-symbol (`v`, outside `!`..`u`) is what `-i` drops.
        assert_eq!(
            dec(a85d, b"BOu!rvDZ", true, usize::MAX),
            (b"hello".to_vec(), true)
        );
        assert_eq!(
            dec(b85d, b"Xk~0{Zv", true, usize::MAX),
            (b"hello".to_vec(), true)
        );
        // Without `-i`, a non-symbol fails at once; the groups written stay written (a
        // group needs all five symbols, so `BOu!` alone writes nothing).
        assert_eq!(
            dec(a85d, b"BOu!rDZv", false, usize::MAX),
            (b"hell".to_vec(), false)
        );
        // `=` is a base85 symbol too (RFC 1924 has it); a byte outside the alphabet is the
        // garbage here, and four symbols are not a group, so nothing is written.
        assert_eq!(
            dec(b85d, b"Xk\x01=0{Zv", false, usize::MAX),
            (Vec::new(), false)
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
    /// 0..300 bytes (encode → decode = the input). Ascii85 and base85 live here; the
    /// previous test pinned one fixed vector of each.
    #[test]
    fn ascii85_and_base85_round_trip_1000_random_inputs() {
        let mut r = Rng(0x0a85_8500_0001_6600 + 224);
        for round in 0..1000 {
            let len = (r.next() % 301) as usize;
            let mut input = Vec::with_capacity(len);
            for _ in 0..len {
                input.push(r.next() as u8);
            }
            for (make_e, make_d, name) in [
                (
                    a85e as fn(usize) -> Box<dyn Codec>,
                    a85d as fn(bool) -> Box<dyn Codec>,
                    "ascii85",
                ),
                (
                    b85e as fn(usize) -> Box<dyn Codec>,
                    b85d as fn(bool) -> Box<dyn Codec>,
                    "base85",
                ),
            ] {
                // wrap 76 (the default): the frame and the newlines are what the decoder
                // must put back.
                let (encoded, ok) = enc(make_e, 76, &input, 13);
                assert!(ok, "{name} round {round} (len {len}): encode failed");
                let (decoded, ok) = dec(make_d, &encoded, false, usize::MAX);
                assert!(ok, "{name} round {round} (len {len}): decode failed");
                assert_eq!(decoded, input, "{name} round {round}, len {len}");
            }
        }
    }
}
