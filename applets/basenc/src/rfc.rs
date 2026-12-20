// The RFC 4648 family GNU's `basenc` encodes with: base64, base64url, base32, base32hex,
// base16, base2msbf, base2lsbf — plus the base58/base36 alphabets' alphabetic tables are
// elsewhere. Everything here is `[fresh]` in the sense of 08 §1.1: uucore's
// `features/encoding.rs` has no streaming code for these formats (it delegates whole-buffer
// work to the `data-encoding` crate, which spec card §11 allows but which has no group rules
// of its own), and GNU's group rules are what the gates compare. The rules below are
// transcribed from GNU coreutils 9.4 `src/basenc.c` and `lib/base32.c`/`lib/base64.c`, each
// measured against the pinned binary before being written down (see NOTES.md and the case
// comments). The stream shape (carry a partial group across reads, wrap with `wrap_write`)
// is the `base64` applet's.

use crate::upstream::base_common::{
    self, Codec, Halt, alphabet_lookup, finish_newline, wrap_write,
};

/// RFC 4648 §4 (the `base64` applet's alphabet: GNU's `isbase64` accepts exactly these).
pub const BASE64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// RFC 4648 §5: GNU encodes with the base64 alphabet and translates `+`→`-`, `/`→`_`
/// (`base64url_encode` in `basenc.c`); its decoder translates back and rejects `+`/`/`.
pub const BASE64URL: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
/// RFC 4648 §6 (`isbase32`: upper case only, as GNU measures).
pub const BASE32: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
/// RFC 4648 §7 (`isbase32hex`: `0-9A-V`, upper case only).
pub const BASE32HEX: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
/// `--base16`: upper case only in 9.4 (`isbase16`), spec card §7.3.
pub const BASE16: &[u8] = b"0123456789ABCDEF";
/// `--base2msbf`/`--base2lsbf`.
pub const BASE2: &[u8] = b"01";

/// One bit-field encoding: `bits` alphabet symbols per character, `in_group` bytes per full
/// group, `=` padding to a whole group, and the bit order inside a byte.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub alphabet: &'static [u8],
    /// Bits each symbol carries: 6, 5, 4 or 1.
    pub bits: u32,
    /// Bytes in a full group: 3 (base64 family), 5 (base32 family), 1 (base16/base2).
    pub in_group: usize,
    /// Whether a final partial group is padded with `=` (the base64/base32 families).
    pub padded: bool,
    /// `--base2lsbf`: each byte's bits out least significant first.
    pub lsbf: bool,
}

/// Symbols per full group.
pub fn out_group(spec: &Spec) -> usize {
    spec.in_group * 8 / spec.bits as usize
}

/// One whole group: the group's bytes to its output symbols, into `out` (exactly
/// `out_group` bytes long). The arithmetic is `base64_encode`/`base32_encode`/`base16_encode`/
/// `base2*_encode` in `lib/`, group for group.
///
/// The symbol count dispatches on `spec.bits` into const-generic forms: with the width a
/// constant the shift and mask fold away and the alphabet index is provably in range, which
/// is the difference between 1.0x and 2.3x GNU on the encode rows (G10, measured).
fn encode_group(spec: Spec, input: &[u8], out: &mut [u8]) {
    if spec.lsbf {
        // `base2lsbf_encode`: each byte's bits out, least significant first. Only base2
        // is LSBF, one byte per group, eight symbols out.
        let alphabet = spec.alphabet;
        for (i, &b) in input.iter().enumerate() {
            let mut c = b;
            let o = &mut out[i * 8..][..8];
            for slot in o.iter_mut() {
                *slot = alphabet[usize::from(c & 1)];
                c >>= 1;
            }
        }
        return;
    }
    match spec.bits {
        6 => encode_value::<6>(spec.alphabet, input, out),
        5 => encode_value::<5>(spec.alphabet, input, out),
        4 => encode_value::<4>(spec.alphabet, input, out),
        1 => encode_value::<1>(spec.alphabet, input, out),
        _ => encode_value_dyn(spec.alphabet, spec.bits, input, out),
    }
}

fn encode_value<const BITS: u32>(alphabet: &[u8], input: &[u8], out: &mut [u8]) {
    let mut value = 0u64;
    for &b in input {
        value = (value << 8) | u64::from(b);
    }
    let last = out.len() as u32 - 1;
    for (i, slot) in out.iter_mut().enumerate() {
        let shift = BITS * (last - i as u32);
        *slot = alphabet[((value >> shift) & ((1 << BITS) - 1)) as usize];
    }
}

fn encode_value_dyn(alphabet: &[u8], bits: u32, input: &[u8], out: &mut [u8]) {
    let mut value = 0u64;
    for &b in input {
        value = (value << 8) | u64::from(b);
    }
    let last = out.len() as u32 - 1;
    for (i, slot) in out.iter_mut().enumerate() {
        let shift = bits * (last - i as u32);
        *slot = alphabet[((value >> shift) & ((1 << bits) - 1)) as usize];
    }
}

/// The whole-group loop with the symbol width (`BITS`), the group size (`G`) and the
/// symbol count (`OC`) constant: fixed shifts and masks, the group loop's bounds folded
/// away, one alphabet lookup per symbol.
fn encode_all<const BITS: u32, const G: usize, const OC: usize>(
    alphabet: &[u8],
    input: &[u8],
    enc: &mut [u8],
) {
    for (k, grp) in input.chunks_exact(G).enumerate() {
        let out = &mut enc[k * OC..][..OC];
        let mut value = 0u64;
        for &b in grp {
            value = (value << 8) | u64::from(b);
        }
        for (i, slot) in out.iter_mut().enumerate() {
            let shift = BITS * (OC as u32 - 1 - i as u32);
            *slot = alphabet[((value >> shift) & ((1 << BITS) - 1)) as usize];
        }
    }
}

