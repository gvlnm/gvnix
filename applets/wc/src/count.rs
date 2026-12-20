//! The counting itself: one pass over the bytes of one input, computing exactly the counts
//! the run was asked for.
//!
//! The rules are the reference's (`src/wc.c`'s `wc()` loop), and the parts copied from
//! upstream (`upstream::utf8`, `upstream::word_count`) are marked there. What this module
//! adds is the driver: GNU's per-flag paths (read bytes only; count newlines only; or the
//! full multibyte loop) and the boundary between chunks.
//!
//! A word is a run of characters that are *printable* in the reference locale and are not
//! separators (`charclass`), which is what makes an invalid byte sequence, U+2028 and an
//! unassigned code point neither a word nor a break in one. The line column follows
//! `wcwidth` (two columns for the wide ranges, none for a combining mark or a control) with
//! tabs advancing to the next multiple of eight, and `\n`, `\r` and `\f` end a line for it.
//!
//! Under a single-byte codeset (the C/POSIX one, api-0.71's `Codeset::SingleByte`) there is
//! no decoding at all: every byte is one character (`-m` counts bytes), a byte is printable
//! only in 0x20..=0x7E, and the separators are the C locale's (`charclass::class_byte`).
//! The switch below 0x80 in `on_byte` already *is* that rule — GNU's `mbrtowc` turns a byte
//! below 0x80 into the character with that code even in a UTF-8 locale — so the
//! single-byte path feeds every byte through it and stops.

use crate::charclass;
use crate::upstream::utf8::{Item, SEQ_MAX, decode};
use crate::upstream::wc::Show;
use crate::upstream::word_count::WordCount;
use gvnix_applet_api::prelude::*;

/// The counts of one input: its state (`Counting`) and the sequence the last chunk ended
/// in. They are kept apart so that `feed` can decide a byte at a time and still hand a
/// split sequence to the next chunk.
pub struct Counter {
    st: Counting,
    /// A sequence split by a chunk boundary, at most `SEQ_MAX - 1` bytes. This is the
    /// window `upstream::utf8::Scanner` keeps; the loop here is the one that decides,
    /// because the common case is a byte that needs no window at all.
    carry: [u8; SEQ_MAX],
    clen: usize,
    /// Test instrumentation: the bytes that went through the multibyte loop. `feed` enters it
    /// exactly when the mask asks for a count that needs to know what the bytes mean, so
    /// `0` is the proof that a projected run took GNU's bytes/lines path — the point of
    /// spec card §4.3, asserted rather than timed.
    #[cfg(test)]
    decoded: u64,
}

impl Counter {
    pub fn new(show: &Show, posixly_correct: bool, single_byte: bool) -> Counter {
        Counter {
            st: Counting::new(show, posixly_correct, single_byte),
            carry: [0; SEQ_MAX],
            clen: 0,
            #[cfg(test)]
            decoded: 0,
        }
    }

    /// Bytes that reached the multibyte loop (test instrumentation, see the field).
    #[cfg(test)]
    pub fn decoded(&self) -> u64 {
        self.decoded
    }

    /// Count bytes the input has without the run reading them: the `-c` shortcut of
    /// api-0.17's `ChunkIter::skip_sized` (GNU's `fstat` + `lseek`).
    pub fn skip(&mut self, n: u64) {
        self.st.skip_bytes(n);
    }

