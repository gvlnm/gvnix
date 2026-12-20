//! `csv` (RFC 4180: a header line, `,`, fields quoted when they hold `,` `"` CR or LF) and
//! `tsv` (a header line, tab-separated, `\\` `\t` `\n` `\r` escaped, never quoted). Empty
//! cells are `Absent`/`Null` on the way out and `Null` on the way in; nested values are
//! their JSON text.

use crate::{Decoder, Encoder, Record, err, present, scalar_text_named};
use gvnix_core::{Schema, Value};
use std::io::BufRead;

pub struct CsvEncoder {
    id: gvnix_core::SchemaId,
    fields: Vec<(usize, String)>,
    sep: u8,
}

impl CsvEncoder {
    pub fn new(schema: &Schema, sep: u8) -> CsvEncoder {
        CsvEncoder {
            id: schema.id.clone(),
            fields: present(schema),
            sep,
        }
    }

    fn cell(&self, text: &[u8], out: &mut Vec<u8>) {
        if self.sep == b'\t' {
            for &b in text {
                match b {
                    b'\\' => out.extend_from_slice(b"\\\\"),
                    b'\t' => out.extend_from_slice(b"\\t"),
                    b'\n' => out.extend_from_slice(b"\\n"),
                    b'\r' => out.extend_from_slice(b"\\r"),
                    _ => out.push(b),
                }
            }
            return;
        }
        if text
            .iter()
            .any(|&b| b == self.sep || b == b'"' || b == b'\n' || b == b'\r')
        {
            out.push(b'"');
            for &b in text {
                if b == b'"' {
                    out.push(b'"');
                }
                out.push(b);
            }
            out.push(b'"');
        } else {
            out.extend_from_slice(text);
        }
    }
}

impl Encoder for CsvEncoder {
    fn header(&mut self, out: &mut Vec<u8>) {
        for (i, (_, name)) in self.fields.iter().enumerate() {
            if i > 0 {
                out.push(self.sep);
            }
            self.cell(name.as_bytes(), out);
        }
        out.push(b'\n');
    }

    fn row(&mut self, schema: &Schema, row: &[Value], out: &mut Vec<u8>) {
        if schema.id != self.id {
            return;
        }
        let mut text = Vec::new();
        for (i, (id, _)) in self.fields.iter().enumerate() {
            if i > 0 {
                out.push(self.sep);
            }
            text.clear();
            scalar_text_named(
                row.get(*id).unwrap_or(&Value::Absent),
                crate::key_names(schema, *id),
                &mut text,
            );
            self.cell(&text, out);
        }
        out.push(b'\n');
    }
}

pub struct CsvDecoder {
    sep: u8,
    header: Option<Vec<String>>,
    record: u64,
}

impl CsvDecoder {
    pub fn new(sep: u8) -> CsvDecoder {
        CsvDecoder {
            sep,
            header: None,
            record: 0,
        }
    }

    /// One record's cells, or `None` at the end of the input.
    fn cells(&mut self, r: &mut dyn BufRead) -> Result<Option<Vec<Vec<u8>>>, crate::DecodeError> {
        let mut line = Vec::new();
        let io = |e: std::io::Error| crate::DecodeError(e.to_string());
        if r.read_until(b'\n', &mut line).map_err(io)? == 0 {
            return Ok(None);
        }
        self.record += 1;
        if self.sep == b'\t' {
            let l = trim_eol(&line);
            return Ok(Some(l.split(|&b| b == b'\t').map(unescape_tsv).collect()));
        }
        // CSV: a quoted field may hold newlines; read on until the quotes balance.
        while line.iter().filter(|&&b| b == b'"').count() % 2 == 1 {
            if r.read_until(b'\n', &mut line).map_err(io)? == 0 {
                return err(format!("record {}: unterminated quoted field", self.record));
            }
        }
        let l = trim_eol(&line);
        let mut cells = Vec::new();
        let mut cur = Vec::new();
        let (mut quoted, mut i) = (false, 0);
        while i < l.len() {
            let b = l[i];
            if quoted {
                if b == b'"' {
                    if l.get(i + 1) == Some(&b'"') {
                        cur.push(b'"');
                        i += 1;
                    } else {
                        quoted = false;
                    }
                } else {
                    cur.push(b);
                }
            } else if b == b'"' && cur.is_empty() {
                quoted = true;
            } else if b == self.sep {
                cells.push(std::mem::take(&mut cur));
            } else {
                cur.push(b);
            }
            i += 1;
        }
        cells.push(cur);
        Ok(Some(cells))
    }
}

fn trim_eol(l: &[u8]) -> &[u8] {
    let l = l.strip_suffix(b"\n").unwrap_or(l);
    l.strip_suffix(b"\r").unwrap_or(l)
}

fn unescape_tsv(c: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(c.len());
    let mut it = c.iter();
    while let Some(&b) = it.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match it.next() {
            Some(b't') => out.push(b'\t'),
            Some(b'n') => out.push(b'\n'),
            Some(b'r') => out.push(b'\r'),
            Some(&x) => out.push(x),
            None => out.push(b'\\'),
        }
    }
    out
}

impl Decoder for CsvDecoder {
    fn next(&mut self, r: &mut dyn BufRead) -> Result<Option<Record>, crate::DecodeError> {
        if self.header.is_none() {
            let Some(h) = self.cells(r)? else {
                return Ok(None);
            };
            let names = h
                .into_iter()
                .map(|c| String::from_utf8(c).map_err(|_| ()))
                .collect::<Result<Vec<_>, _>>();
            let Ok(names) = names else {
                return err("the header line is not UTF-8");
            };
            self.header = Some(names);
        }
        let Some(cells) = self.cells(r)? else {
            return Ok(None);
        };
        let names = self.header.as_deref().unwrap_or_default();
        if cells.len() != names.len() {
            return err(format!(
                "record {}: {} fields, the header has {}",
                self.record,
                cells.len(),
                names.len()
            ));
        }
        Ok(Some(
            names
                .iter()
                .cloned()
                .zip(cells)
                .map(|(n, c)| {
                    let v = if c.is_empty() {
                        Value::Null
                    } else {
                        match String::from_utf8(c) {
                            Ok(s) => Value::Str(s.into()),
                            Err(e) => Value::Bytes(e.into_bytes().into()),
                        }
                    };
                    (n, v)
                })
                .collect(),
        ))
    }
}
