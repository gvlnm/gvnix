use gvnix_applet_api::prelude::*;
use std::io;

/// `-0` changes the separator between rows, so `rev`'s text rendering of its rows ends each
/// one with NUL instead of a newline (04 §9). The bytes of the `line` field are written by
/// the core's own `render_value` — the function the default text rendering uses — so the
/// two cannot disagree.
///
/// Without `-0` there is nothing to change and `Rev::text_formatter` returns `None`, which
/// keeps the core's default rendering.
pub struct ZeroRows;

impl TextFormatter for ZeroRows {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let mut out = Vec::new();
        zero_row(r.values(), &mut out);
        w.write_all(&out)
    }
}

/// The text of one `-0` row: a text row is its `line` field (`render_row` in the api),
/// followed by NUL instead of `\n`.
fn zero_row(values: &[Value], out: &mut Vec<u8>) {
    if let Some(v) = values.first() {
        gvnix_applet_api::render_value(v, out);
    }
    out.push(0);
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
            bytes_of(&[Value::from_bytes(b"ba"), Value::U64(1)]),
            b"ba\0"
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
