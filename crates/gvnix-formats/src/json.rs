//! `jsonl`: one JSON object per row, present fields in schema order. `ljsonl`: the same
//! line with a first member `"l"` holding the byte length of the whole line including its
//! `\n`, so a reader that lands anywhere can check a frame boundary without parsing.
//!
//! A `Value::Map` inside a row (an element of a `List` field, `id`'s `groups`) has
//! field ids of its producer's schema as keys (api-0.57). They are written as the names in
//! the field's [`FieldDef::keys`] (api-0.60), `{"gid":4,"group":"adm"}`, which a projection
//! carries with the field. A key that names no field, or a field with no `keys` (a computed
//! column), is written as its number.

//!
//! `jsonl+schema`: `jsonl` after a first line with the fields and their types ([`ON_TOP`]).

use crate::{Decoder, Encoder, Record, b64, err, present};
use gvnix_core::{FieldDef, LogicalType, Schema, Value};
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use std::io::BufRead;

/// The only member of a line that is no record but the list of fields:
/// `{"$gvnix_schema":{"fields":[{"name":"time","type":"time","unit":"ns"}]}}`.
pub const ON_TOP: &str = "$gvnix_schema";

/// The longest such line: it is data from outside.
const MAX_ON_TOP: usize = 64 << 10;

pub struct JsonlEncoder {
    id: gvnix_core::SchemaId,
    fields: Vec<(usize, String)>,
    length_prefixed: bool,
    /// The first line, if any.
    on_top: Vec<u8>,
}

impl JsonlEncoder {
    pub fn new(schema: &Schema, length_prefixed: bool) -> JsonlEncoder {
        JsonlEncoder {
            id: schema.id.clone(),
            fields: present(schema),
            length_prefixed,
            on_top: Vec::new(),
        }
    }

    /// With the list of fields as the first line.
    pub fn with_schema(mut self, schema: &Schema) -> JsonlEncoder {
        let out = &mut self.on_top;
        out.extend_from_slice(format!("{{\"{ON_TOP}\":{{\"fields\":[").as_bytes());
        for (i, (id, name)) in self.fields.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            let t = type_name(schema.fields[*id].ty);
            out.extend_from_slice(b"{\"name\":");
            write_str(name, out);
            out.extend_from_slice(format!(",\"type\":\"{t}\"").as_bytes());
            if matches!(t, "time" | "dur") {
                out.extend_from_slice(b",\"unit\":\"ns\"");
            }
            out.push(b'}');
        }
        out.extend_from_slice(b"]}}\n");
        self
    }
}

/// A type as schema files name it, as the value reads back from JSON.
fn type_name(t: LogicalType) -> &'static str {
    use LogicalType as T;
    match t {
        T::Bool => "bool",
        T::I64 => "i64",
        T::U64 | T::Mode => "u64",
        T::F64 => "f64",
        T::Time => "time",
        T::Dur => "dur",
        T::List => "list",
        T::Bytes => "bytes",
        // a nested object is read as its text
        T::Str | T::StrOrBytes | T::Path | T::Map => "str",
    }
}

impl Encoder for JsonlEncoder {
    fn header(&mut self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.on_top);
    }

    fn row(&mut self, schema: &Schema, row: &[Value], out: &mut Vec<u8>) {
        if schema.id != self.id {
            return;
        }
        let mut body = Vec::new();
        for (id, name) in &self.fields {
            let v = row.get(*id).unwrap_or(&Value::Absent);
            if matches!(v, Value::Absent) {
                continue;
            }
            if !body.is_empty() {
                body.push(b',');
            }
            write_str(name, &mut body);
            body.push(b':');
            write_value_named(v, crate::key_names(schema, *id), &mut body);
        }
        if !self.length_prefixed {
            out.push(b'{');
            out.extend_from_slice(&body);
            out.extend_from_slice(b"}\n");
            return;
        }
        // `{"l":N` + (`,` body) + `}\n`, where N counts every byte of it: a fixed point in
        // the number of digits of N.
        let rest = body.len() + usize::from(!body.is_empty()) + 2;
        let mut n = 5 + rest + 1;
        loop {
            let total = 5 + n.to_string().len() + rest;
            if total == n {
                break;
            }
            n = total;
        }
        out.extend_from_slice(format!("{{\"l\":{n}").as_bytes());
        if !body.is_empty() {
            out.push(b',');
            out.extend_from_slice(&body);
        }
        out.extend_from_slice(b"}\n");
    }
}

