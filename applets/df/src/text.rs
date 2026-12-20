//! The table: `print_table` (`df.c:377-410`), `get_header` (`df.c:568-647`) and the cell
//! formatting (`get_dev`'s column loop, `df.c:1141-1256`).
//!
//! GNU builds the whole table in memory and writes it once, after every entry has been
//! processed (`get_header`, then `get_dev` per entry, then `print_table`), so a diagnostic
//! about a later operand precedes the table. The same happens here: rows are collected, and
//! everything is written in `footer` — which the core only calls once a row has been
//! emitted, matching GNU's `file_systems_processed` test (`df.c:1841-1852`).

use crate::args::{Column, DfArgs, HeaderMode};
use crate::plan::column_field;
use crate::units;
use gvnix_applet_api::gnu::mbswidth;
use gvnix_applet_api::prelude::*;

/// `field_data[].width` and `field_data[].align` (`df.c:178-207`): the minimum column
/// width and the alignment of each field.
fn caption_and_width(c: Column) -> (&'static str, usize, bool /*right*/) {
    match c {
        Column::Source => ("Filesystem", 14, false),
        Column::Fstype => ("Type", 4, false),
        Column::Size => ("blocks", 5, true),
        Column::Used => ("Used", 5, true),
        Column::Avail => ("Available", 5, true),
        Column::Pct => ("Use%", 4, true),
        Column::Itotal => ("Inodes", 5, true),
        Column::Iused => ("IUsed", 5, true),
        Column::Iavail => ("IFree", 5, true),
        Column::IusePct => ("IUse%", 4, true),
        Column::Target => ("Mounted on", 0, false),
        Column::File => ("File", 0, false),
    }
}

/// A cell: its bytes and their display width.
struct Cell {
    b: Vec<u8>,
    w: usize,
}

pub struct DfText {
    a: DfArgs,
    /// The columns to print, in the order they were asked for.
    cols: Vec<Column>,
    ids: Vec<FieldId>,
    rows: Vec<Vec<Cell>>,
    widths: Vec<usize>,
}

impl DfText {
    pub fn new(a: &DfArgs, schema: &Arc<Schema>) -> DfText {
        // The columns of the arguments, restricted to the fields that are present (under a
        // `--select` or a `SELECT`, the schema is a projection of this one and may reorder
        // or drop fields). Fields the arguments do not name are appended in schema order.
        let present = |c: Column| {
            schema
                .field_id(column_field(c))
                .is_some_and(|i| schema.is_present(i))
        };
        let mut cols: Vec<Column> = a.columns.iter().copied().filter(|c| present(*c)).collect();
        for f in schema.fields.iter().enumerate() {
            if !schema.is_present(f.0 as FieldId) {
                continue;
            }
            if let Some(c) = column_of(&f.1.path)
                && !cols.contains(&c)
            {
                cols.push(c);
            }
        }
        let ids = cols
            .iter()
            .map(|c| schema.field_id(column_field(*c)).unwrap_or(0))
            .collect();
        // `columns[col]->width` starts at the field's minimum (`df.c:178-207`); the header
        // and the cells widen it (`get_header:645`, `get_dev:1252`).
        let widths = cols.iter().map(|c| caption_and_width(*c).1).collect();
        DfText {
            a: a.clone(),
            cols,
            ids,
            rows: Vec::new(),
            widths,
        }
    }

    /// The header cells (`get_header`), with the `size` column's unit (`df.c:575-614`).
    fn header_cells(&self) -> Vec<Cell> {
        self.cols
            .iter()
            .map(|c| {
                let (cap, _, _) = caption_and_width(*c);
                let text = match (c, self.a.header) {
                    (Column::Size, HeaderMode::Human) => "Size".to_string(),
                    (Column::Size, HeaderMode::Posix) => {
                        format!("{}-blocks", self.a.block.bytes)
                    }
                    (Column::Size, HeaderMode::Output) if self.a.block.autoscale => {
                        // `decode_output_arg` gives this column the caption `Size`
                        // (`df.c:479`), and `get_header` keeps it when the sizes are
                        // autoscaled (`df.c:580-582`).
                        "Size".to_string()
                    }
                    (Column::Size, _) => format!("{}-blocks", units::header_unit(&self.a.block)),
                    (Column::Avail, HeaderMode::Human | HeaderMode::Output) => "Avail".to_string(),
                    (Column::Pct, HeaderMode::Posix) => "Capacity".to_string(),
                    _ => cap.to_string(),
                };
                Cell::new(text.into_bytes(), &self.a)
            })
            .collect()
    }

