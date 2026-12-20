//! The text rendering of `tac`'s rows (04 §9).
//!
//! `tac`'s rows are the text schema and its `line` field is the record's own bytes,
//! but the *separator* is not part of them: the input put one between every pair of
//! records — in front of each record with `-b` — and where a row becomes text again
//! (a terminal, a file, a downstream text stage, or the forced-rows path of G4/G7)
//! it has to go back there. The core's default rendering ends a text row with
//! `\\n`, which is right only for the default separator without `-b`, so
//! [`Rows`] is installed for every other case.
//!
//! The bytes of the `line` field are the bytes [`render_value`] renders for the two
//! variants that field can hold — text and bytes, which is all
//! [`Value::from_bytes`](gvnix_applet_api::Value::from_bytes) ever puts there — written
//! straight to the writer the core hands the formatter instead of through a buffer of
//! the row's own size. [`record_writes`] is the same pair of bytes in the same order
//! for the direct byte writes `run` uses when the consumer takes text (04 §9.1), and
//! `row_becomes_the_same_bytes_whichever_way` checks the three against each other.
//!
//! [`render_value`]: gvnix_applet_api::render_value

use std::io;

use gvnix_applet_api::prelude::*;

/// Renders each row as its `line` with the separator in front of it (`-b`) or behind
/// it, which is where the input had it.
pub struct Rows {
    separator: Vec<u8>,
    before: bool,
}

impl Rows {
    pub fn new(separator: Vec<u8>, before: bool) -> Rows {
        Rows { separator, before }
    }
}

impl TextFormatter for Rows {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        write_row_bytes(r.values(), &self.separator, self.before, w)
    }
}

/// The text of one row, written out: the `line` field, raw, with the separator on the
/// side the input had it.
///
/// Written through the caller's writer rather than into a buffer of its own, because
/// the field is already the bytes a row becomes text out of: a 64 MiB record rendered
/// through a temporary costs 64 MiB of peak for no other reason (G7's
/// `tac-long-line`, NOTES.md "Memory"). Only the field variants that are not already
/// bytes go the way of [`render_value`], and `tac`'s schema never puts one there —
/// `run` hands the `line` field [`Value::from_bytes`] of a record and nothing else.
///
/// [`render_value`]: gvnix_applet_api::render_value
pub fn write_row_bytes<W: io::Write + ?Sized>(
    values: &[Value],
    separator: &[u8],
    before: bool,
    w: &mut W,
) -> io::Result<()> {
    if before {
        w.write_all(separator)?;
    }
    if let Some(v) = values.first() {
        match v {
            // As `render_value` renders them, and byte-for-byte what the row path of
            // `Value::from_bytes` can hold.
            Value::Absent | Value::Null => {}
            Value::Str(s) => w.write_all(s.as_bytes())?,
            Value::Bytes(b) => w.write_all(b)?,
            other => {
                let mut out = Vec::new();
                gvnix_applet_api::render_value(other, &mut out);
                w.write_all(&out)?;
            }
        }
    }
    if !before {
        w.write_all(separator)?;
    }
    Ok(())
}

/// [`write_row_bytes`] into a buffer, for the tests that compare one path with
/// another; the rendering itself has no buffer of its own.
#[cfg(test)]
pub fn row_bytes(values: &[Value], separator: &[u8], before: bool, out: &mut Vec<u8>) {
    // `Vec` never fails a write; it is a writer so that the rendering above has one.
    let _ = write_row_bytes(values, separator, before, out);
}