    /// Count one chunk of the input. The bytes are always counted; the multibyte loop runs
    /// only for a mask that asks for a count it can produce (`Show::decodes`).
    pub fn feed(&mut self, b: &[u8]) {
        self.st.count_bytes(b);
        if !self.st.decodes() {
            return;
        }
        #[cfg(test)]
        {
            self.decoded += b.len() as u64;
        }
        if self.st.single_byte {
            // The C/POSIX codeset: every byte is a character, and the byte switch below
            // 0x80 is the whole rule (`charclass::class_byte` documents the table).
            for &byte in b {
                self.st.on_byte(byte);
            }
            return;
        }
        let mut i = 0;
        while i < b.len() {
            if self.clen == 0 {
                let byte = b[i];
                if byte < 0x80 {
                    // `mbrtowc` for a byte below 0x80 is that byte, so the reference's
                    // switch is the whole rule and no window is needed.
                    self.st.on_byte(byte);
                    i += 1;
                    continue;
                }
                match decode(&b[i..]) {
                    Some(Item::Chr { cp, len }) => {
                        self.st.on_char_multi(cp);
                        i += len;
                    }
                    // GNU's `p++`: "this is considered to be a byte but not a character".
                    Some(Item::Invalid) => {
                        self.st.count_invalid_byte();
                        i += 1;
                    }
                    // A prefix the chunk ends in: keep it and read on. GNU's `mbrtowc`
                    // returns -2 (incomplete) here and `wc.c` refills its buffer.
                    None => {
                        let n = b.len() - i;
                        self.carry[..n].copy_from_slice(&b[i..]);
                        self.clen = n;
                        return;
                    }
                }
            } else {
                // Finish the window that was left by the previous chunk.
                let before = self.clen;
                let take = (SEQ_MAX - self.clen).min(b.len() - i);
                self.carry[self.clen..self.clen + take].copy_from_slice(&b[i..i + take]);
                match decode(&self.carry[..self.clen + take]) {
                    Some(Item::Chr { cp, len }) => {
                        self.st.on_char_multi(cp);
                        self.clen = 0;
                        i += len - before;
                    }
                    Some(Item::Invalid) => {
                        // The first byte of the window is the one that decides: it is the
                        // invalid byte, and the rest of the window is retried after it.
                        self.carry.copy_within(1..self.clen, 0);
                        self.clen -= 1;
                        self.st.count_invalid_byte();
                    }
                    // Still only a prefix: the window now holds it, and more bytes are
                    // needed before anything can be decided.
                    None => {
                        self.clen += take;
                        i += take;
                    }
                }
            }
        }
    }

    /// End of this input: the word and line that were still open are counted, and the
    /// partial sequence the input may have ended inside is dropped (it is bytes only).
    pub fn finish(&mut self) -> WordCount {
        self.clen = 0;
        self.st.finish()
    }
}

/// The counting state of one input: what the flags asked for, and the loop's own position
/// inside a word and a line.
struct Counting {
    show: Show,
    /// `POSIXLY_CORRECT` in the environment: GNU then does not treat its four
    /// non-breaking spaces as separators (`iswnbspace` in `wc.c`).
    nbsp: bool,
    /// The stage's codeset is a single-byte one (C/POSIX, api-0.71): every byte is one
    /// character and nothing above 0x7F is printable (`Codeset::SingleByte`).
    single_byte: bool,
    total: WordCount,
    in_word: bool,
    linepos: u64,
}

impl Counting {
    fn new(show: &Show, posixly_correct: bool, single_byte: bool) -> Counting {
        Counting {
            show: *show,
            nbsp: !posixly_correct,
            single_byte,
            total: WordCount::default(),
            in_word: false,
            linepos: 0,
        }
    }

    /// Whether the multibyte loop is needed (`-m`, `-w` and `-L` ask what the bytes mean).
    fn decodes(&self) -> bool {
        self.show.decodes()
    }

    /// The counts that need nothing but the bytes: `bytes`, and `lines` when nothing else
    /// was asked for (GNU's `wc_lines`, which is a `memchr` over the buffer).
    fn count_bytes(&mut self, b: &[u8]) {
        if self.show.bytes {
            self.total.bytes += b.len() as u64;
        }
        if !self.decodes() && self.show.lines {
            self.total.lines += memchr::memchr_iter(b'\n', b).count() as u64;
        }
    }

    /// A character above U+007F. Beyond that it is the reference's `default:` branch,
    /// guarded by `isprint (wide_char)`.
    fn on_char_multi(&mut self, cp: u32) {
        self.total.chars += 1;
        let class = charclass::class(cp);
        if !class.starts_word() {
            return;
        }
        self.linepos += class.columns();
        if self.is_space(cp) {
            self.end_word();
        } else {
            self.in_word = true;
        }
    }

    /// Bytes the input has, without the run having to read them (api-0.17's
    /// `ChunkIter::skip_sized`, which is GNU's `fstat` + `lseek` for `wc -c`). Whatever is
    /// still readable afterwards is added by `count_bytes`, so the total stays exact.
    fn skip_bytes(&mut self, n: u64) {
        self.total.bytes += n;
    }

