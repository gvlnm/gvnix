// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! The UTF-8 scanner of upstream `wc`, adapted to the reference's decoder.
//
// upstream: src/uu/wc/src/utf8/mod.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 and
// src/uu/wc/src/utf8/read.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//!
//! upstream: src/uu/wc/src/utf8/mod.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! (`Incomplete::try_complete_offsets` and the three-way answer it computes) and
//! src/uu/wc/src/utf8/read.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! (`BufReadDecoder::next_strict`, which is what `wc` drives).
//!
//! Same shape — one item at a time, a partial sequence kept between reads — with three
//! changes, each measured against the reference with
//! `cargo xtask gnu-run wc -- -m -c -w -L < <(printf …)`, listed in `UPSTREAM.md`:
//!
//! 1. upstream validates with `str::from_utf8` (strict UTF-8). The reference's `mbrtowc`
//!    reads four-byte sequences with `F5`..`F7` leads too, so U+110000..U+1FFFFFF *are*
//!    characters there — characters that are not printable, which is why they add no column
//!    and start no word. The overlong, surrogate and `C0`/`C1` rejections match.
//! 2. On an invalid byte GNU's loop advances by exactly one byte (`p++` in `wc.c`) and
//!    re-reads from the next; `str::from_utf8` reports the whole invalid subsequence. So
//!    `b"\xe4\xb8X"` gives the reference `X` as a character and strict UTF-8 gives nothing.
//! 3. There is no `BufRead` in the contract: the stage hands out chunks. `Scanner::feed`
//!    takes one chunk and keeps only the split sequence for the next one. A sequence still
//!    unfinished at the end of the input counts as nothing, as GNU's `-2` (incomplete)
//!    break does when the next read returns 0.

/// One step of the scanner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// A character: its code point (possibly above U+10FFFF, which the reference reads)
    /// and the number of bytes it took.
    Chr { cp: u32, len: usize },
    /// A byte that starts no sequence the reference accepts, or a continuation out of
    /// range for the one being read. It counts as a byte and nothing else.
    Invalid,
}

/// The longest sequence the reference's decoder reads.
///
/// Six bytes, not four: glibc's `mbrtowc` still accepts the original multi-byte form of
/// ISO 10646 (the "Stromto" UTF-8), which reads U+200000..U+3FFFFFF in five bytes and
/// U+4000000..U+7FFFFFFF in six. Measured in the pinned reference, `printf '\370\210\200\200\200'`
/// and `printf '\375\277\277\277\277\277'` are one character each, while the overlong
/// `\370\207\277\277\277` and `\374\203\277\277\277\277` are none.
pub const SEQ_MAX: usize = 6;