    fn cells(&self, r: &RowRef<'_>) -> Vec<Cell> {
        self.cols
            .iter()
            .zip(&self.ids)
            .map(|(c, id)| match c {
                Column::Size
                | Column::Used
                | Column::Avail
                | Column::Itotal
                | Column::Iused
                | Column::Iavail => match r.get(*id) {
                    Value::U64(n) => Cell::new(self.number(*c, *n), &self.a),
                    _ => Cell::new(b"-".to_vec(), &self.a),
                },
                Column::Pct | Column::IusePct => match r.get(*id) {
                    Value::U64(n) => Cell::new(format!("{n}%").into_bytes(), &self.a),
                    _ => Cell::new(b"-".to_vec(), &self.a),
                },
                _ => {
                    let raw = match r.get(*id) {
                        Value::Str(s) => s.as_bytes().to_vec(),
                        Value::Bytes(b) => b.to_vec(),
                        _ => b"-".to_vec(),
                    };
                    // A mount point or device is shown as the bytes the table holds: no
                    // shell quoting, no trailing `:` (`df.c:1226-1240`).
                    Cell::new(raw, &self.a)
                }
            })
            .collect()
    }

    /// A numeric cell: `df_readable` for the column's family (`df.c:878-896`,
    /// `get_dev`'s `SIZE_FIELD`/`ITOTAL_FIELD`/… arms).
    fn number(&self, c: Column, bytes: u64) -> Vec<u8> {
        match c {
            Column::Size | Column::Used | Column::Avail if self.a.block.autoscale => {
                units::human(bytes, self.a.block.base_1024).into_bytes()
            }
            Column::Size | Column::Used | Column::Avail => {
                units::scaled(bytes, &self.a.block).into_bytes()
            }
            // Inodes: `input_units = output_units = 1` (`df.c:944`); only `-h`/`-H` scale
            // them, and then in units of one inode.
            _ if self.a.block.autoscale => units::human(bytes, self.a.block.base_1024).into_bytes(),
            _ => bytes.to_string().into_bytes(),
        }
    }
}

impl Cell {
    /// A cell after `replace_problematic_chars`, with its display width (`df.c:351-363`,
    /// and the `mbswidth` calls of `get_header`/`get_dev`).
    fn new(b: Vec<u8>, a: &DfArgs) -> Cell {
        let mut out = b;
        // `replace_problematic_chars` (`df.c:316-363`): on a terminal the invalid multibyte
        // sequences go too, in a pipe only the control characters.
        if a.tty {
            out = replace_invalid(&out);
        } else {
            for c in out.iter_mut() {
                if *c < 0x20 || *c == 0x7f {
                    *c = b'?';
                }
            }
        }
        let w = mbswidth(&out);
        Cell { b: out, w }
    }
}

/// `replace_invalid_chars` (`df.c:317-351`): each control character or byte that is not
/// part of a valid sequence becomes `?`.
fn replace_invalid(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    for ch in b.utf8_chunks() {
        for c in ch.valid().chars() {
            if c.is_control() {
                out.push(b'?');
            } else {
                let mut t = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut t).as_bytes());
            }
        }
        out.extend(std::iter::repeat_n(b'?', ch.invalid().len()));
    }
    out
}

fn column_of(path: &str) -> Option<Column> {
    Some(match path {
        "source" => Column::Source,
        "fstype" => Column::Fstype,
        "size" => Column::Size,
        "used" => Column::Used,
        "avail" => Column::Avail,
        "use_pct" => Column::Pct,
        "itotal" => Column::Itotal,
        "iused" => Column::Iused,
        "iavail" => Column::Iavail,
        "iuse_pct" => Column::IusePct,
        "file" => Column::File,
        "target" => Column::Target,
        _ => return None,
    })
}

impl TextFormatter for DfText {
    fn row(&mut self, r: &RowRef<'_>, _w: &mut TextWriter<'_>) -> std::io::Result<()> {
        let cells = self.cells(r);
        for (i, c) in cells.iter().enumerate() {
            if c.w > self.widths[i] {
                self.widths[i] = c.w;
            }
        }
        self.rows.push(cells);
        Ok(())
    }