    /// A byte that is a byte and not a character: it counts for `-c` (added by
    /// `count_bytes`) and for nothing else — not for `-m`, not for a column, and it
    /// neither starts nor ends a word.
    fn count_invalid_byte(&mut self) {}

    /// One byte below 0x80, which `mbrtowc` turns into the character with that code.
    fn on_byte(&mut self, byte: u8) {
        self.total.chars += 1;
        match byte {
            b'\n' => {
                self.total.lines += 1;
                self.end_line();
                self.end_word();
            }
            b'\r' | 0x0c => {
                self.end_line();
                self.end_word();
            }
            b'\t' => {
                self.linepos += 8 - (self.linepos % 8);
                self.end_word();
            }
            b' ' => {
                self.linepos += 1;
                self.end_word();
            }
            0x0b => self.end_word(),
            // printable in the codeset — 0x21..=0x7E here, 0x20 having matched above:
            // one column, and part of a word (`charclass::class_byte` is the table)
            b if charclass::class_byte(b) == charclass::Class::One => {
                self.linepos += 1;
                self.in_word = true;
            }
            // the C0 controls and DEL: nothing but a character
            _ => {}
        }
    }

    /// End of this input: the word and line that were still open are counted, and the
    /// partial sequence the input may have ended inside is dropped (it is bytes only).
    fn finish(&mut self) -> WordCount {
        if self.decodes() {
            self.total.words += u64::from(self.in_word);
            if self.linepos > self.total.max_line_length {
                self.total.max_line_length = self.linepos;
            }
        }
        self.in_word = false;
        self.linepos = 0;
        self.total
    }

    /// The rules as one function, for the equivalence test below: every byte goes through
    /// `upstream::utf8::Scanner` and then through this.
    #[cfg(test)]
    fn on_char(&mut self, cp: u32) {
        if cp < 0x80 {
            // GNU's switch, for the characters it names and for the rest of the ASCII range.
            match cp as u8 {
                b'\n' => {
                    if self.show.lines {
                        self.total.lines += 1;
                    }
                    self.end_line();
                    self.end_word();
                }
                b'\r' | 0x0c => {
                    self.end_line();
                    self.end_word();
                }
                b'\t' => {
                    self.linepos += 8 - (self.linepos % 8);
                    self.end_word();
                }
                b' ' => {
                    self.linepos += 1;
                    self.end_word();
                }
                0x0b => self.end_word(),
                // printable ASCII: one column, and part of a word
                0x21..=0x7e => {
                    self.linepos += 1;
                    self.in_word = true;
                }
                // the C0 controls and DEL: nothing but a character
                _ => {}
            }
        } else {
            // GNU's `default:` branch, guarded by `isprint (wide_char)`.
            let class = charclass::class(cp);
            if class.starts_word() {
                self.linepos += class.columns();
                if self.is_space(cp) {
                    self.end_word();
                } else {
                    self.in_word = true;
                }
            }
        }
        self.total.chars += 1;
    }

    /// `iswspace (wc) || iswnbspace (wc)` in the reference locale.
    fn is_space(&self, cp: u32) -> bool {
        charclass::locale_space(cp) || (self.nbsp && charclass::nbsp_space(cp))
    }

    fn end_line(&mut self) {
        if self.linepos > self.total.max_line_length {
            self.total.max_line_length = self.linepos;
        }
        self.linepos = 0;
    }

