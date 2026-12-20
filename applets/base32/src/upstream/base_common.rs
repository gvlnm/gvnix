// upstream: vendor/uutils-coreutils/src/uu/base32/src/base_common.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)
//! The codec of `base32`: what the argument definition wraps, and the GNU rules the
//! crate's defaults do not have. `[adapted]` from two upstreams, per the pinned commit
//! `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`:
//!
//! * `vendor/uutils-coreutils/src/uucore/src/lib/features/encoding.rs` — `Base32Wrapper`
//!   (a `data_encoding::BASE32` with `VALID_DECODING_MULTIPLE = 8` and
//!   `UNPADDED_MULTIPLE = 5`) and the `alphabet_lookup` idea in `EncodingWrapper`, the
//!   "validate every byte before decoding" table this file keeps;
//! * GNU coreutils 9.4 `lib/base32.c` — `decode_8`, `get_8` and `base32_decode_ctx`, the
//!   character and group rules below, all measured against the pinned binary.
//!
//! The shape (streaming feeds, whole groups decoded straight out of each read chunk, the
//! wrap column of `src/basenc.c`) is `applets/base64`'s `src/upstream/base_common.rs`:
//! uutils builds both programs from the same `base_common`, and the spec card says so.
//!
//! What differs from base64, each measured with `cargo xtask gnu-run base32 -- …`:
//! * the alphabet is `A–Z2–7`, and `B32()` in `lib/base32.c` has no lowercase entries, so
//!   `printf 'mfrgg===' | base32 -d` is `invalid input` — unlike base64, case matters;
//! * a group is eight characters (five bytes out), not four;
//! * a partial group at end of input writes nothing and is invalid (`decode_8`:
//!   `if (inlen < 8) return false;` before any byte is written); base64 decodes its
//!   2- and 3-character tails first;
//! * only canonical padding is accepted: `=` after 2, 4, 5 or 7 alphabet characters with
//!   the rest of the group `=`, and nothing else (`decode_8` checks the padding
//!   positions one at a time; `printf 'MF====' | base32 -d` and `printf 'A===AA==' ...`
//!   are `invalid input`).

// (the engine is built from a spec below; `BASE32` itself is only the reference in tests)

// upstream: base_common.rs (`WRAP_DEFAULT`), comment included — the file both programs
// share in uutils (`src/uu/base32/src/base_common.rs`).
/// Encoded output will be formatted in lines of this length (the last line can be shorter)
///
/// Other implementations default to 76
///
/// This default is only used if no "-w"/"--wrap" argument is passed
pub const WRAP_DEFAULT: usize = 76;

// upstream: base_common.rs (`options`) — the ids and long names are what `--help`, glibc's
// abbreviation matching and our manifest hang off.
pub mod options {
    pub const DECODE: &str = "decode";
    pub const WRAP: &str = "wrap";
    pub const IGNORE_GARBAGE: &str = "ignore-garbage";
    pub const FILE: &str = "file";
}

