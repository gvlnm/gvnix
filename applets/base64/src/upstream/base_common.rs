// upstream: vendor/uutils-coreutils/src/uu/base32/src/base_common.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)
//
// `src/uu/base64/src/base64.rs` — the file the spec card points at — is 20 lines: it calls
// `base_common::{parse_base_cmd_args, get_input, handle_input}`, and `base_app()` is what
// `uu_app()` returns. So the code to reuse is `base_common` (shared with base32/base16/…),
// and what `base_common` does not implement itself is the codec: that is
// `uucore::encoding::Base64SimdWrapper`, a wrapper over the `base64` crate — the dependency
// the spec card allows (§11), used the same way here. Everything marked `upstream:` below
// is that code; `[fresh]`/`[adapted]` carry a reason and a row in UPSTREAM.md.

use base64::Engine as _;
use base64::engine::DecodePaddingMode;
use base64::engine::GeneralPurpose;
use base64::engine::GeneralPurposeConfig;

// upstream: base_common.rs (`WRAP_DEFAULT`), comment included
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

/// The RFC 4648 standard alphabet with `=` padding.
///
/// The two config choices are GNU's, not the crate's defaults, and both were measured
/// against the pinned binary:
/// * `with_decode_allow_trailing_bits(true)` — `decode_4` in `lib/base64.c` shifts the six
///   bits and never looks at what it discards, so `printf 'aG==' | base64 -d` gives `h` and
///   `printf 'aGVx' | base64 -d` gives `heq`, exit 0 (the crate's default would reject both).
/// * `RequireCanonical` — padding must be exactly the canonical length for the group, which
///   is what `decode_4` in `lib/base64.c` demands too (`aG=x` and `A===` are `invalid
///   input` there). `decodable` below applies the same rule before the engine is called; the
///   mode is what keeps `decode_prefix`'s own padding the only kind GNU accepts.
///
/// `[adapted]` from upstream: `uucore::encoding` builds the equivalent wrapper
/// (`Base64SimdWrapper::new(use_padding, VALID_DECODING_MULTIPLE, UNPADDED_MULTIPLE,
/// alphabet)`) and decides `use_padding` from a pre-scan of the input; upstream settled on
/// "always allow padding for Base64 to avoid a full pre-scan", which is what this const
/// does. The multiples are the same (4 and 3) and appear in `Decoder`/`Encoder` as the
/// group sizes.
const CONFIG: GeneralPurposeConfig = GeneralPurposeConfig::new()
    .with_encode_padding(true)
    .with_decode_allow_trailing_bits(true)
    .with_decode_padding_mode(DecodePaddingMode::RequireCanonical);
pub const ENGINE: GeneralPurpose = GeneralPurpose::new(&base64::alphabet::STANDARD, CONFIG);

/// Which bytes the base64 alphabet accepts. upstream: `base_common::fast_decode` builds
/// exactly this table (`alphabet_lookup`) from the wrapper's alphabet "so we can validate
/// every byte before decoding"; the input here is the same 64 bytes uucore passes to
/// `Base64SimdWrapper::new` for `Format::Base64`, without the `=` (which is handled
/// separately, as `isbase(c) || c == '='` is in `basenc.c`).
fn alphabet_lookup(alphabet: &[u8]) -> [bool; 256] {
    // Precompute O(1) membership checks so we can validate every byte before decoding.
    let mut table = [false; 256];
    for &byte in alphabet {
        table[usize::from(byte)] = true;
    }
    table
}

const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+/";

/// Why a decode or encode stopped. `Invalid` is GNU's `base64: invalid input` (exit 1),
/// reported after the decodable prefix has been written; `Stop` means our output reader went
/// away (04 §9) and is not an error of the input's.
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