    /// `words += in_word; in_word = false` — a run of separators counts one word, and a
    /// separator before any word counts none.
    fn end_word(&mut self) {
        self.total.words += u64::from(self.in_word);
        self.in_word = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::utf8::{self, Scanner};

    fn count(show: &Show, input: &[u8]) -> WordCount {
        let mut c = Counter::new(show, false, false);
        c.feed(input);
        c.finish()
    }

    /// The same over a single-byte codeset (C/POSIX): every byte is a character.
    fn count_sb(input: &[u8]) -> WordCount {
        let mut c = Counter::new(&ALL, false, true);
        c.feed(input);
        c.finish()
    }

    const ALL: Show = Show {
        bytes: true,
        chars: true,
        lines: true,
        words: true,
        max_line_length: true,
    };

    fn counts(input: &[u8]) -> (u64, u64, u64, u64, u64) {
        let c = count(&ALL, input);
        (c.lines, c.words, c.chars, c.bytes, c.max_line_length)
    }

    /// Every number here is GNU's, recorded from the reference container with
    /// `wc -lwmcL < in` for these exact bytes, and checked again by the `wc-count-*`
    /// golden cases. The last two lines are the reference's decoder, not strict UTF-8: a
    /// `F5` lead reads a character (inert, so no word and no column), and a surrogate is
    /// three bytes that are not characters.
    #[test]
    fn the_reference_numbers() {
        assert_eq!(counts(b"a b\nc\n"), (2, 3, 6, 6, 3));
        assert_eq!(counts(b""), (0, 0, 0, 0, 0));
        assert_eq!(counts(b"no trailing\nnewline"), (1, 3, 19, 19, 11));
        assert_eq!(counts(b"a\r\nb\r\n\r\nc\r\n"), (4, 3, 11, 11, 1));
        assert_eq!(counts(b"a\0b\0\nc\0\0d\n\0\n"), (3, 2, 12, 12, 2));
        // UTF-8: characters, not bytes, and the display width of the wide ranges.
        assert_eq!(counts(" café\n".as_bytes()), (1, 1, 6, 7, 5));
        assert_eq!(counts("中文 😀\n".as_bytes()), (1, 2, 5, 12, 7));
        // Invalid bytes count as bytes, not as characters, and neither break nor start a word.
        assert_eq!(counts(b"a \xff b\n"), (1, 2, 5, 6, 4));
        assert_eq!(counts(b"\xff\xff\n"), (1, 0, 1, 3, 0));
        assert_eq!(counts(b"\xe4\xb8X\n"), (1, 1, 2, 4, 1));
        // Tabs and the line-ending controls, as GNU's switch defines them.
        assert_eq!(counts(b"ab\tcd\n"), (1, 2, 6, 6, 10));
        assert_eq!(counts(b"a\tb\tc\td\n"), (1, 4, 8, 8, 25));
        assert_eq!(counts(b"abc\x0bdefgh\n"), (1, 2, 10, 10, 8));
        assert_eq!(counts(b"abc\x0cdefghijkl\n"), (1, 2, 14, 14, 9));
        assert_eq!(counts(b"abc\rdefgh\n"), (1, 2, 10, 10, 5));
        // The separators GNU added for the non-breaking spaces, and the ones it never had.
        assert_eq!(counts("a\u{a0}b\n".as_bytes()), (1, 2, 4, 5, 3));
        assert_eq!(counts("a\u{2028}b\n".as_bytes()), (1, 1, 4, 6, 2));
        assert_eq!(counts("a\u{2060}b\n".as_bytes()), (1, 2, 4, 6, 2));
        assert_eq!(counts("a\u{1c}b\n".as_bytes()), (1, 1, 4, 4, 2));
        assert_eq!(counts(b"\xf5\x80\x80\x80\n"), (1, 0, 2, 5, 0));
        assert_eq!(counts(b"\xed\xa0\x80\n"), (1, 0, 1, 4, 0));
    }

    /// The byte-at-a-time loop of `Counter::feed` and upstream's chunk driver must agree:
    /// the fast path exists only because a byte below 0x80 needs no window, and that is
    /// exactly the case where a mistake would show up as a wrong count on ordinary text.
    #[test]
    fn the_fast_path_and_the_scanner_agree() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let bytes = b" \n\t\r\x0b\x0c\0";
        let marks = [
            0xc3, 0xa9, 0xe4, 0xb8, 0xad, 0xf0, 0x9f, 0x98, 0x80, 0xed, 0xa0, 0x80, 0xf5, 0x80,
        ];
        for round in 0..400 {
            let n = 1 + (rnd() as usize % 400);
            let mut input = vec![0u8; n];
            for x in input.iter_mut() {
                *x = match rnd() % 16 {
                    0..=5 => b'a' + (rnd() % 26) as u8,
                    6..=8 => bytes[(rnd() % bytes.len() as u64) as usize],
                    9..=11 => (rnd() % 256) as u8,
                    _ => marks[(rnd() % marks.len() as u64) as usize],
                };
            }
            let mut c = Counter::new(&ALL, false, false);
            for chunk in input.chunks(1 + round % 9) {
                c.feed(chunk);
            }
            let got = c.finish();

            let mut slow = Counting::new(&ALL, false, false);
            slow.count_bytes(&input);
            let mut scan = Scanner::new();
            scan.feed(&input, &mut |item| {
                match item {
                    Item::Chr { cp, .. } => slow.on_char(cp),
                    Item::Invalid => {}
                }
                true
            });
            scan.discard();
            let want = slow.finish();
            assert_eq!(got, want, "round {round}, input {input:?}");
            // and the same input in one chunk
            let mut one = Counter::new(&ALL, false, false);
            one.feed(&input);
            assert_eq!(
                one.finish(),
                want,
                "round {round} in one chunk, input {input:?}"
            );
        }
        let _ = utf8::SEQ_MAX;
    }