pub const BASE64_SPEC: Spec = Spec {
    alphabet: BASE64,
    bits: 6,
    in_group: 3,
    padded: true,
    lsbf: false,
};
pub const BASE64URL_SPEC: Spec = Spec {
    alphabet: BASE64URL,
    bits: 6,
    in_group: 3,
    padded: true,
    lsbf: false,
};
pub const BASE32_SPEC: Spec = Spec {
    alphabet: BASE32,
    bits: 5,
    in_group: 5,
    padded: true,
    lsbf: false,
};
pub const BASE32HEX_SPEC: Spec = Spec {
    alphabet: BASE32HEX,
    bits: 5,
    in_group: 5,
    padded: true,
    lsbf: false,
};
pub const BASE16_SPEC: Spec = Spec {
    alphabet: BASE16,
    bits: 4,
    in_group: 1,
    padded: false,
    lsbf: false,
};
pub const BASE2MSBF_SPEC: Spec = Spec {
    alphabet: BASE2,
    bits: 1,
    in_group: 1,
    padded: false,
    lsbf: false,
};
pub const BASE2LSBF_SPEC: Spec = Spec {
    alphabet: BASE2,
    bits: 1,
    in_group: 1,
    padded: false,
    lsbf: true,
};

/// The 5-bit (or 6/4/1-bit) value of each alphabet byte, for decoding.
fn value_table(alphabet: &[u8]) -> [u8; 256] {
    let mut table = [0u8; 256];
    for (i, &b) in alphabet.iter().enumerate() {
        table[usize::from(b)] = i as u8;
    }
    table
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

/// Encoding: bytes in, symbols out, wrapped as `wrap_write` does.
///
/// `[adapted]` from the `base64` applet's `Encoder` (itself upstream's
/// `fast_encode::fast_encode_stream`): the same carry shape — whole groups straight out of
/// each read chunk, fewer than one group kept between chunks — with the bit arithmetic written
/// out (spec card §11 does not allow the `base64` crate here) and generalized over `Spec`, so
/// the same code is base64, base64url, base32, base32hex, base16 and both base2 orders. GNU
/// reads in `ENC_BLOCKSIZE` (30720, a multiple of 3, 5 and 8) blocks and encodes each, which
/// puts padding only on the last block (`basenc.c`'s `static_assert`); a carry of fewer than
/// one group produces the same bytes at any read size.
pub struct Encoder {
    spec: Spec,
    wrap: usize,
    col: usize,
    carry: Vec<u8>, // fewer than `in_group` bytes that do not complete a group yet
    enc: Vec<u8>,   // scratch, grown to the largest group run asked for
}

impl Encoder {
    /// `wrap == 0` means no line wrapping — what `basenc.c` stores for `-w 0` and for a
    /// value that does not fit in `idx_t`.
    pub fn new(spec: Spec, wrap: usize) -> Encoder {
        Encoder {
            spec,
            wrap,
            col: 0,
            carry: Vec::new(),
            enc: Vec::new(),
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let g = self.spec.in_group;
        let mut i = 0usize;
        if !self.carry.is_empty() {
            while i < chunk.len() && self.carry.len() < g {
                self.carry.push(chunk[i]);
                i += 1;
            }
            if self.carry.len() < g {
                return Ok(()); // the chunk ran out; the carry stays for the next one
            }
            let full = std::mem::take(&mut self.carry);
            self.encode_full(&full, sink)?;
        }
        let rest = &chunk[i..];
        // GNU encodes a whole `ENC_BLOCKSIZE` block into one buffer and wraps it once; a
        // per-group `wrap_write` call measured 3-5x GNU over 100 MiB (G10), so every whole
        // group of the chunk goes into one buffer and is wrapped in one call.
        let whole = rest.len() / g * g;
        if whole > 0 {
            self.encode_bulk(&rest[..whole], sink)?;
        }
        if whole < rest.len() {
            self.carry.extend_from_slice(&rest[whole..]);
        }
        Ok(())
    }

    /// The last group, with its padding, and the closing newline.
    pub fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        if !self.carry.is_empty() {
            let tail = std::mem::take(&mut self.carry);
            if self.spec.padded {
                self.encode_tail(&tail, sink)?;
            } else {
                // base16/base2: `in_group` is 1, so a carry is always a whole group.
                self.encode_full(&tail, sink)?;
            }
        }
        finish_newline(self.wrap, &mut self.col, sink)
    }

    fn encode_full(
        &mut self,
        input: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let spec = self.spec;
        let oc = out_group(&spec);
        if self.enc.len() < oc {
            self.enc.resize(oc, 0);
        }
        encode_group(spec, input, &mut self.enc[..oc]);
        wrap_write(&mut self.col, self.wrap, &self.enc[..oc], sink)
    }

    /// Whole groups of one chunk into one buffer, wrapped in one call — the shape of
    /// `basenc.c`'s block loop. The symbol width dispatches once here, not per group:
    /// with `BITS`, the group size and the symbol count constant, the group loop folds to
    /// fixed shifts and masks (G10: the per-group dispatch measured 2.5x GNU).
    fn encode_bulk(
        &mut self,
        input: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let spec = self.spec;
        let g = spec.in_group;
        let oc = out_group(&spec);
        let ng = input.len() / g;
        if self.enc.len() < ng * oc {
            self.enc.resize(ng * oc, 0);
        }
        if spec.lsbf {
            // base2lsbf: one byte per group, eight symbols, least significant bit first.
            let alphabet = spec.alphabet;
            for (k, &b) in input.iter().enumerate() {
                let mut c = b;
                let o = &mut self.enc[k * 8..][..8];
                for slot in o.iter_mut() {
                    *slot = alphabet[usize::from(c & 1)];
                    c >>= 1;
                }
            }
        } else {
            match (spec.bits, g, oc) {
                (6, 3, 4) => encode_all::<6, 3, 4>(spec.alphabet, input, &mut self.enc),
                (5, 5, 8) => encode_all::<5, 5, 8>(spec.alphabet, input, &mut self.enc),
                (4, 1, 2) => encode_all::<4, 1, 2>(spec.alphabet, input, &mut self.enc),
                (1, 1, 8) => encode_all::<1, 1, 8>(spec.alphabet, input, &mut self.enc),
                _ => {
                    for (k, grp) in input.chunks_exact(g).enumerate() {
                        encode_group(spec, grp, &mut self.enc[k * oc..(k + 1) * oc]);
                    }
                }
            }
        }
        wrap_write(&mut self.col, self.wrap, &self.enc[..ng * oc], sink)
    }

    /// A final partial group: the symbols its bytes fill, then `=` to the group's width.
    /// `base32_encode`/`base64_encode` in `lib/` shift the value left to the group's full
    /// width and take the top symbols; the rest is padding.
    fn encode_tail(
        &mut self,
        input: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let spec = self.spec;
        let oc = out_group(&spec);
        let n = input.len();
        let data_chars = (n * 8).div_ceil(spec.bits as usize);
        if self.enc.len() < oc {
            self.enc.resize(oc, 0);
        }
        let mut value = 0u64;
        for &b in input {
            value = (value << 8) | u64::from(b);
        }
        // The group's full width in bits, minus what the data does not fill.
        let width = spec.in_group * 8;
        value <<= width - n * 8;
        for i in 0..data_chars {
            // The symbols are the top `data_chars` groups of the group's full width: the
            // data sits at the top, the padding bits below it.
            let shift = width - spec.bits as usize * (i + 1);
            self.enc[i] = spec.alphabet[((value >> shift) & ((1 << spec.bits) - 1)) as usize];
        }
        for slot in &mut self.enc[data_chars..oc] {
            *slot = b'=';
        }
        wrap_write(&mut self.col, self.wrap, &self.enc[..oc], sink)
    }
}

// ---------------------------------------------------------------------------
// Decoding: the four-character group (base64, base64url)
// ---------------------------------------------------------------------------

/// Decoding: base64/base64url in, bytes out.
///
/// `[adapted]` from the `base64` applet's `Decoder` (itself upstream's
/// `fast_decode::fast_decode_stream`): the same run-collecting shape and the same GNU group
/// rules (`decode_4` in `lib/base64.c`: garbage participates in its group; a partial group at
/// end of input is decoded and *then* reported invalid; only `\n` is skipped), with the crate
/// calls replaced by the arithmetic written out (spec card §11) and `[adapted]` one addition
/// for base64url: `base64url_decode_ctx_wrapper` in `basenc.c` rejects a buffer containing
/// `+` or `/` whole (`*outlen = 0; return false`), so a chunk holding one is `invalid input`
/// with nothing of that chunk written. GNU rejects per 5600-byte buffer; we reject per read
/// chunk — the same prefix for any input that fits one chunk, and NOTES.md says so.
pub struct Win4Decoder {
    url: bool,
    ignore_garbage: bool,
    alpha: [bool; 256],
    val: [u8; 256],
    acc: Vec<u8>, // characters of the groups not decoded yet: always < 4 between calls
    out: Vec<u8>, // scratch, grown to the largest run asked for
}

impl Win4Decoder {
    pub fn new(spec: Spec, url: bool, ignore_garbage: bool) -> Win4Decoder {
        Win4Decoder {
            url,
            ignore_garbage,
            alpha: alphabet_lookup(spec.alphabet),
            val: value_table(spec.alphabet),
            acc: Vec::new(),
            out: Vec::new(),
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        // `base64url_decode_ctx_wrapper`: a `+` or `/` anywhere in the buffer rejects the
        // whole buffer (`*outlen = 0`), so nothing of it is written. With `-i` the
        // compaction in `do_decode` drops them first (`isbase64url` excludes both), so
        // the check must not run.
        if self.url && !self.ignore_garbage && (chunk.contains(&b'+') || chunk.contains(&b'/')) {
            return Err(Halt::Invalid);
        }
        let mut i = 0usize;
        while i < chunk.len() {
            let start = i;
            while i < chunk.len() && self.alpha[usize::from(chunk[i])] {
                i += 1;
            }
            if i > start {
                self.push_alphabet(&chunk[start..i], sink)?;
                continue;
            }
            let b = chunk[i];
            i += 1;
            if self.ignore_garbage {
                // `basenc.c`'s `-i` compaction: keep alphabet characters and `=` only.
                if b != b'=' {
                    continue;
                }
            } else if b == b'\n' {
                continue; // `get_4`'s "non-newline bytes"
            }
            // Not in the alphabet, and not something to drop: a character still takes part
            // in its group, because GNU groups four characters whatever they are.
            self.acc.push(b);
            if self.acc.len() >= 4 {
                self.flush(sink)?;
            }
        }
        Ok(())
    }

    /// Alphabet characters: finish the group `acc` is filling, decode every whole group of
    /// what is left in bulk, and keep the fewer-than-four tail.
    fn push_alphabet(
        &mut self,
        run: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let mut at = 0usize;
        if !self.acc.is_empty() {
            let want = 4 - self.acc.len();
            let take = want.min(run.len());
            self.acc.extend_from_slice(&run[..take]);
            at = take;
            if self.acc.len() == 4 {
                self.flush(sink)?;
            }
        }
        let rest = &run[at..];
        let whole = rest.len() / 4 * 4;
        if whole > 0 {
            decode_run(&self.val, &mut self.out, &rest[..whole], sink)?;
        }
        if whole < rest.len() {
            self.acc.extend_from_slice(&rest[whole..]);
        }
        Ok(())
    }

    /// End of input: complete groups first, then the partial group, if any.
    pub fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        self.flush(sink)?;
        if self.acc.is_empty() {
            return Ok(());
        }
        let tail = std::mem::take(&mut self.acc);
        let (chars, valid) = decodable(&self.alpha, &tail);
        decode_prefix(&self.val, &mut self.out, &tail[..chars], sink)?;
        if valid {
            Ok(()) // cannot happen for a partial group, but keeps the rule explicit
        } else {
            Err(Halt::Invalid)
        }
    }

    /// Decodes the complete groups held in `acc` and keeps the rest: fewer than four
    /// characters, since a complete group is either decoded here or ended the run.
    fn flush(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let Win4Decoder {
            alpha,
            acc,
            val,
            out,
            ..
        } = self;
        let mut i = 0usize;
        while i + 4 <= acc.len() {
            let g = &acc[i..i + 4];
            if g.iter().all(|b| alpha[usize::from(*b)]) {
                decode_run(val, out, g, sink)?;
            } else {
                // A group with padding or a non-alphabet byte in it: GNU's `decode_4`.
                let (chars, valid) = decodable(alpha, g);
                decode_prefix(val, out, &g[..chars], sink)?;
                if !valid {
                    acc.clear();
                    return Err(Halt::Invalid);
                }
            }
            i += 4;
        }
        if i > 0 {
            acc.drain(..i);
        }
        Ok(())
    }
}

/// `decode_4` from `lib/base64.c`, transcribed by the `base64` applet and measured there:
/// how many characters of this group produce output, and whether the group as a whole is
/// valid. `g` is 1..4 characters, the shorter forms being what is left at end of input.
fn decodable(alpha: &[bool; 256], g: &[u8]) -> (usize, bool) {
    let a = |i: usize| i < g.len() && alpha[usize::from(g[i])];
    // `if (inlen < 2) return_false;` then `if (!isbase64 (in[0]) || !isbase64 (in[1]))`
    if !a(0) || !a(1) {
        return (0, false);
    }
    if g.len() == 2 {
        return (2, false); // one byte, then `return_false`
    }
    if g[2] == b'=' {
        // `if (in[2] == '=') { if (inlen != 4) return_false; if (in[3] != '=') return_false; }`
        return (2, g.len() == 4 && g[3] == b'=');
    }
    if !a(2) {
        return (2, false);
    }
    if g.len() == 3 {
        return (3, false); // two bytes, then `return_false`
    }
    if g[3] == b'=' {
        return (3, true);
    }
    if !a(3) {
        return (3, false);
    }
    (4, true)
}

/// Decodes a run of complete groups (no padding, all alphabet characters) in bulk: four
/// six-bit symbols to three bytes, the top bits first.
fn decode_run(
    val: &[u8; 256],
    out: &mut Vec<u8>,
    input: &[u8],
    sink: &mut dyn base_common::ByteSink,
) -> Result<(), Halt> {
    let need = input.len() / 4 * 3;
    if out.len() < need {
        out.resize(need, 0);
    }
    for (o, g) in out[..need].chunks_exact_mut(3).zip(input.chunks_exact(4)) {
        let v = (u32::from(val[usize::from(g[0])]) << 18)
            | (u32::from(val[usize::from(g[1])]) << 12)
            | (u32::from(val[usize::from(g[2])]) << 6)
            | u32::from(val[usize::from(g[3])]);
        o[0] = (v >> 16) as u8;
        o[1] = (v >> 8) as u8;
        o[2] = v as u8;
    }
    if sink.write(&out[..need]) {
        Ok(())
    } else {
        Err(Halt::Stop)
    }
}

/// Decodes the first `chars` (2 or 3) characters of a group: the symbols are the group's top
/// `6*chars` bits, and the bytes GNU writes are the whole bytes among them.
fn decode_prefix(
    val: &[u8; 256],
    out: &mut Vec<u8>,
    g: &[u8],
    sink: &mut dyn base_common::ByteSink,
) -> Result<(), Halt> {
    if g.is_empty() {
        return Ok(());
    }
    let mut value = 0u32;
    for &b in g {
        value = (value << 6) | u32::from(val[usize::from(b)]);
    }
    let bits = 6 * g.len();
    let nbytes = bits / 8;
    if out.len() < nbytes {
        out.resize(nbytes, 0);
    }
    for (i, slot) in out[..nbytes].iter_mut().enumerate() {
        *slot = (value >> (bits - 8 * (i + 1))) as u8;
    }
    if sink.write(&out[..nbytes]) {
        Ok(())
    } else {
        Err(Halt::Stop)
    }
}

// ---------------------------------------------------------------------------
// Decoding: the eight-character window (base32, base32hex)
// ---------------------------------------------------------------------------

/// Decoding: base32/base32hex in, bytes out.
///
/// `[fresh]`, transcribed from `decode_8` in GNU's `lib/base32.c` (which `basenc.c`'s
/// `--base32`/`--base32hex` call), with every rule measured against the pinned binary:
/// * Characters arrive in an eight-character **window**; `get_8` assembles it across reads
///   and skips newlines. A window is decoded only once it is full — or at end of input, where
///   a partial window yields nothing and is `invalid input` (so `MFRGGZD` at EOF writes
///   nothing, while `MFRGG!ZDF` writes `abc`: the garbage sits inside a full window).
/// * `w[0]`/`w[1]` must be alphabet characters, or the window fails with nothing written.
/// * `=` at position `j` (2..7) is padding only when positions `j+1..8` are all `=`; the
///   window then writes `floor(5j/8)` bytes and is valid (`MFRG====` → `ab`). A `=` whose
///   tail is not all `=`, or a garbage character at any position, writes the same
///   `floor(5j/8)` bytes and is then `invalid input` (`MFRGG!ZD` → `abc`).
/// * With `-i`, `basenc.c`'s compaction keeps `=` too, so `=` still pads; every other
///   non-alphabet byte is dropped before grouping. Without `-i`, only `\n` is skipped.
/// * `--base32hex` decodes `0-9A-V` (upper case only): GNU converts each to its base32
///   symbol before `decode_8`, which is the same 5-bit value this table reads directly.
pub struct Win8Decoder {
    ignore_garbage: bool,
    alpha: [bool; 256],
    val: [u8; 256],
    win: Vec<u8>, // the window being assembled: < 8 characters, may hold `=` and garbage
    out: Vec<u8>, // scratch, grown to the largest group run asked for
}

/// The alphabet tables for `--base32hex` decoding, per GNU's
/// `base32hex_decode_ctx_wrapper`: the hex digits map onto the standard base32 alphabet
/// and every other character passes through to the standard decoder — which still
/// accepts `W`…`Z` (as 22…25) and `=`. With `-i` the compaction in `do_decode`
/// (`isbase32hex || '='`) drops `W`…`Z` first. Measured: `WARN 3.14` decodes to `b2b7`
/// before the invalid input; with `-i` the same input writes nothing.
pub fn base32hex_decode_tables(ignore_garbage: bool) -> ([bool; 256], [u8; 256]) {
    let mut alpha = [false; 256];
    let mut val = [0u8; 256];
    for c in b'0'..=b'9' {
        alpha[usize::from(c)] = true;
        val[usize::from(c)] = c - b'0';
    }
    for c in b'A'..=b'V' {
        alpha[usize::from(c)] = true;
        val[usize::from(c)] = 10 + (c - b'A');
    }
    if !ignore_garbage {
        for c in b'W'..=b'Z' {
            alpha[usize::from(c)] = true;
            val[usize::from(c)] = 22 + (c - b'W');
        }
    }
    (alpha, val)
}

impl Win8Decoder {
    pub fn new(spec: Spec, ignore_garbage: bool) -> Win8Decoder {
        Win8Decoder::with_tables(
            alphabet_lookup(spec.alphabet),
            value_table(spec.alphabet),
            ignore_garbage,
        )
    }

    /// A decoder over explicit tables — `--base32hex` decoding needs them, because GNU
    /// maps the hex digits onto the standard base32 alphabet and lets every other
    /// character pass through to the standard decoder (`W`…`Z` decode as 22…25; with
    /// `-i` the compaction drops them first). Measured: `WARN 3.14` decodes to `b2b7`
    /// before the invalid input.
    pub fn with_tables(alpha: [bool; 256], val: [u8; 256], ignore_garbage: bool) -> Win8Decoder {
        Win8Decoder {
            ignore_garbage,
            alpha,
            val,
            win: Vec::new(),
            out: Vec::new(),
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let mut i = 0usize;
        while i < chunk.len() {
            let start = i;
            while i < chunk.len() && self.alpha[usize::from(chunk[i])] {
                i += 1;
            }
            if i > start {
                self.push_alphabet(&chunk[start..i], sink)?;
                continue;
            }
            let b = chunk[i];
            i += 1;
            if self.ignore_garbage {
                // The compaction keeps `=` (it may pad) and drops everything else.
                if b != b'=' {
                    continue;
                }
            } else if b == b'\n' {
                continue; // `get_8` skips newlines anywhere
            }
            // `=` or garbage: it takes its position in the window and the window decides.
            self.win.push(b);
            if self.win.len() == 8 {
                self.process_window(sink)?;
            }
        }
        Ok(())
    }

    /// Alphabet characters: fill the window being assembled, then decode whole windows in
    /// bulk and keep the tail.
    fn push_alphabet(
        &mut self,
        run: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let mut at = 0usize;
        if !self.win.is_empty() {
            let want = 8 - self.win.len();
            let take = want.min(run.len());
            self.win.extend_from_slice(&run[..take]);
            at = take;
            if self.win.len() == 8 {
                self.process_window(sink)?;
            }
        }
        let rest = &run[at..];
        let whole = rest.len() / 8 * 8;
        if whole > 0 {
            self.decode_bulk(&rest[..whole], sink)?;
        }
        if whole < rest.len() {
            self.win.extend_from_slice(&rest[whole..]);
        }
        Ok(())
    }

    /// End of input: a window that never filled is `invalid input` and writes nothing
    /// (`decode_8` needs eight characters; the flush call in `do_decode` finds fewer).
    pub fn finish(&mut self, _sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        if self.win.is_empty() {
            Ok(())
        } else {
            Err(Halt::Invalid)
        }
    }

    /// One full window, per `decode_8`.
    fn process_window(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let w = std::mem::take(&mut self.win);
        let alpha = self.alpha; // 256 bytes, copied: the checks below and the writes do not overlap
        let ok = |i: usize| alpha[usize::from(w[i])];
        if !ok(0) || !ok(1) {
            return Err(Halt::Invalid); // nothing written for this window
        }
        match (2..8).find(|&j| !ok(j)) {
            None => self.emit_group(&w, sink),
            Some(j) => {
                // `=` pads only when the rest of the window is `=`; garbage never does.
                let padded = w[j] == b'=' && w[j + 1..].iter().all(|&c| c == b'=');
                self.emit_prefix(&w[..j], sink)?;
                if padded {
                    Ok(()) // a valid padded window: `MFRG====` → `ab`
                } else {
                    Err(Halt::Invalid)
                }
            }
        }
    }

    /// A full window of eight alphabet characters: 40 bits to five bytes.
    fn decode_bulk(
        &mut self,
        input: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<(), Halt> {
        let need = input.len() / 8 * 5;
        if self.out.len() < need {
            self.out.resize(need, 0);
        }
        let val = self.val; // copied: `self.out` is borrowed mutably below
        for (o, g) in self.out[..need]
            .chunks_exact_mut(5)
            .zip(input.chunks_exact(8))
        {
            let mut v = 0u64;
            for &c in g {
                v = (v << 5) | u64::from(val[usize::from(c)]);
            }
            for (i, slot) in o.iter_mut().enumerate() {
                *slot = (v >> (32 - 8 * i)) as u8;
            }
        }
        if sink.write(&self.out[..need]) {
            Ok(())
        } else {
            Err(Halt::Stop)
        }
    }

    /// The `floor(5j/8)` bytes `j` alphabet characters (j < 8) fill — what `decode_8` has
    /// written by the time it meets padding or garbage at position `j`.
    fn emit_prefix(
        &mut self,
        g: &[u8],
        sink: &mut dyn base_common::ByteSink,
    ) -> Result<usize, Halt> {
        let mut v = 0u64;
        for &c in g {
            v = (v << 5) | u64::from(self.val[usize::from(c)]);
        }
        let nbytes = 5 * g.len() / 8;
        if self.out.len() < nbytes {
            self.out.resize(nbytes, 0);
        }
        for i in 0..nbytes {
            self.out[i] = (v >> (5 * g.len() as u32 - 8 * (i + 1) as u32)) as u8;
        }
        if sink.write(&self.out[..nbytes]) {
            Ok(nbytes)
        } else {
            Err(Halt::Stop)
        }
    }

    fn emit_group(&mut self, g: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        self.decode_bulk(g, sink)
    }
}

// ---------------------------------------------------------------------------
// Decoding: whole units, no window (base16, base2msbf, base2lsbf)
// ---------------------------------------------------------------------------

/// Decoding: base16 and the two base2 orders.
///
/// `[fresh]`, transcribed from `base16_decode_ctx`/`base2msbf_decode_ctx`/`base2lsbf_decode_ctx`
/// in GNU's `basenc.c`: unlike the base32 family there is no window — a character outside the
/// alphabet fails at once (`return false`), the bytes already formed stay written (`48!6` →
/// `H` then `invalid input`), and at end of input a dangling nibble/bit is `invalid input`
/// (spec card §7.2, §7.3). Newlines are always skipped; `=` is garbage here even with `-i`
/// (the compaction keeps it, the context rejects it — measured).
pub struct UnitDecoder {
    spec: Spec,
    ignore_garbage: bool,
    alpha: [bool; 256],
    val: [u8; 256],
    /// Characters of the unit (byte) being assembled: < `unit_chars`.
    acc: u8,
    nacc: u8,
    /// The bytes a bulk run produced, written to the sink in one call.
    outb: Vec<u8>,
}

impl UnitDecoder {
    pub fn new(spec: Spec, ignore_garbage: bool) -> UnitDecoder {
        UnitDecoder {
            spec,
            ignore_garbage,
            alpha: alphabet_lookup(spec.alphabet),
            val: value_table(spec.alphabet),
            acc: 0,
            nacc: 0,
            outb: Vec::new(),
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let mut i = 0usize;
        while i < chunk.len() {
            let start = i;
            while i < chunk.len() && self.alpha[usize::from(chunk[i])] {
                i += 1;
            }
            if i > start {
                self.push_run(&chunk[start..i], sink)?;
                continue;
            }
            let b = chunk[i];
            i += 1;
            if self.ignore_garbage && b != b'=' {
                continue; // the compaction keeps `=`; the context below rejects it
            }
            if b == b'\n' && !self.ignore_garbage {
                continue;
            }
            // Garbage (or `=`): fail at once; the bytes formed so far stay written.
            self.acc = 0;
            self.nacc = 0;
            return Err(Halt::Invalid);
        }
        Ok(())
    }

    /// A run of alphabet characters: fill the byte being formed, decode the whole bytes in
    /// bulk, keep the shorter tail. The byte stream is what pushing the characters one at
    /// a time gives; only the number of `sink.write` calls changes (G10: the one-at-a-time
    /// form measured 3x GNU over 100 MiB).
    fn push_run(&mut self, run: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let spec = self.spec;
        let per = out_group(&spec);
        let mut at = 0usize;
        if self.nacc > 0 {
            let take = (per - self.nacc as usize).min(run.len());
            let val = self.val;
            for &b in &run[..take] {
                self.push_val(val[usize::from(b)], sink)?;
            }
            at = take;
        }
        let rest = &run[at..];
        let whole = rest.len() / per * per;
        if whole > 0 {
            let need = whole / per;
            if self.outb.len() < need {
                self.outb.resize(need, 0);
            }
            for (k, g) in rest[..whole].chunks_exact(per).enumerate() {
                let mut acc = 0u8;
                if spec.lsbf {
                    for (j, &c) in g.iter().enumerate() {
                        acc |= self.val[usize::from(c)] << (j * spec.bits as usize);
                    }
                } else {
                    for &c in g {
                        acc = (acc << spec.bits) | self.val[usize::from(c)];
                    }
                }
                self.outb[k] = acc;
            }
            if !sink.write(&self.outb[..need]) {
                return Err(Halt::Stop);
            }
        }
        if whole < rest.len() {
            let val = self.val;
            for &b in &rest[whole..] {
                self.push_val(val[usize::from(b)], sink)?;
            }
        }
        Ok(())
    }

    fn push_val(&mut self, v: u8, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        let spec = self.spec;
        if spec.lsbf {
            // `base2lsbf_decode_ctx`: `octet |= bit << ctx->i`, i counting up.
            self.acc |= v << (self.nacc as u32 * spec.bits);
        } else {
            // `base2msbf_decode_ctx`/`base16_decode_ctx`: the top bits first.
            self.acc = (self.acc << spec.bits) | v;
        }
        self.nacc += 1;
        if self.nacc as usize == out_group(&spec) {
            if !sink.write(&[self.acc]) {
                return Err(Halt::Stop);
            }
            self.acc = 0;
            self.nacc = 0;
        }
        Ok(())
    }

    /// End of input: a dangling nibble or bits are `invalid input` and write nothing more.
    pub fn finish(&mut self, _sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        if self.nacc == 0 {
            Ok(())
        } else {
            Err(Halt::Invalid)
        }
    }
}

impl Codec for Encoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Encoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Encoder::finish(self, sink)
    }
}

impl Codec for Win4Decoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Win4Decoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Win4Decoder::finish(self, sink)
    }
}