/// Encoding: bytes in, base64 out, wrapped as `wrap_write` in `src/basenc.c` does.
///
/// `[adapted]` from upstream's `fast_encode::fast_encode_stream`: the same shape — encode
/// whole 3-byte groups straight out of each read chunk and keep only the leftover (< one
/// group) between chunks — with two changes. `[adapted]` the wrapping is GNU's column
/// counter rather than upstream's `LineWrapping` + `VecDeque`, because the exact byte stream
/// is what the gates compare: no output at all for empty input; a final newline only
/// `if (wrap_column && current_column > 0)` (`basenc.c`), which is what makes
/// `base64 -w 4` on `abc` print one newline rather than two; and no trailing newline at all
/// when wrapping is off, which includes a wrap column too large to be an `idx_t` (see
/// `args::check_wrap`). `[fresh]` the tail group is encoded through the same engine call
/// (it needs the padding), instead of upstream's separate cleanup step.
pub struct Encoder {
    wrap: usize,
    col: usize,
    carry: Vec<u8>, // 0..2 bytes that do not complete a 3-byte group yet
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
            while i < chunk.len() && self.carry.len() < 3 {
                self.carry.push(chunk[i]);
                i += 1;
            }
            if self.carry.len() < 3 {
                return Ok(()); // the chunk ran out; the carry stays for the next one
            }
            let full = std::mem::take(&mut self.carry);
            self.encode(&full, sink)?;
        }
        let rest = &chunk[i..];
        let whole = rest.len() / 3 * 3;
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
    /// — measured at the boundaries that makes `base64 -w 4` on `abc` print exactly one
    /// newline (the wrap logic already completed the line and reset the column, so nothing
    /// is added), `-w 4` on `abcd` print two, and empty input print nothing at all.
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
        // `[adapted]` the scratch fields are borrowed one at a time, so the encoded bytes can
        // be handed to the wrapper while `encode_slice` still owns the buffer.
        let Encoder { wrap, col, enc, .. } = self;
        let need = input.len().div_ceil(3) * 4;
        if enc.len() < need {
            enc.resize(need, 0);
        }
        let written = ENGINE
            .encode_slice(input, &mut enc[..need])
            .map_err(|_| Halt::Stop)?;
        wrap_write(col, *wrap, &enc[..written], sink)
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