    /// The old five- and six-byte forms glibc still reads (`SEQ_MAX` covers them). Above
    /// U+10FFFF they land in the class the table already gives an `F5`–`F7` sequence: a
    /// character for `-m`, no column, no word. Every number is the reference's, recorded
    /// with `cargo xtask gnu-run wc -- -lwmcL` for these exact bytes, and the same bytes
    /// are golden as `wc-old-5byte`, `wc-old-6byte`, `wc-old-overlong`,
    /// `wc-old-truncated`, and `wc-old-in-word`.
    #[test]
    fn the_old_five_and_six_byte_forms_are_characters() {
        assert_eq!(counts(b"\xf8\x88\x80\x80\x80"), (0, 0, 1, 5, 0)); // U+200000
        assert_eq!(counts(b"\xf9\x80\x80\x80\x80"), (0, 0, 1, 5, 0));
        assert_eq!(counts(b"\xfb\xbf\xbf\xbf\xbf"), (0, 0, 1, 5, 0)); // U+3FFFFFF
        assert_eq!(counts(b"\xfc\x84\x80\x80\x80\x80"), (0, 0, 1, 6, 0)); // U+4000000
        assert_eq!(counts(b"\xfd\xbf\xbf\xbf\xbf\xbf"), (0, 0, 1, 6, 0)); // U+7FFFFFFF
        assert_eq!(counts(b"\xf8\x87\xbf\xbf\xbf"), (0, 0, 0, 5, 0)); // overlong
        assert_eq!(counts(b"\xfc\x83\xbf\xbf\xbf\xbf"), (0, 0, 0, 6, 0)); // overlong
        assert_eq!(counts(b"\xf8\x88\x80\x80"), (0, 0, 0, 4, 0)); // ended inside one
        // A four-byte prefix, then a whole five-byte form, then a leftover continuation.
        assert_eq!(
            counts(b"\xf8\x88\x80\x80\xf8\x88\x80\x80\x80\x80"),
            (0, 0, 1, 10, 0)
        );
        // `a <X> c`: the form is not a separator, so it holds a word together, and it does
        // not start one, and it adds no column.
        assert_eq!(counts(b"a\xf8\x88\x80\x80\x80b c\n"), (1, 2, 6, 10, 4));
    }

    /// The same sequence split across chunks at every offset, and byte by byte, counts the
    /// same as one chunk: the carry window is six bytes wide now, and `Counter::feed` must
    /// refill it rather than decide a lead early.
    #[test]
    fn an_old_form_split_at_every_offset_counts_the_same() {
        for seq in [
            &b"\xf8\x88\x80\x80\x80"[..],
            b"\xf9\x80\x80\x80\x80",
            b"\xfb\xbf\xbf\xbf\xbf",
            b"\xfc\x84\x80\x80\x80\x80",
            b"\xfd\xbf\xbf\xbf\xbf\xbf",
        ] {
            let want = counts(seq);
            assert_ne!(want.2, 0, "the form itself must count");
            for cut in 1..seq.len() {
                let mut c = Counter::new(&ALL, false, false);
                c.feed(&seq[..cut]);
                c.feed(&seq[cut..]);
                assert_eq!(tuple(c.finish()), want, "{seq:?} split at {cut}");
            }
            let mut by_byte = Counter::new(&ALL, false, false);
            for b in seq.chunks(1) {
                by_byte.feed(b);
            }
            assert_eq!(tuple(by_byte.finish()), want, "{seq:?} one byte at a time");
        }
    }

