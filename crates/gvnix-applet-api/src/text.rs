//! Text rendering (04 §9): `TextFormatter`, the row view, and the default rendering used at
//! the text boundary when an applet has no formatter.

use gvnix_core::{FieldId, Schema, Value};
use std::io::{self, Write};
use std::sync::Arc;

/// A borrowed row plus its schema.
#[derive(Clone, Copy, Debug)]
pub struct RowRef<'a> {
    schema: &'a Arc<Schema>,
    values: &'a [Value],
}

impl<'a> RowRef<'a> {
    pub(crate) fn new(schema: &'a Arc<Schema>, values: &'a [Value]) -> RowRef<'a> {
        RowRef { schema, values }
    }

    pub fn schema(&self) -> &'a Arc<Schema> {
        self.schema
    }

    /// The value of field `id` (`Absent` when out of range).
    pub fn get(&self, id: FieldId) -> &'a Value {
        static ABSENT: Value = Value::Absent;
        self.values.get(id as usize).unwrap_or(&ABSENT)
    }

    pub fn get_named(&self, name: &str) -> Option<&'a Value> {
        self.schema.field_id(name).map(|i| self.get(i))
    }

    pub fn values(&self) -> &'a [Value] {
        self.values
    }
}

/// Where a [`TextFormatter`] writes.
pub struct TextWriter<'a> {
    w: &'a mut dyn Write,
}

impl std::fmt::Debug for TextWriter<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TextWriter")
    }
}

impl<'a> TextWriter<'a> {
    pub(crate) fn new(w: &'a mut dyn Write) -> TextWriter<'a> {
        TextWriter { w }
    }
}

impl Write for TextWriter<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.w.write(b)
    }
    fn write_all(&mut self, b: &[u8]) -> io::Result<()> {
        self.w.write_all(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.w.flush()
    }
}

/// GNU text rendering of an applet's rows (04 §9). Output must be byte-identical to GNU.
pub trait TextFormatter: Send {
    fn header(&mut self, _w: &mut TextWriter<'_>) -> io::Result<()> {
        Ok(())
    }
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()>;
    /// Whether `header` is written even when no row comes (procps `ps -p 99999` prints its
    /// column header and exits 1; api-0.84). By default the header goes out with the first
    /// row, and a stage without rows prints nothing.
    fn header_without_rows(&self) -> bool {
        false
    }
    /// The schema fields its columns show (api-0.158). The core names those that this system
    /// does not have in a note after the table; empty: no note.
    fn shown_fields(&self) -> Vec<&str> {
        Vec::new()
    }
    /// E.g. `du -c` total, `wc` total.
    fn footer(&mut self, _w: &mut TextWriter<'_>) -> io::Result<()> {
        Ok(())
    }
}

/// Appends the text form of one value: strings and bytes raw, integers in decimal, floats
/// as `gvnix_core::float_text` (`2.0`, `0.5`, `1e20`), `Null`/`Absent` as nothing, lists
/// comma-separated.
pub fn render_value(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Absent | Value::Null => {}
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::I64(n) | Value::Time(n) | Value::Dur(n) => {
            out.extend_from_slice(n.to_string().as_bytes())
        }
        Value::U64(n) => out.extend_from_slice(n.to_string().as_bytes()),
        Value::F64(n) => out.extend_from_slice(gvnix_core::float_text(*n).as_bytes()),
        Value::Str(s) => out.extend_from_slice(s.as_bytes()),
        Value::Bytes(b) => out.extend_from_slice(b),
        Value::List(l) => {
            for (i, x) in l.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                render_value(x, out);
            }
        }
        Value::Map(m) => {
            for (i, (_, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                render_value(x, out);
            }
        }
    }
}

/// The default text rendering of a row: a text row is its `line` plus `\n`; any other row
/// is its present fields separated by tabs, plus `\n`. A time is its UTC text and a
/// duration its literal (api-0.121, owner 2026-12-05: `--select path,mtime` read
/// `1796367018838173200`), the forms `CAST(x AS TEXT)` gives and `--sql` reads back
/// (`2026-12-04 06:50:18.838173200`, `90m`); [`render_value`] keeps the integer for
/// applets' own formatters.
pub(crate) fn render_row(schema: &Schema, row: &[Value], out: &mut Vec<u8>) {
    if schema.id.applet == "gvnix.text" {
        if let Some(v) = row.first() {
            render_value(v, out);
        }
        out.push(b'\n');
        return;
    }
    let mut first = true;
    for (v, present) in row.iter().zip(&schema.present) {
        if !*present {
            continue;
        }
        if !first {
            out.push(b'\t');
        }
        first = false;
        match v {
            Value::Time(ns) => out.extend_from_slice(gvnix_sql::timetext::format(*ns).as_bytes()),
            Value::Dur(ns) => out.extend_from_slice(gvnix_sql::literal::dur_sql(*ns).as_bytes()),
            v => render_value(v, out),
        }
    }
    out.push(b'\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_core::{FieldCost, FieldDef, LogicalType, SchemaId};

    #[test]
    fn text_rows_render_as_lines() {
        let mut out = Vec::new();
        render_row(
            &Schema::text(),
            &[Value::from("a b"), Value::U64(1)],
            &mut out,
        );
        render_row(
            &Schema::text(),
            &[Value::Bytes(Arc::from(&b"\xff"[..])), Value::U64(2)],
            &mut out,
        );
        assert_eq!(out, b"a b\n\xff\n");
    }

    /// api-0.121: times and durations in the default rows are readable, as CAST gives them.
    #[test]
    fn times_and_durations_render_as_text() {
        let s = Schema::new(
            SchemaId::new("t", "1"),
            vec![
                FieldDef::new("t", LogicalType::Time, FieldCost::Free, "t"),
                FieldDef::new("d", LogicalType::Dur, FieldCost::Free, "d"),
            ],
        );
        let mut out = Vec::new();
        render_row(
            &s,
            &[
                Value::Time(1_796_367_018_838_173_200),
                Value::Dur(5_400_000_000_000),
            ],
            &mut out,
        );
        render_row(&s, &[Value::Time(0), Value::Dur(1_500_000_000)], &mut out);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "2026-12-04 06:50:18.838173200\t90m\n1970-01-01 00:00:00\t1500ms\n"
        );
    }

    #[test]
    fn other_rows_render_present_fields_tab_separated() {
        let s = Schema::new(
            SchemaId::new("t", "1"),
            vec![
                FieldDef::new("a", LogicalType::U64, FieldCost::Free, "a"),
                FieldDef::new("b", LogicalType::Str, FieldCost::Free, "b"),
                FieldDef::new("c", LogicalType::List, FieldCost::Free, "c"),
            ],
        )
        .with_present(&["a", "c"])
        .unwrap();
        let mut out = Vec::new();
        let row = [
            Value::U64(7),
            Value::Absent,
            Value::List(vec![Value::Bool(true), Value::Null, Value::I64(-1)]),
        ];
        render_row(&s, &row, &mut out);
        assert_eq!(out, b"7\ttrue,,-1\n");
    }

    #[test]
    fn row_ref_lookup() {
        let s = Schema::text();
        let vals = [Value::from("x"), Value::U64(3)];
        let r = RowRef::new(&s, &vals);
        assert_eq!(r.get_named("lineno"), Some(&Value::U64(3)));
        assert_eq!(r.get(9), &Value::Absent);
        assert_eq!(r.get_named("nope"), None);
    }
}