fn write_str(s: &str, out: &mut Vec<u8>) {
    // serde_json's escaping: valid JSON for any string.
    out.extend_from_slice(serde_json::to_string(s).unwrap_or_default().as_bytes());
}

/// One value as JSON, a nested map's keys as numbers.
pub(crate) fn write_value(v: &Value, out: &mut Vec<u8>) {
    write_value_named(v, &[], out)
}

/// One value as JSON; the key `k` of a nested map is written as the name of field `k` of
/// `names` (the field's [`FieldDef::keys`]) when there is one, else as its number.
pub(crate) fn write_value_named(v: &Value, names: &[FieldDef], out: &mut Vec<u8>) {
    match v {
        Value::Absent | Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::I64(n) | Value::Time(n) | Value::Dur(n) => {
            out.extend_from_slice(n.to_string().as_bytes())
        }
        Value::U64(n) => out.extend_from_slice(n.to_string().as_bytes()),
        Value::F64(x) if x.is_finite() => {
            out.extend_from_slice(gvnix_core::float_text(*x).as_bytes())
        }
        Value::F64(_) => out.extend_from_slice(b"null"),
        Value::Str(s) => write_str(s, out),
        Value::Bytes(b) => match std::str::from_utf8(b) {
            Ok(s) => write_str(s, out),
            Err(_) => {
                let mut s = String::new();
                b64::encode(b, &mut s);
                out.extend_from_slice(b"{\"$bytes\":\"");
                out.extend_from_slice(s.as_bytes());
                out.extend_from_slice(b"\"}");
            }
        },
        Value::List(l) => {
            out.push(b'[');
            for (i, x) in l.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_value_named(x, names, out);
            }
            out.push(b']');
        }
        Value::Map(m) => {
            out.push(b'{');
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                match names.get(*k as usize) {
                    Some(f) => write_str(&f.path, out),
                    None => write_str(&k.to_string(), out),
                }
                out.push(b':');
                write_value_named(x, names, out);
            }
            out.push(b'}');
        }
    }
}

pub struct JsonlDecoder {
    length_prefixed: bool,
    line: Vec<u8>,
    lineno: u64,
    /// A record was read.
    begun: bool,
    schema: Option<String>,
}

impl JsonlDecoder {
    pub fn new(length_prefixed: bool) -> JsonlDecoder {
        JsonlDecoder {
            length_prefixed,
            line: Vec::new(),
            lineno: 0,
            begun: false,
            schema: None,
        }
    }

    /// A line with the list of fields. Files put after each other may each have the same.
    fn on_top(&mut self, text: &[u8]) -> Result<(), String> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Line {
            #[serde(rename = "$gvnix_schema")]
            schema: serde_json::Value,
        }
        if text.len() > MAX_ON_TOP {
            return Err(format!("{ON_TOP} is longer than {MAX_ON_TOP} bytes"));
        }
        let l: Line = serde_json::from_slice(text).map_err(|e| format!("{ON_TOP}: {e}"))?;
        let new = l.schema.to_string();
        match &self.schema {
            Some(s) if *s == new => {}
            Some(_) => return Err(format!("another {ON_TOP} than the one before")),
            None if self.begun => return Err(format!("{ON_TOP} after records without one")),
            None => self.schema = Some(new),
        }
        Ok(())
    }
}

fn is_on_top(text: &[u8]) -> bool {
    text.strip_prefix(b"{").is_some_and(|t| {
        t.trim_ascii_start()
            .strip_prefix(b"\"$gvnix_schema\"")
            .is_some()
    })
}