/// Decoding: base64 in, bytes out.
///
/// `[adapted]` from upstream's `fast_decode::fast_decode_stream`: collect characters, decode
/// aligned runs of four in bulk through the crate, keep fewer than four between chunks
/// (`flush_ready_chunks` and `alphabet_lookup` are upstream's). The character filtering and
/// the group rules are GNU's, because that is where the two differ — all three measured in
/// the reference:
/// * Only `\n` is skipped (`get_4` copies "non-newline bytes"), so `\r` is garbage:
///   `printf 'aGVsbG8C\r' | base64 -d` writes `hello\x02` **and** reports `invalid input`.
///   Upstream skips `\r` as well.
/// * A group is four characters whatever they are — garbage participates: `aGVsbG8!`
///   decodes `bG8!` as far as it can (`hello`, 5 bytes) and then fails. Upstream drops
///   non-alphabet bytes and never forms that group, so it would print `hel`.
/// * At end of input a partial group of 2 or 3 characters is decoded and *then* reported
///   invalid (`decode_4`: `if (inlen == 2) return_false;`, `if (inlen == 3) return_false;`),
///   a partial group of 1 yields nothing (`if (inlen < 2) return_false;`). Upstream reaches
///   the same output through `pad_remainder`/`had_invalid_tail`.
/// * With `-i`, `basenc.c` removes every byte that is neither in the alphabet nor `=`
///   **before** grouping, which is what `ignore_garbage` does here.
pub struct Decoder {
    ignore_garbage: bool,
    alpha: [bool; 256],
    acc: Vec<u8>, // characters of the groups not decoded yet: always < 4 between calls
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
    /// full; that is correct and far too slow (G10: 4x GNU). The characters in the alphabet
    /// are found in runs instead, and every whole group of a run is decoded straight out of
    /// the input chunk — no per-character work, no copy — because nothing in such a group
    /// can be padding or garbage. Only the characters that are *not* in the alphabet
    /// (newlines, `=`, garbage) are handled one at a time, which is what GNU's `get_4`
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
    /// what is left in one call, and keep the fewer-than-four tail.
    fn push_alphabet(&mut self, run: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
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
            decode_run(&mut self.out, &rest[..whole], sink)?;
        }
        if whole < rest.len() {
            self.acc.extend_from_slice(&rest[whole..]);
        }
        Ok(())
    }

    /// End of input: complete groups first, then the partial group, if any.
    pub fn finish(&mut self, sink: &mut dyn ByteSink) -> Result<(), Halt> {
        self.flush(sink)?;
        if self.acc.is_empty() {
            return Ok(());
        }
        let tail = std::mem::take(&mut self.acc);
        let (chars, valid) = decodable(&self.alpha, &tail);
        decode_prefix(&mut self.out, &tail[..chars], sink)?;
        if valid {
            Ok(()) // cannot happen for a partial group, but keeps the rule explicit
        } else {
            Err(Halt::Invalid)
        }
    }

    /// Decodes the complete groups held in `acc` and keeps the rest: fewer than four
    /// characters, since a complete group is either decoded here or ended the run.
    fn flush(&mut self, sink: &mut dyn ByteSink) -> Result<(), Halt> {
        // Borrowed field by field: `acc` is read while decoded bytes go through `out`.
        let Decoder {
            alpha, acc, out, ..
        } = self;
        let mut i = 0usize;
        while i + 4 <= acc.len() {
            let g = &acc[i..i + 4];
            if g.iter().all(|b| alpha[usize::from(*b)]) {
                // A whole group of alphabet characters: the crate's unchecked path, the
                // SIMD one. `push_alphabet` uses the same path for whole runs.
                decode_run(out, g, sink)?;
            } else {
                // A group with padding or a non-alphabet byte in it: GNU's `decode_4`.
                let (chars, valid) = decodable(alpha, g);
                decode_prefix(out, &g[..chars], sink)?;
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

/// `decode_4` from `lib/base64.c`, transcribed: how many characters of this group produce
/// output, and whether the group as a whole is valid. `g` is 1..4 characters, the shorter
/// forms being what is left at end of input.
///
/// `decodable`, `decode_run` and `decode_prefix` are the three helpers of `Decoder` above.
/// They are free functions that take exactly the fields they touch, so the group being read
/// out of `acc` and the scratch output buffer can both be borrowed.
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

/// Decodes a run of complete groups (no padding, all alphabet characters) in bulk.
fn decode_run(out: &mut Vec<u8>, input: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
    let need = input.len() / 4 * 3;
    if out.len() < need {
        out.resize(need, 0);
    }
    let written = ENGINE
        .decode_slice_unchecked(input, &mut out[..need])
        .map_err(|_| Halt::Invalid)?;
    if sink.write(&out[..written]) {
        Ok(())
    } else {
        Err(Halt::Stop)
    }
}

/// Decodes the first `chars` characters of a group. Upstream's `pad_remainder` trick: a
/// valid prefix of 2 or 3 characters becomes decodable by adding the `=` that GNU requires
/// there, and the crate does the arithmetic.
fn decode_prefix(out: &mut Vec<u8>, g: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
    if g.is_empty() {
        return Ok(());
    }
    let mut buf = g.to_vec();
    while buf.len() % 4 != 0 {
        buf.push(b'=');
    }
    let need = buf.len() / 4 * 3;
    if out.len() < need {
        out.resize(need, 0);
    }
    let written = ENGINE
        .decode_slice(&buf, &mut out[..need])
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

    /// A sink that collects what it is given, and can refuse the run after `stop_at` bytes
    /// (what a closed downstream looks like to the codec).
    struct Collect {
        bytes: Vec<u8>,
        stop_at: Option<usize>,
    }

    impl Collect {
        fn to(stop_at: Option<usize>) -> Collect {
            Collect {
                bytes: Vec::new(),
                stop_at,
            }
        }
    }

    impl ByteSink for Collect {
        fn write(&mut self, b: &[u8]) -> bool {
            self.bytes.extend_from_slice(b);
            self.stop_at.is_none_or(|n| self.bytes.len() < n)
        }
    }

    /// Cut `data` into chunks of `size` (the last one short), which is what `run()` does
    /// with whatever `Input::chunks` hands it.
    fn chunks_of(data: &[u8], size: usize) -> Vec<&[u8]> {
        data.chunks(size.max(1)).collect()
    }

    fn encode(data: &[u8], wrap: usize, chunk: usize) -> (Vec<u8>, bool) {
        let mut e = Encoder::new(wrap);
        let mut sink = Collect::to(None);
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

    fn decode(data: &[u8], ignore_garbage: bool, chunk: usize) -> (Vec<u8>, bool) {
        let mut d = Decoder::new(ignore_garbage);
        let mut sink = Collect::to(None);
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

    /// The chunk boundaries must not be visible: the same bytes in, the same bytes out, at
    /// any read size. This is the property `run()`'s streaming depends on.
    #[test]
    fn encoding_does_not_depend_on_the_chunk_boundaries() {
        let cases: Vec<Vec<u8>> = vec![
            vec![],
            b"a".to_vec(),
            b"ab".to_vec(),
            b"abc".to_vec(),
            b"abcd".to_vec(),
            (0u8..=255).collect(),
            vec![b'q'; 1000],
        ];
        for data in &cases {
            for wrap in [0, 1, 4, 10, 76, 77] {
                let want = encode(data, wrap, usize::MAX);
                for chunk in [1, 2, 3, 4, 5, 7, 64, 999] {
                    assert_eq!(encode(data, wrap, chunk), want, "{chunk}-byte chunks");
                }
            }
        }
    }

    #[test]
    fn decoding_does_not_depend_on_the_chunk_boundaries() {
        let cases: Vec<Vec<u8>> = vec![
            vec![],
            b"aGVsbG8gd29ybGQK".to_vec(),
            b"aGVsbG8gd29y\nbGQK".to_vec(),
            b"MTIzNA==MTIzNA".to_vec(),
            b"aGVsbG8!".to_vec(),
            b"aG=x".to_vec(),
            b"aGVsbG8C\r".to_vec(),
            vec![b'a'; 1000],
        ];
        for data in &cases {
            for ig in [false, true] {
                let want = decode(data, ig, usize::MAX);
                for chunk in [1, 2, 3, 4, 5, 7, 64, 999] {
                    assert_eq!(decode(data, ig, chunk), want, "{chunk}-byte chunks");
                }
            }
        }
    }

    /// Group rules, stated once here so the run-level tests are not the only place they are
    /// written down: prefix then report, and the four-character group that includes the
    /// garbage (`decode_4` in `lib/base64.c`).
    #[test]
    fn the_group_rules() {
        for (input, want, ok) in [
            ("aGVsbG8gd29ybGQK", b"hello world\n".to_vec(), true),
            ("aGVs\nbG8g\n", b"hello ".to_vec(), true),
            ("aGVsbG8!", b"hello".to_vec(), false),
            ("a", vec![], false),
            ("ab", b"i".to_vec(), false),
            ("abc", vec![0x69, 0xb7], false), // the two bytes, not a string: 0xb7 alone
            ("aG==", b"h".to_vec(), true),
            ("aGVx", b"heq".to_vec(), true),
            ("aG=x", b"h".to_vec(), false),
            ("A===", vec![], false),
            ("=", vec![], false),
            ("====", vec![], false),
            ("aGVsbG8\n=", b"hello".to_vec(), true),
            ("MTIzNA", b"1234".to_vec(), false), // an unpadded tail is not valid to GNU
        ] {
            let (got, good) = decode(input.as_bytes(), false, usize::MAX);
            assert_eq!((got, good), (want.to_vec(), ok), "{input:?}");
        }
    }

    /// A round trip through both, at awkward wrap columns: what the encoder breaks, the
    /// decoder has to put back.
    #[test]
    fn encode_then_decode_returns_the_input() {
        let data: Vec<u8> = (0u32..300).map(|i| (i * 7 + i / 11) as u8).collect();
        for wrap in [0, 1, 2, 3, 4, 5, 10, 76, 77, 1000] {
            let (enc, _) = encode(&data, wrap, 13);
            for chunk in [1, 3, 4, 17] {
                let (back, ok) = decode(&enc, false, chunk);
                assert!(ok, "wrap {wrap}, {chunk}-byte chunks");
                assert_eq!(back, data, "wrap {wrap}, {chunk}-byte chunks");
            }
        }
    }

    /// `Halt::Stop` is a reader that went away, not an error of the input. It is reported
    /// with the write that was refused already accounted for — one run of groups — and
    /// nothing after it is produced.
    #[test]
    fn a_refusing_sink_stops_the_run() {
        let mut e = Encoder::new(10);
        let mut sink = Collect::to(Some(0));
        assert_eq!(
            e.feed(b"hello world, and more bytes", &mut sink),
            Err(Halt::Stop)
        );
        assert_eq!(&sink.bytes, b"aGVsbG8gd2");
        let mut d = Decoder::new(false);
        let mut sink = Collect::to(Some(0));
        assert_eq!(d.feed(b"aGVsbG8gd29ybGQK", &mut sink), Err(Halt::Stop));
        assert_eq!(sink.bytes, b"hello world\n");
    }
}