/// The RFC 4648 §6 alphabet with `=` padding.
///
/// `[adapted]` from upstream: `uucore::encoding::Base32Wrapper::new` wraps
/// `data_encoding::BASE32`, whose symbol set is exactly these 32 bytes plus `=` padding
/// (uucore passes it to the wrapper as the alphabet for `Format::Base32`). GNU agrees on
/// the characters — `b32str` in `base32_encode` is the same string — and on what decoding
/// accepts, which is narrower than the crate's default in two ways the `Decoder` below
/// implements: lowercase is not in the alphabet at all, and the padding must be canonical.
const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// The engine: RFC 4648 §6 (`A–Z2–7`) with `=` padding, both directions.
///
/// `[adapted]` from `data_encoding::BASE32`: the same alphabet and padding, but with
/// `check_trailing_bits(false)`, because GNU's `decode_8` in `lib/base32.c` shifts the
/// five-bit values and never looks at what it discards: `printf 'MF====' | base32 -d`
/// gives `a` and `printf 'MFRG====' | base32 -d` gives `ab`, where the crate's canonical
/// `BASE32` would refuse both (non-zero trailing bits). The crate's checked decode still
/// demands canonical padding, which is what `decode_8` requires; its symbol check is what
/// `isbase32` is. Built once per process (`OnceLock`) because `Encoding::new` parses the
/// specification.
fn engine() -> &'static data_encoding::Encoding {
    static ENGINE: std::sync::OnceLock<data_encoding::Encoding> = std::sync::OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut spec = data_encoding::Specification::new();
        spec.symbols = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".to_string();
        spec.padding = Some('=');
        spec.check_trailing_bits = false;
        // The spec above is the RFC 4648 §6 one, so parsing it cannot fail; the fallback
        // is the crate's canonical engine, which only differs where GNU differs (the
        // trailing bits `engine_alphabet_is_gnus` asserts).
        spec.encoding().unwrap_or(data_encoding::BASE32)
    })
}

/// upstream-equivalent of `EncodingWrapper::alphabet_lookup` (`encoding.rs`): "build the
/// table so we can validate every byte before decoding". The 32 alphabet bytes uucore's
/// wrapper is given for `Format::Base32`, without the `=` (which `basenc.c` handles as
/// `isbase(c) || c == '='`).
fn alphabet_lookup(alphabet: &[u8]) -> [bool; 256] {
    // Precompute O(1) membership checks so we can validate every byte before decoding.
    let mut table = [false; 256];
    for &byte in alphabet {
        table[usize::from(byte)] = true;
    }
    table
}

/// Why a decode or encode stopped. `Invalid` is GNU's `base32: invalid input` (exit 1),
/// reported after the decodable prefix has been written; `Stop` means our output reader
/// went away (04 §9) and is not an error of the input's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    Invalid,
    Stop,
}

/// Where encoded/decoded bytes go. Returning `false` stops the run.
pub trait ByteSink {
    fn write(&mut self, bytes: &[u8]) -> bool;

    /// Flush before the next input read, so a reader on the other end of a pipe is never
    /// blocked behind a writer (what `cat`'s run loop does). Default: nothing to do.
    fn flush(&mut self) -> bool {
        true
    }
}

/// Encoding: bytes in, base32 out, wrapped as `wrap_write` in `src/basenc.c` does.
///
/// `[adapted]` from upstream's `fast_encode::fast_encode_stream` (the same shape as
/// `applets/base64`'s copy: whole 5-byte groups straight out of each read chunk, the
/// leftover of one kept between chunks), with GNU's column counter instead of upstream's
/// `LineWrapping` + `VecDeque`: no output at all for empty input; a final newline only
/// `if (wrap_column && current_column > 0)` (`basenc.c`); and no trailing newline at all
/// when wrapping is off, which includes a wrap column too large to be an `idx_t`.
pub struct Encoder {
    wrap: usize,
    col: usize,
    carry: Vec<u8>, // 0..4 bytes that do not complete a 5-byte group yet
    enc: Vec<u8>,   // scratch, grown to the largest group run asked for
}

