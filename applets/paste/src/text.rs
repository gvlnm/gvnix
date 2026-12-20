//! The `-z` text rendering: `paste`'s rows are the text schema (04 §9), and the default
//! rendering of a text row ends it with `\\n`. With `-z` the reference ends its lines with
//! NUL instead — so these rows must render with NUL wherever they become text (a terminal,
//! a file, a downstream text stage, or the forced-rows path of G4/G7). Without `-z`
//! `text_formatter` stays `None` and the core's default is already byte-exact.
//!
//! The bytes of the `line` field come from the core's own `render_value` — the function
//! the default text rendering uses — so the two cannot disagree (04 §9.1, same shape as
//! `rev`'s `-0` formatter).

use gvnix_applet_api::prelude::*;
use std::io;

pub struct ZeroRows;

impl TextFormatter for ZeroRows {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let mut out = Vec::new();
        zero_row(r.values(), &mut out);
        w.write_all(&out)
    }
}

/// The text of one `-z` row: the `line` field, then NUL instead of `\\n`.
fn zero_row(values: &[Value], out: &mut Vec<u8>) {
    if let Some(v) = values.first() {
        gvnix_applet_api::render_value(v, out)
    }
    out.push(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes_of(values: &[Value]) -> Vec<u8> {
        let mut out = Vec::new();
        zero_row(values, &mut out);
        out
    }

    #[test]
    fn a_row_becomes_its_line_followed_by_nul() {
        assert_eq!(
            bytes_of(&[Value::from_bytes(b"ab"), Value::U64(1)]),
            b"ab\0"
        );
        // The `line` value is written raw: NULs and high bytes are the data's own.
        assert_eq!(
            bytes_of(&[Value::from_bytes(b"a\x00\xff"), Value::U64(2)]),
            b"a\x00\xff\0"
        );
        // An empty line is an empty field, not a missing one.
        assert_eq!(bytes_of(&[Value::from_bytes(b""), Value::U64(3)]), b"\0");
        // The lineno field is not part of the text, as in the default rendering.
        assert_eq!(bytes_of(&[]), b"\0");
    }
}