impl Decoder for JsonlDecoder {
    fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    fn next(&mut self, r: &mut dyn BufRead) -> Result<Option<Record>, crate::DecodeError> {
        loop {
            self.line.clear();
            let n = r
                .read_until(b'\n', &mut self.line)
                .map_err(|e| crate::DecodeError(e.to_string()))?;
            if n == 0 {
                return Ok(None);
            }
            self.lineno += 1;
            let text = self.line.strip_suffix(b"\n").unwrap_or(&self.line);
            let text = text.strip_suffix(b"\r").unwrap_or(text);
            if text.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            if !self.length_prefixed && is_on_top(text) {
                let text = text.to_vec();
                if let Err(e) = self.on_top(&text) {
                    return err(format!("line {}: {e}", self.lineno));
                }
                continue;
            }
            self.begun = true;
            let mut rec = match parse_object(text) {
                Ok(r) => r,
                // serde's position is inside this one line: only its column means anything
                Err(e) => {
                    let e = match e.rsplit_once(" at line 1 column ") {
                        Some((m, col)) => format!("{m} at column {col}"),
                        None => e,
                    };
                    return err(format!("line {}: {e}", self.lineno));
                }
            };
            if self.length_prefixed {
                let want = match rec.first() {
                    Some((k, Value::U64(l))) if k == "l" => *l,
                    Some((k, Value::I64(l))) if k == "l" && *l >= 0 => *l as u64,
                    _ => {
                        return err(format!(
                            "line {}: an ljsonl record starts with \"l\"",
                            self.lineno
                        ));
                    }
                };
                if want != n as u64 {
                    return err(format!(
                        "line {}: \"l\" is {want}, the line is {n} bytes",
                        self.lineno
                    ));
                }
                rec.remove(0);
            }
            return Ok(Some(rec));
        }
    }
}

/// One JSON object → its members in order. Nested objects become their JSON text (a `Str`)
/// unless they are `{"$bytes": "<base64>"}`; arrays become lists.
pub(crate) fn parse_object(text: &[u8]) -> Result<Record, String> {
    let mut de = serde_json::Deserializer::from_slice(text);
    let rec = de.deserialize_map(RecVisitor).map_err(|e| e.to_string())?;
    de.end().map_err(|e| e.to_string())?;
    Ok(rec)
}

struct RecVisitor;

impl<'de> Visitor<'de> for RecVisitor {
    type Value = Record;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON object")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Record, A::Error> {
        let mut rec = Vec::new();
        while let Some(k) = m.next_key::<String>()? {
            let JVal(v) = m.next_value()?;
            rec.push((k, v));
        }
        Ok(rec)
    }
}

struct JVal(Value);

impl<'de> de::Deserialize<'de> for JVal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<JVal, D::Error> {
        d.deserialize_any(ValVisitor)
    }
}

struct ValVisitor;

impl<'de> Visitor<'de> for ValVisitor {
    type Value = JVal;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_unit<E>(self) -> Result<JVal, E> {
        Ok(JVal(Value::Null))
    }
    fn visit_bool<E>(self, b: bool) -> Result<JVal, E> {
        Ok(JVal(Value::Bool(b)))
    }
    fn visit_i64<E>(self, n: i64) -> Result<JVal, E> {
        Ok(JVal(Value::I64(n)))
    }
    fn visit_u64<E>(self, n: u64) -> Result<JVal, E> {
        Ok(JVal(match i64::try_from(n) {
            Ok(i) => Value::I64(i),
            Err(_) => Value::U64(n),
        }))
    }
    fn visit_f64<E>(self, x: f64) -> Result<JVal, E> {
        Ok(JVal(Value::F64(x)))
    }
    fn visit_str<E>(self, s: &str) -> Result<JVal, E> {
        Ok(JVal(Value::Str(s.into())))
    }
    fn visit_string<E>(self, s: String) -> Result<JVal, E> {
        Ok(JVal(Value::Str(s.into())))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<JVal, A::Error> {
        let mut l = Vec::new();
        while let Some(JVal(v)) = s.next_element()? {
            l.push(v);
        }
        Ok(JVal(Value::List(l)))
    }
    fn visit_map<A: MapAccess<'de>>(self, m: A) -> Result<JVal, A::Error> {
        let rec = RecVisitor.visit_map(m)?;
        if let [(k, Value::Str(s))] = rec.as_slice()
            && k == "$bytes"
        {
            return match b64::decode(s) {
                Some(b) => Ok(JVal(Value::Bytes(b.into()))),
                None => Err(de::Error::custom("\"$bytes\" is not base64")),
            };
        }
        let mut out = Vec::new();
        out.push(b'{');
        for (i, (k, v)) in rec.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            write_str(k, &mut out);
            out.push(b':');
            write_value(v, &mut out);
        }
        out.push(b'}');
        Ok(JVal(Value::Str(
            String::from_utf8(out).unwrap_or_default().into(),
        )))
    }
}