/// Decode the sequence at the start of `b`. `None` means `b` is a valid prefix of a longer
/// sequence and holds nothing more of it — read further and try again.
pub fn decode(b: &[u8]) -> Option<Item> {
    let lead = *b.first()?;
    // `(continuation bytes still needed, the low end of the first one)`, as glibc's UTF-8
    // state machine defines them: `C0`/`C1` are not leads (overlong), `E0 80..9F` and
    // `F0 80..8F` are overlong, `ED A0..BF` are the surrogates — and, unlike strict UTF-8,
    // there is no `F4 80..8F` limit, so `F5`..`F7` lead four-byte sequences, `F8`..`FB`
    // five-byte ones and `FC`/`FD` six-byte ones. The first continuation of `F8` and `FC`
    // starts above 0x80 because below that the sequence is overlong for its length.
    let (steps, first_min, first_max): (usize, u8, u8) = match lead {
        0x00..=0x7F => {
            return Some(Item::Chr {
                cp: lead as u32,
                len: 1,
            });
        }
        0xC2..=0xDF => (1, 0x80, 0xBF),
        0xE0 => (2, 0xA0, 0xBF),
        0xED => (2, 0x80, 0x9F),
        0xE1..=0xEC | 0xEE..=0xEF => (2, 0x80, 0xBF),
        0xF0 => (3, 0x90, 0xBF),
        0xF1..=0xF7 => (3, 0x80, 0xBF),
        0xF8 => (4, 0x88, 0xBF),
        0xF9..=0xFB => (4, 0x80, 0xBF),
        0xFC => (5, 0x84, 0xBF),
        0xFD => (5, 0x80, 0xBF),
        // `C0`, `C1`, `FE`, `FF`, and a continuation byte with no lead in front of it.
        _ => return Some(Item::Invalid),
    };
    for (i, &x) in b.iter().enumerate().skip(1) {
        let (lo, hi) = if i == 1 {
            (first_min, first_max)
        } else {
            (0x80, 0xBF)
        };
        if !cont(x, lo, hi) {
            return Some(Item::Invalid);
        }
        if i == steps {
            // The lead's payload bits, then six per continuation byte. The five- and
            // six-byte forms widen the same way: `F8` keeps three bits of the lead, `FC`
            // two, which is what puts U+200000 at `F8 88 80 80 80` and U+7FFFFFFF at
            // `FD BF BF BF BF BF`.
            let cp = match steps {
                1 => ((lead as u32 & 0x1F) << 6) | (x as u32 & 0x3F),
                2 => ((lead as u32 & 0x0F) << 12) | ((b[1] as u32 & 0x3F) << 6) | (x as u32 & 0x3F),
                3 => {
                    ((lead as u32 & 0x07) << 18)
                        | ((b[1] as u32 & 0x3F) << 12)
                        | ((b[2] as u32 & 0x3F) << 6)
                        | (x as u32 & 0x3F)
                }
                4 => {
                    ((lead as u32 & 0x07) << 24)
                        | ((b[1] as u32 & 0x3F) << 18)
                        | ((b[2] as u32 & 0x3F) << 12)
                        | ((b[3] as u32 & 0x3F) << 6)
                        | (x as u32 & 0x3F)
                }
                _ => {
                    ((lead as u32 & 0x03) << 30)
                        | ((b[1] as u32 & 0x3F) << 24)
                        | ((b[2] as u32 & 0x3F) << 18)
                        | ((b[3] as u32 & 0x3F) << 12)
                        | ((b[4] as u32 & 0x3F) << 6)
                        | (x as u32 & 0x3F)
                }
            };
            return Some(Item::Chr { cp, len: steps + 1 });
        }
    }
    None
}

fn cont(x: u8, lo: u8, hi: u8) -> bool {
    (lo..=hi).contains(&x)
}

/// Reads a chunk at a time, carrying only a sequence split by a chunk boundary.
///
/// gvnix: the applet's own driver is `count::Counter::feed`, which decides a byte at a time
/// so that the common case (a byte below 0x80, which `mbrtowc` turns into the character
/// with that code) never builds a window. This is upstream's driver, kept as the reference
/// implementation of the carry: `count.rs` asserts that the two agree on random input fed
/// in chunks of every size.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct Scanner {
    bytes: [u8; SEQ_MAX],
    len: usize,
}

#[cfg(test)]
impl Scanner {
    pub fn new() -> Scanner {
        Scanner::default()
    }

    /// A sequence the chunks ended in the middle of, which the input then ended too:
    /// dropped, counting as nothing but bytes.
    pub fn discard(&mut self) {
        self.len = 0;
    }