    fn tuple(c: WordCount) -> (u64, u64, u64, u64, u64) {
        (c.lines, c.words, c.chars, c.bytes, c.max_line_length)
    }

    #[test]
    fn a_word_at_the_end_without_a_separator_is_counted() {
        assert_eq!(counts(b"x"), (0, 1, 1, 1, 1));
        assert_eq!(counts(b"x \xff"), (0, 1, 2, 3, 2));
        assert_eq!(counts(b"   "), (0, 0, 3, 3, 3));
        assert_eq!(counts(b"\t\t\t\t"), (0, 0, 4, 4, 32));
    }

    /// Chunks of every size give the same counts — the sequence that spans a boundary and
    /// the state that spans it are the point (G9 feeds arbitrary buffers).
    #[test]
    fn feeding_in_chunks_is_feeding_at_all() {
        let inputs: &[&[u8]] = &[
            b"a b\nc\n",
            "café 中😀\n".as_bytes(),
            b"a \xff b\n",
            b"\xe4\xb8X\n",
            b"a\xe4",
            b"\xc3",
            b"\xf0\x9f\x98",
            b"\xed\xa0\x80x\n",
            b"\x00\x0b\r\n",
        ];
        for input in inputs {
            let whole = count(&ALL, input);
            for n in 1..input.len().max(1) {
                let mut c = Counter::new(&ALL, false, false);
                for piece in input.chunks(n) {
                    c.feed(piece);
                }
                assert_eq!(c.finish(), whole, "{input:?} in {n}-byte chunks");
            }
        }
    }

    /// The flags choose what is computed; what is computed is what GNU prints for them.
    #[test]
    fn each_flag_computes_only_its_own_count() {
        let input = b"a b\t\xe4\xb8\xad\xc3(";
        let want = count(&ALL, input);
        for flag in [
            Show {
                lines: true,
                ..Show::default()
            },
            Show {
                words: true,
                ..Show::default()
            },
            Show {
                chars: true,
                ..Show::default()
            },
            Show {
                bytes: true,
                ..Show::default()
            },
            Show {
                max_line_length: true,
                ..Show::default()
            },
        ] {
            let got = count(&flag, input);
            let _ = want;
            if flag.lines {
                assert_eq!(got.lines, want.lines, "{flag:?}");
            } else {
                assert_eq!(got.lines, 0, "not asked for");
            }
            // A requested counter must be the reference's answer.
            for (asked, got, want) in [
                (flag.lines, got.lines, want.lines),
                (flag.words, got.words, want.words),
                (flag.chars, got.chars, want.chars),
                (flag.bytes, got.bytes, want.bytes),
                (
                    flag.max_line_length,
                    got.max_line_length,
                    want.max_line_length,
                ),
            ] {
                if asked {
                    assert_eq!(got, want);
                }
            }
            // A counter that was *not* asked for may hold anything: the loop keeps its
            // word, line and column state whether or not another flag wants it, which is
            // fewer branches per byte, and what the row prints is decided by `Show` in
            // `text.rs`/`run.rs`, not by these numbers (the `wc-l`, `wc-c`, `wc-m-utf8`
            // and `wc-count-flags-combine` goldens are the observable check). What must
            // stay zero is the character count when nothing asked for the decoder — that
            // is the flag-only path of GNU's `wc()` (and the reason `wc -l` is fast).
            if !flag.decodes() {
                assert_eq!(got.chars, 0);
            }
            if !flag.bytes {
                assert_eq!(got.bytes, 0);
            }
        }
    }

