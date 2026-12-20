// upstream: vendor/uutils-coreutils/src/uu/base32/src/base_common.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (carried from applets/base64/src/upstream/base_common.rs, which is that file adapted).
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)
//
// `basenc` is `base64`'s program with a choice of alphabet (spec card §1): the stream shape,
// the wrap state machine and the sink/halt vocabulary are the same code the `base64` applet
// carries, so they are carried here too. `[adapted]` marks what changed for the other twelve
// encodings; every change has a row in UPSTREAM.md.
//
// The other codecs GNU's `basenc` needs (base32/base16/base2/z85 decoders and the encoders
// for all of them) are GNU `src/basenc.c` + `lib/base32.c` + `lib/base64.c` transcribed in
// `rfc.rs`, `pos85.rs`, `bignum.rs` and `base91.rs`; uucore's `features/encoding.rs` delegates
// those formats to the `data-encoding`/`z85` crates and has no streaming code for them at all,
// and spec card §11 does not allow the `base64` crate here, so the bit arithmetic is written
// out rather than called.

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

/// Which bytes an alphabet accepts, as a 256-entry table.
// upstream: `base_common::fast_decode` builds exactly this table (`alphabet_lookup`) from
// the wrapper's alphabet "so we can validate every byte before decoding".
pub fn alphabet_lookup(alphabet: &[u8]) -> [bool; 256] {
    let mut table = [false; 256];
    for &byte in alphabet {
        table[usize::from(byte)] = true;
    }
    table
}

/// Why a decode or encode stopped. `Invalid` is GNU's `basenc: invalid input` (exit 1),
/// reported after the decodable prefix has been written; `Stop` means our output reader went
/// away (04 §9) and is not an error of the input's.
// upstream: base_common.rs (`Halt`); `[adapted]` the message for `Invalid` is chosen by
// `run` from the format: `--z85`'s encoder refuses a length that is not a multiple of 4 with
// GNU's longer text (spec card §7.4). `[adapted]` `TooLarge` is gvnix-only (spec card §7.9,
// G12 review): `--base58`/`--base36` refuse an input over 256 KiB of number — encoding, or
// decoding text with too many significant symbols — with their own message, and it is a
// different word from `Invalid`, so the codec reports which one it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    Invalid,
    TooLarge,
    Stop,
}

/// Where encoded/decoded bytes go. Returning `false` stops the run.
// upstream: base_common.rs (`ByteSink`)
pub trait ByteSink {
    fn write(&mut self, bytes: &[u8]) -> bool;

    /// Flush before the next input read, so a reader on the other end of a pipe is never
    /// blocked behind a writer (what `cat`'s run loop does). Default: nothing to do.
    fn flush(&mut self) -> bool {
        true
    }
}

/// One codec of one invocation: bytes in, encoded/decoded bytes out, in whole groups with a
/// partial group carried across reads (spec card §7.8). Implemented by every encoder and
/// decoder in `rfc.rs`, `pos85.rs`, `bignum.rs` and `base91.rs`.
pub trait Codec {
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt>;

    /// End of input: the partial group, if any, and the closing newline of an encode.
    fn finish(&mut self, sink: &mut dyn ByteSink) -> Result<(), Halt>;
}

/// upstream-equivalent of `fast_encode::write_with_line_breaks`; the state machine is
/// `wrap_write` from `src/basenc.c` (fill up to the wrap column, newline, continue).
/// `col` is that `current_column`: how much of the current line is already written.
// upstream: base_common.rs (`wrap_write`); `[adapted]` `pub`, and used by every encoder here
// (ascii85's `<~` … `~>` delimiters count as columns too), not only base64's.
pub fn wrap_write(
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
    // `basenc.c`'s `wrap_write`: the newline after a column that reaches the wrap is
    // written at the START of the next call, not at the end of this one — so an error
    // that interrupts an encode (z85's length check) loses it. Measured: 30721 bytes
    // through `--z85 -w 1` give GNU 76799 bytes (38400 chars, last `\n` pending), while
    // an eager newline gives 76800.
    while !buf.is_empty() {
        if *col == wrap {
            if !sink.write(b"\n") {
                return Err(Halt::Stop);
            }
            *col = 0;
        }
        let take = (wrap - *col).min(buf.len());
        if !sink.write(&buf[..take]) {
            return Err(Halt::Stop);
        }
        *col += take;
        buf = &buf[take..];
    }
    Ok(())
}

/// The closing of an encode: `basenc.c` ends with `if (wrap_column && current_column > 0)
/// fputc ('\n', out);` — which is what makes `-w 4` on `abc` print one newline rather than
/// two, and empty input print nothing at all.
// upstream: base_common.rs (`Encoder::finish`'s tail); `[adapted]` a free function, used by
// every encoder.
pub fn finish_newline(wrap: usize, col: &mut usize, sink: &mut dyn ByteSink) -> Result<(), Halt> {
    if wrap > 0 && *col > 0 {
        if !sink.write(b"\n") {
            return Err(Halt::Stop);
        }
        *col = 0;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A sink that collects what it is given, and can refuse the run after `stop_at` bytes.
    pub(crate) struct Collect {
        pub bytes: Vec<u8>,
        stop_at: Option<usize>,
    }

    impl Collect {
        pub fn to(stop_at: Option<usize>) -> Collect {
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

    #[test]
    fn wrap_write_breaks_at_the_column() {
        // GNU's `wrap_write` DEFERS the newline after a column that reached the wrap to
        // the next call: after `abcdefgh` at -w 4 the sink holds `abcd\nefgh` and the
        // column is back at 4; `finish_newline` supplies the last one. The deferral is
        // observable only when an error interrupts an encode — z85's length check loses
        // the pending newline (measured: 30721 bytes through `--z85 -w 1` → 76799 bytes,
        // not 76800).
        let mut col = 0;
        let mut sink = Collect::to(None);
        wrap_write(&mut col, 4, b"abcdefgh", &mut sink).expect("writes");
        assert_eq!(sink.bytes, b"abcd\nefgh");
        assert_eq!(col, 4);
        finish_newline(4, &mut col, &mut sink).expect("newline");
        assert_eq!(sink.bytes, b"abcd\nefgh\n");
        assert_eq!(col, 0);
        // a following wrap_write emits the deferred newline first
        let mut col = 0;
        let mut sink = Collect::to(None);
        wrap_write(&mut col, 4, b"abcd", &mut sink).expect("writes");
        wrap_write(&mut col, 4, b"ef", &mut sink).expect("writes");
        assert_eq!(sink.bytes, b"abcd\nef");
        assert_eq!(col, 2);
        // an exact fill leaves the column at the wrap with no extra newline yet
        let mut col = 0;
        let mut sink = Collect::to(None);
        wrap_write(&mut col, 4, b"abcd", &mut sink).expect("writes");
        finish_newline(4, &mut col, &mut sink).expect("newline");
        assert_eq!(sink.bytes, b"abcd\n");
        // wrap 0: no breaks, no final newline
        let mut col = 0;
        let mut sink = Collect::to(None);
        wrap_write(&mut col, 0, b"abcd", &mut sink).expect("writes");
        finish_newline(0, &mut col, &mut sink).expect("nothing");
        assert_eq!(sink.bytes, b"abcd");
    }

    #[test]
    fn alphabet_tables_mark_exactly_the_alphabet() {
        let t = alphabet_lookup(b"01");
        assert!(t[usize::from(b'0')] && t[usize::from(b'1')]);
        assert!(!t[usize::from(b'2')]);
    }
}