    /// `print_table` (`df.c:377-410`).
    fn footer(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        let head = self.header_cells();
        for (i, c) in head.iter().enumerate() {
            if c.w > self.widths[i] {
                self.widths[i] = c.w;
            }
        }
        // The header first, then the rows, as GNU's `print_table` walks its table.
        self.rows.insert(0, head);
        let n = self.cols.len();
        for row in self.rows.iter() {
            for (j, c) in row.iter().enumerate() {
                if j > 0 {
                    w.write_all(b" ")?;
                }
                let right = caption_and_width(self.cols[j]).2;
                let pad = self.widths[j].saturating_sub(c.w);
                let last = j + 1 == n;
                // `ambsalign` with `MBA_NO_RIGHT_PAD` on the final column (`df.c:398-403`).
                if right {
                    w.write_all(&vec![b' '; pad])?;
                    w.write_all(&c.b)?;
                } else {
                    w.write_all(&c.b)?;
                    if !last {
                        w.write_all(&vec![b' '; pad])?;
                    }
                }
            }
            w.write_all(b"\n")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(tty: bool) -> crate::args::DfArgs {
        let mut a = crate::args::parsed(&[], &[]).expect("parses");
        a.tty = tty;
        a
    }

    #[test]
    fn the_field_table_of_gnu_s_fields() {
        // `df.c:178-207` verbatim: the caption, the minimum width, the alignment. The
        // minimum is what makes a short mount table still print a 14-column Filesystem
        // field; `Mounted on` and `File` have none because they are last.
        for (c, caption, width, right) in [
            (Column::Source, "Filesystem", 14, false),
            (Column::Fstype, "Type", 4, false),
            (Column::Size, "blocks", 5, true),
            (Column::Used, "Used", 5, true),
            (Column::Avail, "Available", 5, true),
            (Column::Pct, "Use%", 4, true),
            (Column::Itotal, "Inodes", 5, true),
            (Column::Iused, "IUsed", 5, true),
            (Column::Iavail, "IFree", 5, true),
            (Column::IusePct, "IUse%", 4, true),
            (Column::Target, "Mounted on", 0, false),
            (Column::File, "File", 0, false),
        ] {
            assert_eq!(caption_and_width(c), (caption, width, right), "{c:?}");
        }
    }

    #[test]
    fn every_field_name_of_the_schema_names_a_column() {
        // The map from a schema field to the column that renders it — the reverse of
        // `plan::column_field`, and what decides which of the present fields appear.
        for (name, c) in [
            ("source", Column::Source),
            ("fstype", Column::Fstype),
            ("size", Column::Size),
            ("used", Column::Used),
            ("avail", Column::Avail),
            ("use_pct", Column::Pct),
            ("itotal", Column::Itotal),
            ("iused", Column::Iused),
            ("iavail", Column::Iavail),
            ("iuse_pct", Column::IusePct),
            ("file", Column::File),
            ("target", Column::Target),
        ] {
            assert_eq!(column_of(name), Some(c), "{name}");
        }
        assert_eq!(column_of("nope"), None);
        assert_eq!(
            column_of("pcent"),
            None,
            "the `--output` name is not the field name"
        );
    }

    #[test]
    fn in_a_pipe_only_control_characters_become_query_marks() {
        // `replace_control_chars` (`df.c:300-312`): the bytes that are not printable in the
        // C sense go, and nothing else — a name with invalid UTF-8 keeps its bytes.
        let a = args(false);
        let c = Cell::new("a\nb\tx\u{7f}".into(), &a);
        assert_eq!(c.b, b"a?b?x?");
        assert_eq!(c.w, 6);
        let c = Cell::new(b"caf\xc3\xa9".to_vec(), &a);
        assert_eq!(c.b, b"caf\xc3\xa9", "valid UTF-8 is not touched");
    }

    #[test]
    fn on_a_terminal_the_invalid_multibyte_sequences_go_too() {
        // `replace_invalid_chars` (`df.c:317-351`): each byte that is not part of a valid
        // sequence becomes `?`. This is the `isatty (STDOUT_FILENO)` branch of
        // `replace_problematic_chars`, which no pipeline can reach.
        let a = args(true);
        let c = Cell::new(b"caf\xc3\xa9 and \xff!".to_vec(), &a);
        assert_eq!(
            c.b, b"caf\xc3\xa9 and ?!",
            "the valid \u{e9} stays, the byte that is not part of a sequence goes"
        );
        assert_eq!(
            c.w, 11,
            "eleven columns: the escaped bytes count as one, \u{e9} as one"
        );
        // A wide character counts as two columns, as `mbswidth` says, and a combining mark
        // as none: that is what the table's padding is built from.
        let c = Cell::new("a漢e\u{301}".into(), &a);
        assert_eq!(c.w, 4);
    }
}