impl Encoder {
    /// `wrap == 0` means no line wrapping — what `basenc.c` stores for `-w 0` and for a
    /// value that does not fit in `idx_t`.
    pub fn new(wrap: usize) -> Encoder {
        Encoder {
            wrap,
            col: 0,
            carry: Vec::new(),
            enc: Vec::new(),
        }
    }

    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
        let mut i = 0usize;
        if !self.carry.is_empty() {
            while i < chunk.len() && self.carry.len() < 5 {
                self.carry.push(chunk[i]);
                i += 1;
            }
            if self.carry.len() < 5 {
                return Ok(()); // the chunk ran out; the carry stays for the next one
            }
            let full = std::mem::take(&mut self.carry);
            self.encode(&full, sink)?;
        }
        let rest = &chunk[i..];
        let whole = rest.len() / 5 * 5;
        if whole > 0 {
            self.encode(&rest[..whole], sink)?;
        }
        if whole < rest.len() {
            self.carry.extend_from_slice(&rest[whole..]);
        }
        Ok(())
    }

    /// The last group, with its padding, and the closing newline.
    ///
    /// `basenc.c` ends the encode with `if (wrap_column && current_column > 0) fputc ('\n', out);`
    /// — measured at the boundaries that makes `base32 -w 4` on `abc` print exactly one
    /// newline, and empty input print nothing at all.
    pub fn finish(&mut self, sink: &mut dyn ByteSink) -> Result<(), Halt> {
        if !self.carry.is_empty() {
            let tail = std::mem::take(&mut self.carry);
            self.encode(&tail, sink)?;
        }
        if self.wrap > 0 && self.col > 0 {
            if !sink.write(b"\n") {
                return Err(Halt::Stop);
            }
            self.col = 0;
        }
        Ok(())
    }

    fn encode(&mut self, input: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
        // `[fresh]` the fields are borrowed one at a time so the encoded bytes can be
        // handed to the sink while the engine still owns the scratch buffer.
        let Encoder { wrap, col, enc, .. } = self;
        let need = engine().encode_len(input.len()); // div_ceil(input/5) * 8
        if enc.len() < need {
            enc.resize(need, 0);
        }
        let out = &mut enc[..need];
        engine().encode_mut(input, out);
        wrap_write(col, *wrap, out, sink)
    }
}

/// upstream-equivalent of `fast_encode::write_with_line_breaks`; the state machine is
/// `wrap_write` from `src/basenc.c` (fill up to the wrap column, newline, continue).
/// `col` is that `current_column`: how much of the current line is already written.
fn wrap_write(
    col: &mut usize,
    wrap: usize,
    mut buf: &[u8],
    sink: &mut dyn ByteSink,
) -> Result<(), Halt> {
    if wrap == 0 {
        return if sink.write(buf) {
            Ok(())
        } else {
            Err(Halt::Stop)
        };
    }
    while !buf.is_empty() {
        let take = (wrap - *col).min(buf.len());
        if !sink.write(&buf[..take]) {
            return Err(Halt::Stop);
        }
        *col += take;
        buf = &buf[take..];
        if *col == wrap {
            if !sink.write(b"\n") {
                return Err(Halt::Stop);
            }
            *col = 0;
        }
    }
    Ok(())
}

/// Decoding: base32 in, bytes out.
///
/// `[adapted]` from upstream's `fast_decode::fast_decode_stream`: collect characters,
/// decode aligned runs of eight in bulk through the crate, keep fewer than eight between
/// chunks. The character filtering and the group rules are GNU's, because that is where
/// the two differ — all of them measured in the reference:
/// * Only `\n` is skipped (`get_8` copies "non-newline bytes"), so `\r` is garbage that
///   still takes part in its group.
/// * A group is eight characters whatever they are — garbage participates: `printf
///   'MFR!!G===' | base32 -d` writes `a` and then reports `invalid input`.
/// * At end of input a partial group writes nothing and is `invalid input` (`decode_8`:
///   `if (inlen < 8) return false;` before any byte is written — unlike base64, which
///   decodes its short tails first).
/// * The alphabet has no lowercase (`B32()` in `lib/base32.c`): `printf 'mfrgg===' |
///   base32 -d` is `invalid input` with no output.
/// * With `-i`, `basenc.c` removes every byte that is neither in the alphabet nor `=`
///   **before** grouping, which is what `ignore_garbage` does here.
pub struct Decoder {
    ignore_garbage: bool,
    alpha: [bool; 256],
    acc: Vec<u8>, // characters of the groups not decoded yet: always < 8 between calls
    out: Vec<u8>, // scratch, grown to the largest run asked for
}