    /// Walks one chunk, calling `on` per character and per invalid byte, until it says
    /// stop (which is how an early-closed port ends a run).
    ///
    /// The buffer holds whatever follows the last decided item, which is a sequence split by
    /// the chunk boundary when `feed` returns. Each step either decides an item — a
    /// character, or the single byte GNU's `p++` skips — or runs out of bytes and keeps what
    /// it has for the next chunk.
    pub fn feed(&mut self, b: &[u8], on: &mut impl FnMut(Item) -> bool) -> bool {
        let mut i = 0;
        while i < b.len() || self.len > 0 {
            while self.len < SEQ_MAX && i < b.len() {
                self.bytes[self.len] = b[i];
                self.len += 1;
                i += 1;
            }
            match decode(&self.bytes[..self.len]) {
                Some(Item::Chr { cp, len }) => {
                    debug_assert!(len <= self.len);
                    self.bytes.copy_within(len..self.len, 0);
                    self.len -= len;
                    if !on(Item::Chr { cp, len }) {
                        return false;
                    }
                }
                Some(Item::Invalid) => {
                    self.bytes.copy_within(1..self.len, 0);
                    self.len -= 1;
                    if !on(Item::Invalid) {
                        return false;
                    }
                }
                // An incomplete sequence with nothing left to finish it from: keep it. At
                // the end of the input, `discard` drops it (it counts as bytes only).
                None if i >= b.len() => return true,
                None => {}
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(b: &[u8]) -> Item {
        decode(b).expect("decidable")
    }

    #[test]
    fn ascii_and_the_ranges_strict_utf8_also_accepts() {
        assert_eq!(dec(b"a"), Item::Chr { cp: 0x61, len: 1 });
        assert_eq!(dec(b"\xc3\xa9"), Item::Chr { cp: 0xE9, len: 2 });
        assert_eq!(dec(b"\xe4\xb8\xad"), Item::Chr { cp: 0x4E2D, len: 3 });
        assert_eq!(
            dec(b"\xf0\x9f\x98\x80"),
            Item::Chr {
                cp: 0x1F600,
                len: 4
            }
        );
        assert_eq!(dec(b"\x00"), Item::Chr { cp: 0, len: 1 });
    }

    #[test]
    fn the_rejections_strict_utf8_makes_are_made_here_too() {
        for bad in [
            &b"\xc0\xaf"[..],
            b"\xc1\xbf",
            b"\xc0\x80",
            b"\xe0\x9f\xbf",
            b"\xed\xa0\x80",
            b"\xed\xbf\xbf",
            b"\xf0\x8f\xbf\xbf",
            b"\x80",
            b"\xbf",
            b"\xfe",
            b"\xff",
            b"\xf8\x87\xbf\xbf\xbf",     // overlong for a five-byte form
            b"\xfc\x83\xbf\xbf\xbf\xbf", // overlong for a six-byte form
            b"\xf8\x88\x80\x80\xc0",     // a five-byte form with a non-continuation last byte
        ] {
            assert_eq!(dec(bad), Item::Invalid, "{bad:?}");
        }
        // A short prefix of a long form is not a decision: `decode` says "read further", and
        // at the end of the input those bytes count as bytes only. Measured: the first four
        // bytes of the smallest five-byte form give `wc -m` 0 (`printf '\370\210\200\200'`).
        for prefix in [
            &b"\xf8\x88\x88\x88"[..],
            b"\xfb\xbf\xbf\xbf",
            b"\xf8\x88\x80\x80",
        ] {
            assert_eq!(decode(prefix), None, "{prefix:?}");
        }
    }

    /// The reference reads U+110000..U+1FFFFFF as one character (it is not printable, so
    /// `charclass` makes it inert). Measured: `printf '\367\277\277\277\n' | wc -m` is 2.
    #[test]
    fn the_reference_reads_f5_to_f7_leads() {
        assert_eq!(
            dec(b"\xf4\x90\x80\x80"),
            Item::Chr {
                cp: 0x110000,
                len: 4
            }
        );
        assert_eq!(
            dec(b"\xf5\x80\x80\x80"),
            Item::Chr {
                cp: 0x140000,
                len: 4
            }
        );
        assert_eq!(
            dec(b"\xf7\xbf\xbf\xbf"),
            Item::Chr {
                cp: 0x1FFFFF,
                len: 4
            }
        );
    }

    /// `b"\xe4\xb8X"`: GNU's loop skips one byte at a time and reads `X` as a character of
    /// its own, where strict UTF-8 (upstream) would drop all three bytes.
    /// glibc's decoder still takes the original multi-byte form of ISO 10646, which strict
    /// UTF-8 abandoned: five bytes from U+200000, six bytes up to U+7FFFFFFF. Measured in
    /// the pinned reference (`cargo xtask gnu-run wc -- -lwmcL < <(printf '\370\210\200\200\200')`
    /// and the same for each row): `\xf8\x88\x80\x80\x80` and `\xfd\xbf\xbf\xbf\xbf\xbf` are
    /// one character each, the overlong `\xf8\x87\xbf\xbf\xbf` and `\xfc\x83\xbf\xbf\xbf\xbf`
    /// are none, and `\xfe`/`\xff` never start anything. The code points are above U+10FFFF,
    /// which `charclass` already treats as not printable: width 0, no word.
    #[test]
    fn the_reference_reads_the_old_five_and_six_byte_forms() {
        assert_eq!(
            dec(b"\xf8\x88\x80\x80\x80"),
            Item::Chr {
                cp: 0x20_0000,
                len: 5
            }
        );
        assert_eq!(
            dec(b"\xf9\x80\x80\x80\x80"),
            Item::Chr {
                cp: 0x100_0000,
                len: 5
            }
        );
        assert_eq!(
            dec(b"\xfb\xbf\xbf\xbf\xbf"),
            Item::Chr {
                cp: 0x3ff_ffff,
                len: 5
            }
        );
        assert_eq!(
            dec(b"\xfc\x84\x80\x80\x80\x80"),
            Item::Chr {
                cp: 0x400_0000,
                len: 6
            }
        );
        assert_eq!(
            dec(b"\xfd\xbf\xbf\xbf\xbf\xbf"),
            Item::Chr {
                cp: 0x7fff_ffff,
                len: 6
            }
        );
        for overlong in [
            &b"\xf8\x87\xbf\xbf\xbf"[..],
            &b"\xfc\x83\xbf\xbf\xbf\xbf"[..],
            &b"\xf8\x88\x80\x80"[..], // truncated: a prefix, and this is None
        ] {
            let d = decode(overlong);
            if overlong.ends_with(b"\x80\x80") {
                assert_eq!(d, None, "{overlong:?} is a prefix");
            } else {
                assert_eq!(d, Some(Item::Invalid), "{overlong:?}");
            }
        }
        for bad in [&b"\xfe"[..], &b"\xff"[..]] {
            assert_eq!(dec(bad), Item::Invalid, "{bad:?}");
        }
        // A sequence cut short by a byte that cannot continue it is one invalid byte, then
        // the next lead is read on its own: GNU counts 1 character in the row below.
        assert_eq!(dec(b"\xf8\x88\x80\x80\xf8"), Item::Invalid);
    }

    #[test]
    fn an_invalid_step_consumes_one_byte_at_a_time() {
        assert_eq!(decode(b"\xe4\xb8"), None);
        assert_eq!(dec(b"\xe4\xb8X"), Item::Invalid);
        let b: &[u8] = b"\xe4\xb8X";
        let (mut i, mut chars, mut bad) = (0, 0, 0);
        while i < b.len() {
            match decode(&b[i..]) {
                Some(Item::Chr { len, .. }) => {
                    chars += 1;
                    i += len;
                }
                Some(Item::Invalid) => {
                    bad += 1;
                    i += 1;
                }
                None => break,
            }
        }
        assert_eq!((chars, bad, i), (1, 2, 3));
    }

    /// The same input fed in one-byte chunks gives the same answer as in one piece —
    /// which is what the edge cases with a split sequence rely on.
    #[test]
    fn the_same_bytes_split_across_chunks_count_the_same() {
        for input in [
            &b"a\xe4\xb8\xad\xc3\xa9\xff!"[..],
            b"\xe4",
            b"\xe4\xb8",
            b"\xf0\x9f\x98\x80",
            b"a\xe4",
            b"\xc3",
            b"\xc3(",
            b"\xed\xa0\x80",
            b"\xf7\xbf\xbf",
        ] {
            let whole = run(&[input]);
            let mut pieces: Vec<&[u8]> = Vec::new();
            for n in 1..input.len().max(1) {
                pieces.clear();
                for c in input.chunks(n) {
                    pieces.push(c);
                }
                assert_eq!(run(&pieces), whole, "{input:?} split {pieces:?}");
            }
        }
    }

    /// `(characters, invalid bytes, the code points seen)` for a chunk sequence.
    fn run(chunks: &[&[u8]]) -> (usize, usize, Vec<u32>) {
        let mut sc = Scanner::new();
        let mut out = (0, 0, Vec::new());
        for c in chunks {
            if !sc.feed(c, &mut |it| {
                match it {
                    Item::Chr { cp, .. } => {
                        out.0 += 1;
                        out.2.push(cp);
                    }
                    Item::Invalid => out.1 += 1,
                }
                true
            }) {
                break;
            }
        }
        sc.discard();
        out
    }

    #[test]
    fn feed_stops_when_the_reader_says_stop() {
        let mut sc = Scanner::new();
        let mut seen = 0;
        assert!(!sc.feed(b"abc", &mut |_| {
            seen += 1;
            false
        }));
        assert_eq!(seen, 1);
    }
}