    /// §4.3, asserted rather than measured: the masks that can only want bytes and lines —
    /// `wc -l`, `wc -c`, and the same after a projection has dropped the rest — never enter
    /// the multibyte loop, which is GNU's `wc_lines`/`wc_bytes` path and the whole point of
    /// the pushdown. `Counter::decoded` counts the bytes that reached that loop.
    #[test]
    fn a_mask_that_wants_no_count_of_the_bytes_never_runs_the_decoder() {
        let text: &[u8] = b"caf\xc3\xa9 \xff bar\n";
        for mask in [
            Show::default(), // nothing asked for: nothing computed
            Show {
                lines: true,
                ..Show::default()
            },
            Show {
                bytes: true,
                ..Show::default()
            },
            Show {
                lines: true,
                bytes: true,
                ..Show::default()
            },
        ] {
            let mut c = Counter::new(&mask, false, false);
            for chunk in text.chunks(3) {
                c.feed(chunk);
            }
            assert_eq!(c.decoded(), 0, "{mask:?} must not decode");
            let got = c.finish();
            assert_eq!((got.words, got.chars, got.max_line_length), (0, 0, 0));
        }
        // Every mask that wants something the bytes *mean* does run it, over every byte.
        for mask in [
            Show {
                chars: true,
                ..Show::default()
            },
            Show {
                words: true,
                ..Show::default()
            },
            Show {
                max_line_length: true,
                ..Show::default()
            },
            Show {
                lines: true,
                words: true,
                ..Show::default()
            },
        ] {
            let mut c = Counter::new(&mask, false, false);
            for chunk in text.chunks(3) {
                c.feed(chunk);
            }
            assert_eq!(c.decoded(), text.len() as u64, "{mask:?} must decode");
            assert_ne!(c.finish().words, 0, "{mask:?}");
        }
    }

    /// The lines/bytes path (no decoding) must answer exactly what the full one does.
    #[test]
    fn the_undecoded_path_matches_on_newlines_only() {
        for input in [
            &b""[..],
            b"a\nb\n",
            b"\n\n\n",
            "é\n".as_bytes(),
            b"\xff\n\xfe",
        ] {
            let fast = count(
                &Show {
                    lines: true,
                    bytes: true,
                    ..Show::default()
                },
                input,
            );
            let full = count(&ALL, input);
            assert_eq!(fast.lines, full.lines, "{input:?}");
            assert_eq!(fast.bytes, full.bytes);
        }
    }

    /// `POSIXLY_CORRECT`: GNU stops treating its four non-breaking spaces as separators;
    /// nothing else about the words changes (`wc.c`'s `iswnbspace`).
    #[test]
    fn posixly_correct_keeps_the_four_nb_spaces_in_words() {
        for cp in [0x00A0u32, 0x2007, 0x202F, 0x2060] {
            let text: Vec<u8> = utf8_encode(cp);
            let input = [b"a".to_vec(), text.clone(), b"b\n".to_vec()].concat();
            assert_eq!(count(&ALL, &input).words, 2, "U+{cp:04X} default");
            let mut c = Counter::new(&ALL, true, false);
            c.feed(&input);
            assert_eq!(c.finish().words, 1, "U+{cp:04X} POSIXLY_CORRECT");
        }
        // the real spaces are unaffected
        for cp in [
            0x20u32, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x1680, 0x2000, 0x3000,
        ] {
            let input = [b"a".to_vec(), utf8_encode(cp), b"b\n".to_vec()].concat();
            let pc = {
                let mut c = Counter::new(&ALL, true, false);
                c.feed(&input);
                c.finish()
            };
            assert_eq!(pc.words, 2, "U+{cp:04X} is still a separator");
        }
    }

    fn utf8_encode(cp: u32) -> Vec<u8> {
        if cp < 0x80 {
            vec![cp as u8]
        } else if cp < 0x800 {
            vec![0xC0 | (cp >> 6) as u8, 0x80 | (cp & 0x3F) as u8]
        } else if cp < 0x10000 {
            vec![
                0xE0 | (cp >> 12) as u8,
                0x80 | ((cp >> 6) & 0x3F) as u8,
                0x80 | (cp & 0x3F) as u8,
            ]
        } else {
            vec![
                0xF0 | (cp >> 18) as u8,
                0x80 | ((cp >> 12) & 0x3F) as u8,
                0x80 | ((cp >> 6) & 0x3F) as u8,
                0x80 | (cp & 0x3F) as u8,
            ]
        }
    }

    /// A code point above U+10FFFF, which the reference reads as one character but does not
    /// name: it counts with `-m` and is inert for `-w` and `-L`.
    #[test]
    fn a_character_past_the_unicode_range_is_inert() {
        assert_eq!(counts(b"\xf7\xbf\xbf\xbf\n"), (1, 0, 2, 5, 0));
        assert_eq!(counts(b"a \xf7\xbf\xbf\xbf b\n"), (1, 2, 6, 9, 4));
        let _ = utf8::SEQ_MAX;
    }