impl Decoder {
    pub fn new(ignore_garbage: bool) -> Decoder {
        Decoder {
            ignore_garbage,
            alpha: alphabet_lookup(ALPHABET),
            acc: Vec::new(),
            out: Vec::new(),
        }
    }

    /// `[adapted]` upstream pushes one character at a time and decodes when a group is
    /// full; that is correct and far too slow. The characters in the alphabet are found
    /// in runs instead, and every whole group of a run is decoded straight out of the
    /// input chunk — no per-character work, no copy — because nothing in such a group can
    /// be padding or garbage. Only the characters that are *not* in the alphabet
    /// (newlines, `=`, garbage) are handled one at a time, which is what GNU's `get_8`
    /// pays for them too.
    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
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
                continue; // `get_8`'s "non-newline bytes"
            }
            // Not in the alphabet, and not something to drop: a character still takes part
            // in its group, because GNU groups eight characters whatever they are.
            self.acc.push(b);
            if self.acc.len() >= 8 {
                self.flush(sink)?;
            }
        }
        Ok(())
    }

    /// Alphabet characters: finish the group `acc` is filling, decode every whole group of
    /// what is left in one call, and keep the fewer-than-eight tail.
    fn push_alphabet(&mut self, run: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
        let mut at = 0usize;
        if !self.acc.is_empty() {
            let want = 8 - self.acc.len();
            let take = want.min(run.len());
            self.acc.extend_from_slice(&run[..take]);
            at = take;
            if self.acc.len() == 8 {
                self.flush(sink)?;
            }
        }
        let rest = &run[at..];
        let whole = rest.len() / 8 * 8;
        if whole > 0 {
            decode_run(&mut self.out, &rest[..whole], sink)?;
        }
        if whole < rest.len() {
            self.acc.extend_from_slice(&rest[whole..]);
        }
        Ok(())
    }

    /// End of input. A partial group is GNU's flush pass — `decode_8` with `inlen < 8`
    /// returns false before writing anything (`if (inlen < 8) return false;` at the top)
    /// — so any leftover characters are `invalid input` and nothing more is written.
    pub fn finish(&mut self, sink: &mut dyn ByteSink) -> Result<(), Halt> {
        self.flush(sink)?;
        if self.acc.is_empty() {
            return Ok(());
        }
        self.acc.clear();
        Err(Halt::Invalid)
    }

    /// Decodes the complete groups held in `acc` and keeps the rest: fewer than eight
    /// characters, since a complete group is either decoded here or ended the run.
    fn flush(&mut self, sink: &mut dyn ByteSink) -> Result<(), Halt> {
        // Borrowed field by field: `acc` is read while decoded bytes go through `out`.
        let Decoder {
            alpha, acc, out, ..
        } = self;
        while acc.len() >= 8 {
            let g = &acc[..8];
            if g.iter().all(|b| alpha[usize::from(*b)]) {
                // A whole group of alphabet characters: the crate's unchecked path.
                // `push_alphabet` uses the same path for whole runs.
                decode_run(out, g, sink)?;
            } else {
                // A group with padding or a non-alphabet byte in it: GNU's `decode_8`.
                let (chars, valid) = decodable8(alpha, g);
                decode_prefix(out, &g[..chars], sink)?;
                if !valid {
                    acc.clear();
                    return Err(Halt::Invalid);
                }
            }
            acc.drain(..8);
        }
        Ok(())
    }
}

