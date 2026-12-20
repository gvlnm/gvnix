//! GNU's text for the rows of `coreutils.shuf@1` (04 §9).
//!
//! A shuffled stream's text is one field of a row and nothing else: the line as the
//! reference printed it, then the line delimiter. `-z` changes that delimiter (shuf.c:474
//! sets `eolbyte`), and every line gets one — including a last line the input left
//! unterminated, which the reference appends the delimiter for *before* it counts lines
//! (shuf.c:264-266: `if (used && buf[used - 1] != eolbyte) buf[used++] = eolbyte;`),
//! which is spec card §7.5. `n` and `index` are never printed: they are what `--sql`
//! and `--emit` read, and GNU prints no line numbers for this command.
//!
//! `run.rs` already puts a line's bytes and a number's decimal text into the row, so
//! there is nothing to format here; [`line`] and [`write_line`] are the one implementation
//! both this formatter and the text fast path (04 §9.1) call, which is what makes the
//! bytes of the two paths equal — G4 and G7 check every case on both.

use crate::schema::SHUF;
use gvnix_applet_api::prelude::*;
use std::io;

/// A row's `line` as bytes, whichever way the applet made them (`Str` for what fits in
/// a string, `Bytes` for a line that does not: the input is bytes, never text).
pub fn line<'a>(r: &RowRef<'a>) -> &'a [u8] {
    match r.get(SHUF::LINE) {
        Value::Str(s) => s.as_bytes(),
        Value::Bytes(b) => b,
        _ => b"",
    }
}

/// One line: its bytes, then the delimiter. Generic over where they are appended — the
/// core's `TextWriter` for a row, a buffer for the text fast path and for `-o FILE`.
pub fn write_line<W: io::Write>(w: &mut W, text: &[u8], term: u8) -> io::Result<()> {
    w.write_all(text)?;
    w.write_all(&[term])
}

/// [`write_line`] into a buffer, where the two `write_all`s cannot fail (a `Vec` grows).
/// `run`'s text fast path and its `-o FILE` both go through here, so the bytes of every
/// text path are the same bytes, which is what G4 and G7 compare.
pub fn push_line(buf: &mut Vec<u8>, text: &[u8], term: u8) {
    let _ = write_line(buf, text, term);
}

pub struct ShufText {
    term: u8,
}

impl ShufText {
    pub fn new(a: &crate::args::ShufArgs) -> ShufText {
        ShufText {
            term: if a.zero { 0_u8 } else { b'\n' },
        }
    }
}

impl TextFormatter for ShufText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        write_line(w, line(r), self.term)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The delimiter follows `-z`, and a row's text is its line plus the delimiter: what
    /// GNU writes for one line (measured with `cargo xtask gnu-run shuf -- -z -e a b`,
    /// which writes `a\0b\0`).
    #[test]
    fn one_line_is_the_line_plus_the_delimiter() {
        let mut buf: Vec<u8> = vec![];
        write_line(&mut buf, b"a", b'\n').expect("writes");
        write_line(&mut buf, b"b", 0_u8).expect("writes");
        assert_eq!(buf, vec![b'a', b'\n', b'b', b'\0']);
    }

    /// The delimiter the formatter prints is the one the arguments chose (shuf.c:474
    /// sets `eolbyte` for `-z`), and `run` writes its rows with the same one.
    #[test]
    fn the_delimiter_follows_the_arguments() {
        let plain = crate::args::tests::p(&[]);
        assert_eq!(ShufText::new(&plain).term, b'\n');
        let z = crate::args::tests::p(&["-z"]);
        assert_eq!(ShufText::new(&z).term, 0_u8);
    }
}