impl Codec for Win8Decoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Win8Decoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        Win8Decoder::finish(self, sink)
    }
}

impl Codec for UnitDecoder {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        UnitDecoder::feed(self, chunk, sink)
    }
    fn finish(&mut self, sink: &mut dyn base_common::ByteSink) -> Result<(), Halt> {
        UnitDecoder::finish(self, sink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::base_common::Codec;

    /// Cut `data` into chunks of `size`, which is what `run()` does with whatever
    /// `Input::chunks` hands it.
    fn chunks_of(data: &[u8], size: usize) -> Vec<&[u8]> {
        data.chunks(size.max(1)).collect()
    }

    fn enc(spec: Spec, data: &[u8], wrap: usize, chunk: usize) -> (Vec<u8>, bool) {
        let mut e = Encoder::new(spec, wrap);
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
        make: fn(Spec, bool) -> Box<dyn Codec>,
        spec: Spec,
        data: &[u8],
        ig: bool,
        chunk: usize,
    ) -> (Vec<u8>, bool) {
        let mut d = make(spec, ig);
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

    fn w4(spec: Spec, ig: bool) -> Box<dyn Codec> {
        Box::new(Win4Decoder::new(spec, spec.alphabet == BASE64URL, ig))
    }
    fn w8(spec: Spec, ig: bool) -> Box<dyn Codec> {
        Box::new(Win8Decoder::new(spec, ig))
    }
    fn unit(spec: Spec, ig: bool) -> Box<dyn Codec> {
        Box::new(UnitDecoder::new(spec, ig))
    }

    /// The vectors GNU 9.4 was measured to produce (spec card §7 and the job's probes).
    #[test]
    fn gnu_vectors() {
        for (spec, input, want) in [
            (BASE64_SPEC, "hi?".as_bytes(), "aGk/\n".as_bytes()),
            (BASE64URL_SPEC, "hi?".as_bytes(), "aGk_\n".as_bytes()),
            (BASE32_SPEC, "hi?".as_bytes(), b"NBUT6===\n"),
            (BASE32HEX_SPEC, "hi?".as_bytes(), b"D1KJU===\n"),
            (
                BASE16_SPEC,
                b"Hello, World!",
                b"48656C6C6F2C20576F726C6421\n",
            ),
            (BASE2MSBF_SPEC, b"Hi", b"0100100001101001\n"),
            (BASE2LSBF_SPEC, b"Hi", b"0001001010010110\n"),
            (BASE32_SPEC, b"xyz", b"PB4XU===\n"),
            (BASE32_SPEC, b"nice>base?", b"NZUWGZJ6MJQXGZJ7\n"),
            (BASE32HEX_SPEC, b"nice>base?", b"DPKM6P9UC9GN6P9V\n"),
        ] {
            assert_eq!(enc(spec, input, 76, usize::MAX).0, want, "{input:?}");
        }
        // Decoding the same, and the measured edge rules.
        assert_eq!(
            dec(w4, BASE64_SPEC, b"aGk/\n", false, usize::MAX),
            (b"hi?".to_vec(), true)
        );
        assert_eq!(
            dec(w4, BASE64URL_SPEC, b"aGk_", false, usize::MAX),
            (b"hi?".to_vec(), true)
        );
        // base64url rejects the standard alphabet's `+`/`/` whole (basenc.c).
        assert_eq!(
            dec(w4, BASE64URL_SPEC, b"aGk/aGk_", false, usize::MAX),
            (Vec::new(), false)
        );
        assert_eq!(
            dec(w8, BASE32_SPEC, b"NBUT6===\n", false, usize::MAX),
            (b"hi?".to_vec(), true)
        );
        assert_eq!(
            dec(w8, BASE32HEX_SPEC, b"D1KJU===\n", false, usize::MAX),
            (b"hi?".to_vec(), true)
        );
        assert_eq!(
            dec(unit, BASE16_SPEC, b"48656C6C6F", false, usize::MAX),
            (b"Hello".to_vec(), true)
        );
        assert_eq!(
            dec(unit, BASE2MSBF_SPEC, b"0100100001101001", false, usize::MAX),
            (b"Hi".to_vec(), true)
        );
        assert_eq!(
            dec(unit, BASE2LSBF_SPEC, b"0001001010010110", false, usize::MAX),
            (b"Hi".to_vec(), true)
        );
        // §7.3: lower case base16 writes the valid prefix, then fails.
        assert_eq!(
            dec(unit, BASE16_SPEC, b"68656c6c6f", false, usize::MAX),
            (b"he".to_vec(), false)
        );
        // §7.2: a bit count that is not a multiple of 8.
        assert_eq!(
            dec(unit, BASE2MSBF_SPEC, b"1", false, usize::MAX),
            (Vec::new(), false)
        );
    }

    /// The base32 window rules, each measured against GNU 9.4 (see NOTES.md).
    #[test]
    fn the_base32_window_rules() {
        for (input, want, ok) in [
            ("MFRGGZDF", "abcde".as_bytes().to_vec(), true),
            ("MFRGGZD", Vec::new(), false), // a partial window at EOF writes nothing
            ("MFRGG!ZDF", "abc".as_bytes().to_vec(), false), // garbage inside a full window: prefix
            ("MFRGGZDF=MFRG", "abcde".as_bytes().to_vec(), false), // `=` after a full window
            ("MFRGGZD=", "abcd".as_bytes().to_vec(), true), // 7 + one `=`
            ("MFRGG===", "abc".as_bytes().to_vec(), true), // 5 + three
            ("MFRG====", "ab".as_bytes().to_vec(), true), // 4 + four
            ("M===", Vec::new(), false),    // fewer than two characters before `=`
            ("====", Vec::new(), false),
            ("MFRGGZD=AB", "abcd".as_bytes().to_vec(), false), // data after padding
            ("MFRGGZD==", "abcd".as_bytes().to_vec(), false), // one `=` too many: the tail is a window
            ("=MFRGGZDF", Vec::new(), false),
            ("MFRGGZDFMFRGGZD=", "abcdeabcd".as_bytes().to_vec(), true),
            ("MFRG\nGZD=", "abcd".as_bytes().to_vec(), true), // newlines are skipped anywhere
            ("MFRGGZD=F", "abcd".as_bytes().to_vec(), false),
        ] {
            let (got, good) = dec(w8, BASE32_SPEC, input.as_bytes(), false, usize::MAX);
            assert_eq!((got, good), (want, ok), "{input:?}");
        }
        // Newlines inside a window never split it; with `-i` everything but `=` goes.
        assert_eq!(
            dec(w8, BASE32_SPEC, b"MFRG\nGZD=", false, 3),
            (b"abcd".to_vec(), true)
        );
        assert_eq!(
            dec(w8, BASE32_SPEC, b"MFRG!GZD=", true, usize::MAX),
            (b"abcd".to_vec(), true),
            "-i drops the garbage, `=` still pads"
        );
    }

    /// `--base32hex` decoding: GNU maps the hex digits onto the standard base32 alphabet
    /// and lets everything else pass through to the standard decoder, so `W`…`Z` decode
    /// as 22…25 — but `-i`'s compaction (`isbase32hex || '='`) drops them first.
    /// Measured: `WXYZMNPQ` → `b5f19b5f3a` rc 0; `WARN 3.14` → `b2b7` + invalid.
    #[test]
    fn base32hex_decode_lets_wz_through_without_ignore_garbage() {
        let (alpha, val) = base32hex_decode_tables(false);
        let mut dec = Win8Decoder::with_tables(alpha, val, false);
        let mut sink = crate::upstream::base_common::tests::Collect::to(None);
        assert_eq!(dec.feed(b"WXYZMNPQ", &mut sink), Ok(()));
        assert_eq!(dec.finish(&mut sink), Ok(()));
        assert_eq!(sink.bytes, b"\xb5\xf1\x9b\x5f\x3a".to_vec());

        let (alpha, val) = base32hex_decode_tables(false);
        let mut dec = Win8Decoder::with_tables(alpha, val, false);
        let mut sink = crate::upstream::base_common::tests::Collect::to(None);
        assert_eq!(dec.feed(b"WARN 3.14", &mut sink), Err(Halt::Invalid));
        assert_eq!(
            sink.bytes,
            b"\xb2\xb7".to_vec(),
            "the window's first four characters"
        );

        // With `-i` the compaction drops `W`…`Z`: only `0-9A-V` and `=` survive.
        let (alpha, val) = base32hex_decode_tables(true);
        let mut dec = Win8Decoder::with_tables(alpha, val, true);
        let mut sink = crate::upstream::base_common::tests::Collect::to(None);
        assert_eq!(dec.feed(b"WXYZMNPQ", &mut sink), Ok(()));
        assert_eq!(dec.finish(&mut sink), Err(Halt::Invalid));
        assert!(sink.bytes.is_empty(), "four characters never fill a window");
        assert!(!alpha[usize::from(b'W')], "`W` is not a base32hex digit");
        assert!(alpha[usize::from(b'M')], "`M` is");
    }

    /// `-i` on `--base64url`: GNU's compaction drops `+` and `/` before decoding, so
    /// they are garbage like any other. Without `-i` the wrapper rejects the whole
    /// buffer on either character. Measured: `WARN314d/x` → 6 bytes + invalid.
    #[test]
    fn base64url_ignore_garbage_drops_plus_and_slash() {
        let (got, good) = dec(w4, BASE64URL_SPEC, b"WARN314d/x", true, usize::MAX);
        assert_eq!((got, good), (b"\x58\x04\x4d\xdf\x5e\x1d".to_vec(), false));
        // Without `-i` the same input is rejected at once, writing nothing.
        let (got, good) = dec(w4, BASE64URL_SPEC, b"WARN314d/x", false, usize::MAX);
        assert_eq!((got, good), (Vec::new(), false));
    }

    /// The base16/base2 at-once rules, measured: garbage fails immediately, a dangling unit
    /// at end of input fails, `=` is garbage even with `-i`.
    #[test]
    fn the_unit_rules() {
        for (spec, input, want, ok) in [
            (BASE16_SPEC, "48!6".as_bytes(), b"H".to_vec(), false),
            (BASE16_SPEC, "486".as_bytes(), b"H".to_vec(), false), // a dangling nibble: the byte formed stays written (measured)
            (BASE16_SPEC, "48\n65".as_bytes(), b"He".to_vec(), true),
            (BASE2MSBF_SPEC, "01010101=".as_bytes(), b"U".to_vec(), false),
            (BASE2MSBF_SPEC, "0101010".as_bytes(), Vec::new(), false),
            (
                BASE2LSBF_SPEC,
                "01010101".as_bytes(),
                b"\xaa".to_vec(),
                true,
            ), // bits out LSB first
        ] {
            let (got, good) = dec(unit, spec, input, false, usize::MAX);
            assert_eq!((got, good), (want, ok), "{input:?}");
        }
        // `-i` keeps `=` (the compaction) but the context rejects it — measured.
        assert_eq!(
            dec(unit, BASE16_SPEC, b"48=65", true, usize::MAX),
            (b"H".to_vec(), false)
        );
        // ... and drops everything else.
        assert_eq!(
            dec(unit, BASE16_SPEC, b"48 65", true, usize::MAX),
            (b"He".to_vec(), true)
        );
    }

    /// The chunk boundaries must not be visible: the same bytes in, the same bytes out, at
    /// any read size.
    #[test]
    fn nothing_depends_on_the_chunk_boundaries() {
        let cases: Vec<Vec<u8>> = vec![
            vec![],
            b"a".to_vec(),
            b"abc".to_vec(),
            b"hello world\n".to_vec(),
            (0u8..=255).collect(),
            vec![b'q'; 1000],
        ];
        let encoders = [
            BASE64_SPEC,
            BASE64URL_SPEC,
            BASE32_SPEC,
            BASE32HEX_SPEC,
            BASE16_SPEC,
            BASE2MSBF_SPEC,
            BASE2LSBF_SPEC,
        ];
        for spec in encoders {
            for data in &cases {
                for wrap in [0, 1, 4, 76] {
                    let want = enc(spec, data, wrap, usize::MAX);
                    for chunk in [1, 2, 3, 5, 7, 64, 999] {
                        assert_eq!(enc(spec, data, wrap, chunk), want, "{chunk}-byte chunks");
                    }
                }
            }
        }
        type MakeDecoder = fn(Spec, bool) -> Box<dyn Codec>;
        let decoders: [(MakeDecoder, Spec); 7] = [
            (w4, BASE64_SPEC),
            (w4, BASE64URL_SPEC),
            (w8, BASE32_SPEC),
            (w8, BASE32HEX_SPEC),
            (unit, BASE16_SPEC),
            (unit, BASE2MSBF_SPEC),
            (unit, BASE2LSBF_SPEC),
        ];
        for (make, spec) in decoders {
            // Encode, then decode at every chunk size: the round trip must hold and not
            // depend on where the chunks fall.
            let data: Vec<u8> = (0u32..200).map(|i| (i * 31 + i / 7) as u8).collect();
            let (encoded, ok) = enc(spec, &data, 76, 13);
            assert!(ok);
            let want = dec(make, spec, &encoded, false, usize::MAX);
            assert_eq!(want.0, data);
            assert!(want.1);
            for chunk in [1, 2, 3, 5, 7, 16, 999] {
                assert_eq!(
                    dec(make, spec, &encoded, false, chunk),
                    want,
                    "{chunk}-byte chunks"
                );
            }
            // Garbage at every position keeps its meaning at every chunk size.
            for ig in [false, true] {
                let mut with = encoded.clone();
                with.insert(encoded.len() / 2, b'!');
                let want = dec(make, spec, &with, ig, usize::MAX);
                for chunk in [1, 3, 7, 999] {
                    assert_eq!(
                        dec(make, spec, &with, ig, chunk),
                        want,
                        "{chunk}-byte chunks"
                    );
                }
            }
        }
    }

    /// A round trip through both, at awkward wrap columns.
    #[test]
    fn encode_then_decode_returns_the_input() {
        let data: Vec<u8> = (0u32..300).map(|i| (i * 7 + i / 11) as u8).collect();
        for spec in [
            BASE64_SPEC,
            BASE64URL_SPEC,
            BASE32_SPEC,
            BASE32HEX_SPEC,
            BASE16_SPEC,
            BASE2MSBF_SPEC,
            BASE2LSBF_SPEC,
        ] {
            for wrap in [0, 1, 2, 4, 5, 10, 76, 77, 1000] {
                let (encoded, _) = enc(spec, &data, wrap, 13);
                let make = match spec.bits {
                    6 => w4 as fn(Spec, bool) -> Box<dyn Codec>,
                    5 => w8,
                    _ => unit,
                };
                for chunk in [1, 3, 4, 17] {
                    let (back, ok) = dec(make, spec, &encoded, false, chunk);
                    assert!(ok, "{spec:?} wrap {wrap}, {chunk}-byte chunks");
                    assert_eq!(back, data, "{spec:?} wrap {wrap}, {chunk}-byte chunks");
                }
            }
        }
    }
}