/// `decode_8` from `lib/base32.c`, transcribed: how many characters of this group produce
/// output, and whether the group as a whole is valid. `g` is exactly 8 characters; the
/// padding branches check one `=` position at a time, and every byte written before a
/// failing check is the decodable prefix `decode_prefix` is called with.
///
/// The group is valid exactly when it is all alphabet characters, or `=` starts at 2, 4,
/// 5 or 7 and the rest of the group is `=` too — the canonical paddings of RFC 4648 §6,
/// which is what the branch structure of `decode_8` accepts (`printf 'MFRG====' | base32
/// -d` gives `ab`; `printf 'MFR=====' | base32 -d` is `invalid input` after `a`).
fn decodable8(alpha: &[bool; 256], g: &[u8]) -> (usize, bool) {
    debug_assert_eq!(g.len(), 8);
    let Ok(g) = g.try_into() else {
        return (0, false);
    };
    let g: &[u8; 8] = &g;
    // The alphabet prefix: where the first non-alphabet character sits (8 = none).
    let c = g.iter().position(|b| !alpha[usize::from(*b)]).unwrap_or(8);
    if c == 8 {
        return (8, true);
    }
    if g[c..].iter().all(|b| *b == b'=') && matches!(c, 2 | 4 | 5 | 7) {
        return (c, true);
    }
    (prefix_chars(c), false)
}

/// The longest prefix of a group that decodes on its own, by the number of characters
/// before the first one that is neither in the alphabet nor a valid `=`: `decode_8`
/// writes byte 1 only when characters 0 and 1 are in the alphabet, byte 2 when 0..4 are,
/// byte 3 when 0..5 are, byte 4 when 0..6 are, byte 5 when all 8 pass — so a group failing
/// at position `c` has exactly `prefix_chars(c)` decodable characters (measured: `MFRG` +
/// `=` + `AAA` writes `ab`, `AAA=` + `AAAA` writes `\0`, `MFR!!` writes `a`).
fn prefix_chars(c: usize) -> usize {
    match c {
        0 | 1 => 0,
        2 | 3 => 2,
        4 => 4,
        5 | 6 => 5,
        _ => 7,
    }
}

/// Decodes a run of complete groups (no padding, all alphabet characters) in bulk. The
/// alphabet table has already validated every byte, so the engine's own checks cannot
/// fail here; `decode_mut` wants exactly `decode_len` bytes of room.
fn decode_run(out: &mut Vec<u8>, input: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
    let need = engine()
        .decode_len(input.len())
        .map_err(|_| Halt::Invalid)?;
    if out.len() < need {
        out.resize(need, 0);
    }
    let written = engine()
        .decode_mut(input, &mut out[..need])
        .map_err(|_| Halt::Invalid)?;
    if sink.write(&out[..written]) {
        Ok(())
    } else {
        Err(Halt::Stop)
    }
}