    /// The C/POSIX codeset (`Codeset::SingleByte`), recorded from the pinned reference
    /// with `LC_ALL=C wc -lwmcL` (job 329's differential, and `LC_ALL=POSIX` and `LANG=C`
    /// agree byte for byte): every byte is one character, nothing above 0x7F is
    /// printable, and the only separators are the C locale's.
    #[test]
    fn the_c_locale_numbers() {
        // The sweep's three inputs, and the ones that pin a rule each.
        assert_eq!(
            tuple(count_sb("é\n漢字\n\u{1f600} x\n".as_bytes())),
            (3, 1, 17, 17, 2)
        );
        assert_eq!(tuple(count_sb(b"\xff\xfe\nff line\n")), (2, 2, 11, 11, 7));
        assert_eq!(tuple(count_sb(b"abc \xc3 x\n")), (1, 2, 8, 8, 6));
        // Controls and DEL and 0x80..=0xFF are inert for -w and -L but characters for -m.
        assert_eq!(
            tuple(count_sb(b"a\x01b\x02c\na\x7fb\x80c\xffd\n")),
            (2, 2, 14, 14, 4)
        );
        // The separators and the line enders, as GNU's switch defines them.
        assert_eq!(tuple(count_sb(b"a\tb\tc\n")), (1, 3, 6, 6, 17));
        assert_eq!(tuple(count_sb(b"a\r\nb\r\nc\r\n")), (3, 3, 9, 9, 1));
        assert_eq!(tuple(count_sb(b"a\0b\0\n")), (1, 1, 5, 5, 2));
        // The same the UTF-8 path reads as one character is four inert bytes here.
        assert_eq!(tuple(count_sb("中\n".as_bytes())), (1, 0, 4, 4, 0));
        // -l counts only \n: \f and \r end the line *column* but add no line.
        assert_eq!(tuple(count_sb(b"a\x0bb\x0cc\x0dd\n")), (1, 4, 8, 8, 2));
    }

    /// The SingleByte class table (`charclass::class_byte`) against the behaviour:
    /// printable exactly in 0x20..=0x7E, every byte one character, the separators exactly
    /// the C locale's six, everything else inert (no column, no word, but counted).
    #[test]
    fn the_single_byte_class_table() {
        for byte in 0..=255u8 {
            let printable = (0x20..=0x7E).contains(&byte);
            assert_eq!(
                charclass::class_byte(byte),
                if printable {
                    charclass::Class::One
                } else {
                    charclass::Class::Inert
                },
                "byte {byte:#04x} printable"
            );
            let sep = matches!(byte, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | 0x0D);
            // Alone: one character, one byte, one line for \n, and the columns of the
            // switch (tab stop of 8, space and printable 1, inert 0).
            let cols = match byte {
                b'\t' => 8,
                b' ' | 0x21..=0x7E => 1,
                _ => 0,
            };
            let got = tuple(count_sb(&[byte]));
            assert_eq!(
                got,
                (
                    u64::from(byte == b'\n'),
                    u64::from(printable && byte != b' '),
                    1,
                    1,
                    cols
                ),
                "byte {byte:#04x} alone"
            );
            // Between letters: a separator splits the word and ends the line for the
            // line enders; an inert byte holds the word together.
            let mut mid = vec![b'a'];
            mid.push(byte);
            mid.extend_from_slice(b"b\n");
            let (lines, words, chars, bytes, _) = tuple(count_sb(&mid));
            assert_eq!(chars, 4, "byte {byte:#04x} is a character");
            assert_eq!(bytes, 4);
            assert_eq!(words, if sep { 2 } else { 1 }, "byte {byte:#04x} words");
            assert_eq!(
                lines,
                1 + u64::from(byte == b'\n'),
                "byte {byte:#04x} lines: only \\n is counted by -l"
            );
        }
    }

    /// Feeding the C-locale path in chunks is feeding at all (no window exists here, so
    /// this pins that nothing grows one): the sweep's input byte by byte.
    #[test]
    fn the_c_locale_path_has_no_state_across_chunks() {
        let input = "é\n漢字\n\u{1f600} x\n".as_bytes();
        let want = tuple(count_sb(input));
        let mut c = Counter::new(&ALL, false, true);
        for piece in input.chunks(1) {
            c.feed(piece);
        }
        assert_eq!(tuple(c.finish()), want);
    }
}
