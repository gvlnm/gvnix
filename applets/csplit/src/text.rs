//! GNU's text for the rows of `coreutils.csplit@1` (04 §9): the piece's size in bytes, one
//! per line, and nothing else — the byte counts GNU prints on standard output (`csplit.c`'s
//! `fprintf (stdout, "%s\n", imaxtostr (bytes_written))`, `csplit.c:985`).
//!
//! There is no text fast path here (04 §9.1): `csplit` writes one row per piece, so there
//! is nothing to be saved by byte-rendering them by hand, and the G4/G7 `[rows path]` runs
//! go through this formatter by construction.
//!
//! A piece GNU would not print a count for never becomes a row in the first place (`run`
//! emits a row exactly where the reference prints one), so this formatter renders every
//! row it is handed: an elided empty piece (`-z`) and a run under `-s` produce no rows.

use gvnix_applet_api::prelude::*;
use std::io::{self, Write};

pub struct CsplitText;

impl CsplitText {
    pub fn new() -> CsplitText {
        CsplitText
    }

    /// One piece's size: the decimal byte count and a newline.
    fn write_size(&self, n: u64, w: &mut dyn Write) -> io::Result<()> {
        w.write_all(n.to_string().as_bytes())?;
        w.write_all(b"\n")
    }
}

impl TextFormatter for CsplitText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let n = match r.get(crate::schema::CSPLIT::BYTES) {
            Value::U64(n) => *n,
            Value::I64(n) => (*n).max(0) as u64,
            _ => 0,
        };
        self.write_size(n, w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(n: u64) -> String {
        let mut out: Vec<u8> = Vec::new();
        CsplitText::new().write_size(n, &mut out).expect("write");
        String::from_utf8(out).expect("utf-8")
    }

    /// Spec card §4 / GNU: the text of a piece is its size and a newline.
    #[test]
    fn a_piece_renders_as_its_size() {
        assert_eq!(render(6), "6\n");
        assert_eq!(render(15), "15\n");
        assert_eq!(render(0), "0\n");
        assert_eq!(render(43893), "43893\n");
    }
}