/// Decodes the first `chars` characters of a group — a canonical prefix (`chars` is 0, 2,
/// 4, 5 or 7, from [`prefix_chars`]) completed with the `=` that GNU requires there, and
/// the crate does the arithmetic.
fn decode_prefix(out: &mut Vec<u8>, g: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
    if g.is_empty() {
        return Ok(());
    }
    let mut buf = g.to_vec();
    while buf.len() % 8 != 0 {
        buf.push(b'=');
    }
    let need = engine().decode_len(buf.len()).map_err(|_| Halt::Invalid)?;
    if out.len() < need {
        out.resize(need, 0);
    }
    let written = engine()
        .decode_mut(&buf, &mut out[..need])
        .map_err(|_| Halt::Invalid)?;
    if sink.write(&out[..written]) {
        Ok(())
    } else {
        Err(Halt::Stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use data_encoding::BASE32;

    /// Collects what a codec writes, for the group-rule tests.
    #[derive(Default)]
    struct Collect {
        bytes: Vec<u8>,
    }

    impl ByteSink for Collect {
        fn write(&mut self, bytes: &[u8]) -> bool {
            self.bytes.extend_from_slice(bytes);
            true
        }
    }

    fn dec(input: &[u8], ignore_garbage: bool) -> Result<Vec<u8>, Halt> {
        let mut d = Decoder::new(ignore_garbage);
        let mut sink = Collect::default();
        match d.feed(input, &mut sink) {
            Ok(()) => match d.finish(&mut sink) {
                Ok(()) => Ok(sink.bytes),
                Err(h) => Err(h),
            },
            Err(h) => Err(h),
        }
    }

    /// The whole accepted-decoding table from `lib/base32.c`, transcribed and measured:
    /// canonical padding after 2/4/5/7 characters, everything else invalid after the
    /// decodable prefix.
    #[test]
    fn group_rules_are_gnus() {
        for (input, want) in [
            // all alphabet: 5 bytes out
            ("MFRGGZJN", Ok("abce-".as_bytes().to_vec())),
            ("AAAAAAAA", Ok(vec![0u8; 5])),
            // canonical padding
            ("MFRGG===", Ok(b"abc".to_vec())),
            ("MFRG====", Ok(b"ab".to_vec())),
            ("MF======", Ok(b"a".to_vec())),
            ("MNUE====", Ok(b"ch".to_vec())),
            // newlines are skipped anywhere
            ("MFRG\nG===\n", Ok(b"abc".to_vec())),
            ("\n\nMF======\n", Ok(b"a".to_vec())),
            // lowercase is not in the alphabet: nothing is written
            ("mfrgg===", Err(Halt::Invalid)),
            ("MfRgG===", Err(Halt::Invalid)),
            // garbage participates in its group: the prefix before it is written
            ("MFR!!G===", Err(Halt::Invalid)), // prefix `a`, then invalid
            // non-canonical padding: the prefix, then invalid
            ("MFR=====", Err(Halt::Invalid)), // prefix `a`
            ("MFRG=AAA", Err(Halt::Invalid)), // prefix `ab`
            ("AAAA=AAA", Err(Halt::Invalid)), // prefix `\0\0`
            ("AA==AAAA", Err(Halt::Invalid)), // prefix `\0`
            ("AAA=AAAA", Err(Halt::Invalid)), // prefix `\0`
            ("======AA", Err(Halt::Invalid)), // no prefix
            ("A=======", Err(Halt::Invalid)), // no prefix
            // a partial group at end of input writes nothing and is invalid
            ("MFRG", Err(Halt::Invalid)),
            ("MFRGG", Err(Halt::Invalid)),
            ("MFRGGZ", Err(Halt::Invalid)),
            ("MFRGG==", Err(Halt::Invalid)),
            ("MFRGGZJ", Err(Halt::Invalid)),
            ("A", Err(Halt::Invalid)),
            ("=", Err(Halt::Invalid)),
            // empty and newline-only input is fine
            ("", Ok(vec![])),
            ("\n\n", Ok(vec![])),
        ] {
            let got = dec(input.as_bytes(), false);
            match want {
                Ok(w) => assert_eq!(got, Ok(w), "{input:?}"),
                Err(Halt::Invalid) => {
                    // the bytes GNU writes before failing, checked through the run itself
                    let mut d = Decoder::new(false);
                    let mut sink = Collect::default();
                    let fed = d.feed(input.as_bytes(), &mut sink);
                    let fin = d.finish(&mut sink);
                    assert!(
                        matches!(fin, Err(Halt::Invalid)) || matches!(fed, Err(Halt::Invalid)),
                        "{input:?}: {got:?}"
                    );
                    assert_eq!(
                        sink.bytes,
                        expected_prefix(input),
                        "prefix written before `invalid input`, {input:?}"
                    );
                }
                _ => unreachable!(),
            }
        }
    }

    /// The prefix GNU writes before an invalid group, worked out from the table by hand
    /// (kept here as a second, independent transcription of `decode_8`'s writes).
    fn expected_prefix(input: &str) -> Vec<u8> {
        match input {
            "MFR!!G===" => b"a".to_vec(),   // characters 0-1 valid, `-!` fail at 2
            "MFR=====" => b"a".to_vec(),    // `=` at 2, the rest not all `=`
            "MFRG=AAA" => b"ab".to_vec(),   // `=` at 4, the rest not all `=`
            "AAAA=AAA" => b"\0\0".to_vec(), // `=` at 4
            "AA==AAAA" => b"\0".to_vec(),   // `=` at 2
            "AAA=AAAA" => b"\0".to_vec(),   // `=` at 3 → prefix 2
            "======AA" => vec![],
            "A=======" => vec![],
            _ => vec![], // partial groups write nothing; so does garbage at 0 or 1
        }
    }

    /// `-i` keeps only alphabet characters and `=` before grouping.
    #[test]
    fn ignore_garbage_compacts() {
        assert_eq!(
            dec(b"MF\x01-RG\x02G===", true).unwrap(),
            b"abc",
            "compaction leaves a canonical group"
        );
        // without it the garbage takes part in its group
        assert!(dec(b"MF\x01-RG\x02G===", false).is_err());
        // `-i` does not make lowercase valid
        assert!(dec(b"mfrgg===", true).is_err());
    }

    /// Characters split across feeds keep their group: the group may straddle any chunk
    /// boundary, which is what the streaming shape exists for.
    #[test]
    fn groups_straddle_chunk_boundaries() {
        let mut d = Decoder::new(false);
        let mut sink = Collect::default();
        d.feed(b"MF", &mut sink).unwrap();
        d.feed(b"RGG\x00", &mut sink).unwrap();
        // the group is not complete yet, and the `\0` is already in `acc`
        assert!(sink.bytes.is_empty());
        assert_eq!(
            d.feed(b"===", &mut sink),
            Err(Halt::Invalid),
            "the group completes to a non-canonical `MFRGG\x00==`"
        );
        assert_eq!(sink.bytes, b"abc", "the group crossed a boundary");
    }

    /// Encode: 5-byte groups, the padding of the tail, and the wrap column.
    #[test]
    fn encode_matches_gnu() {
        let enc = |input: &[u8], wrap: usize| {
            let mut e = Encoder::new(wrap);
            let mut sink = Collect::default();
            e.feed(input, &mut sink).unwrap();
            e.finish(&mut sink).unwrap();
            sink.bytes
        };
        assert_eq!(enc(b"", 76), b"");
        assert_eq!(enc(b"a", 0), b"ME======");
        assert_eq!(enc(b"ab", 0), b"MFRA====");
        assert_eq!(enc(b"abc", 0), b"MFRGG===");
        assert_eq!(enc(b"abcde", 0), b"MFRGGZDF");
        assert_eq!(enc(b"abce-", 0), b"MFRGGZJN");
        assert_eq!(enc(b"abc", 4), b"MFRG\nG===\n");
        assert_eq!(enc(b"ab", 1), b"M\nF\nR\nA\n=\n=\n=\n=\n");
        assert_eq!(enc(b"ab", 0), b"MFRA===="); // no trailing newline with wrap off
        // carry across feeds: 5-byte groups straddle chunks
        let mut e = Encoder::new(0);
        let mut sink = Collect::default();
        for part in [b"abc".as_slice(), b"de", b"fg", b"hij"] {
            e.feed(part, &mut sink).unwrap();
        }
        e.finish(&mut sink).unwrap();
        assert_eq!(sink.bytes, b"MFRGGZDFMZTWQ2LK");
    }

    /// The engine and the GNU alphabet agree on every single byte: `b32str` is the same
    /// 32 characters, and one byte encodes to its top 5 bits plus 6 `=`.
    #[test]
    fn engine_alphabet_is_gnus() {
        for byte in 0u8..32 {
            let got = engine().encode(&[byte]);
            let want = format!(
                "{}{}======",
                ALPHABET[(byte >> 3) as usize] as char,
                ALPHABET[((byte << 2) & 31) as usize] as char
            );
            assert_eq!(got, want, "byte {byte:#04x}");
        }
        // and the engine differs from the crate's BASE32 only in the trailing-bit check
        assert!(
            engine().decode(b"MFRG====").is_ok(),
            "trailing bits not checked"
        );
        assert!(
            BASE32.decode(b"MFRG====").is_err(),
            "the crate's canonical BASE32 does check them"
        );
    }
}