/// The two writes that put one terminated record on the wire as text: the same bytes,
/// in the same order, as [`row_bytes`] renders for its row. `run` uses this where the
/// consumer takes text, so no record has to be built into a value first (04 §9.1).
pub fn record_writes<'a>(content: &'a [u8], separator: &'a [u8], before: bool) -> [&'a [u8]; 2] {
    if before {
        [separator, content]
    } else {
        [content, separator]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(values: &[Value], separator: &[u8], before: bool) -> Vec<u8> {
        let mut out = Vec::new();
        row_bytes(values, separator, before, &mut out);
        out
    }

    fn row(line: &[u8]) -> Vec<Value> {
        vec![Value::from_bytes(line), Value::U64(1)]
    }

    #[test]
    fn a_row_becomes_its_line_followed_by_the_separator() {
        assert_eq!(rendered(&row(b"ab"), b"\n", false), b"ab\n");
        // The default separator is no exception: the rendering is the core's, spelled.
        assert_eq!(rendered(&row(b"a"), b"\n", false), b"a\n");
        // A multi-byte separator is written whole, once.
        assert_eq!(rendered(&row(b"ab"), b"ab", false), b"abab");
        // An empty record is an empty field, not a missing one.
        assert_eq!(rendered(&row(b""), b"\n", false), b"\n");
    }

    #[test]
    fn with_before_the_separator_comes_first() {
        assert_eq!(rendered(&row(b"ab"), b"\n", true), b"\nab");
        assert_eq!(rendered(&row(b"ab"), b",", true), b",ab");
        assert_eq!(rendered(&row(b""), b"\0", true), b"\0");
    }

    #[test]
    fn the_bytes_field_is_written_raw() {
        // A record that is not valid UTF-8 keeps every byte: NULs and high bytes are
        // the data's own, as in `paste`'s formatter.
        assert_eq!(rendered(&row(b"a\x00\xff"), b"\n", false), b"a\x00\xff\n");
        assert_eq!(
            rendered(&[Value::Absent, Value::U64(1)], b"\n", false),
            b"\n",
            "an absent field renders as no bytes, as the default rendering does"
        );
    }

    #[test]
    fn row_becomes_the_same_bytes_whichever_way() {
        // The formatter's own write (`write_row_bytes`, what `Rows::row` does), the
        // buffer-filling helper the tests and `record_writes` are checked against, and
        // the raw writes `run` takes when the consumer takes text: one answer.
        for (line, sep, before) in [
            (&b"a"[..], &b"\n"[..], false),
            (&b""[..], &b"\n"[..], false),
            (&b"\xff\xfe"[..], &b"\0"[..], false),
            (&b"caf\xc3\xa9"[..], &b"\xc3\xa9"[..], true),
        ] {
            for v in [
                Value::from_bytes(line),
                Value::Str(std::sync::Arc::from(
                    String::from_utf8_lossy(line).into_owned(),
                )),
            ] {
                let mut through_writer = Vec::new();
                write_row_bytes(
                    &[v.clone(), Value::U64(7)],
                    sep,
                    before,
                    &mut through_writer,
                )
                .expect("a Vec never fails a write");
                let mut through_buffer = Vec::new();
                row_bytes(
                    &[v.clone(), Value::U64(7)],
                    sep,
                    before,
                    &mut through_buffer,
                );
                assert_eq!(
                    through_writer, through_buffer,
                    "{line:?} {sep:?} before={before} as {v:?}"
                );
                // Which is the core's own answer for the field, plus the separator.
                let mut field = Vec::new();
                gvnix_applet_api::render_value(&v, &mut field);
                let expected: Vec<u8> = if before {
                    [sep, &field, b""][..].concat()
                } else {
                    [field.as_slice(), sep].concat()
                };
                assert_eq!(through_buffer, expected, "{line:?} {sep:?} before={before}");
            }
        }
    }

    #[test]
    fn a_field_that_is_not_bytes_still_renders_as_the_core_renders_it() {
        // `run` never puts one there, but the formatter answers for the whole schema.
        let mut out = Vec::new();
        write_row_bytes(&[Value::U64(42)], b"\n", false, &mut out).expect("writer");
        assert_eq!(out, b"42\n");
        let mut out = Vec::new();
        write_row_bytes(&[Value::Absent], b",", true, &mut out).expect("writer");
        assert_eq!(out, b",");
    }

    #[test]
    fn the_direct_writes_are_what_the_formatter_would_render() {
        // 04 §9.1: `run` may hand the bytes of a record straight to the output only
        // because these are the bytes the row would become.
        for (line, sep, before) in [
            (&b"a"[..], &b"\n"[..], false),
            (&b"a"[..], &b"\n"[..], true),
            (&b""[..], &b"\n"[..], false),
            (&b"rec"[..], &b","[..], false),
            (&b"rec"[..], &b","[..], true),
            (&b"\xff"[..], &b"\0"[..], false),
            (&b"x"[..], &b"ab"[..], true),
        ] {
            let mut through_row = Vec::new();
            row_bytes(&row(line), sep, before, &mut through_row);
            let mut through_writes: Vec<u8> = Vec::new();
            for piece in record_writes(line, sep, before) {
                through_writes.extend_from_slice(piece);
            }
            assert_eq!(through_writes, through_row, "{line:?} {sep:?} {before}");
        }
    }
}
