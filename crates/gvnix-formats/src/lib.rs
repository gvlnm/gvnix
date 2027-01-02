//! Encoders and decoders behind `--emit` and `--in` (02 §13, C4.4).
//!
//! An [`Encoder`] turns rows of one schema into bytes; a [`Decoder`] turns bytes back into
//! records (named values), which [`fit`] places into a schema's fields with that schema's
//! types. `text` is not here: it is each applet's own `TextFormatter` (the `gnu` template).
//!
//! Value mapping (all formats): a field that is not present in the schema is not written;
//! `Absent` is omitted (JSON, msgpack) or empty (CSV/TSV); `Null` is `null` (empty in
//! CSV/TSV); `Time`/`Dur` are integer nanoseconds, as in text (msgpack writes `Time` as its
//! timestamp extension); `Bytes` that are not UTF-8 are `{"$bytes":"<base64>"}` in JSON and
//! `bin` in msgpack; a non-finite `F64` is `null` in JSON.

mod b64;
mod bson;
mod cbor;
mod csv;
mod json;
pub mod msgpack;
mod template;

use gvnix_core::{LogicalType, Schema, Value};
use std::io::BufRead;

pub use bson::{BsonDecoder, BsonEncoder};
pub use cbor::{CborDecoder, CborEncoder};
pub use csv::{CsvDecoder, CsvEncoder};
pub use json::{JsonlDecoder, JsonlEncoder};
pub use msgpack::{MsgpackDecoder, MsgpackEncoder};
pub use template::{TemplateEncoder, template_fields};

/// Rows of one schema → bytes. Rows of another schema (side rows, 04 §2: `ls`'s directory
/// groups) carry no data and are skipped.
pub trait Encoder: Send {
    /// Written once, before the first row (CSV's header line).
    fn header(&mut self, _out: &mut Vec<u8>) {}
    fn row(&mut self, schema: &Schema, row: &[Value], out: &mut Vec<u8>);
}

/// A decoded record: field names with values, in the order the data gave them.
pub type Record = Vec<(String, Value)>;

/// Bytes → records.
pub trait Decoder: Send {
    /// The next record, or `None` at the end of the input.
    fn next(&mut self, r: &mut dyn BufRead) -> Result<Option<Record>, DecodeError>;

    /// The list of fields that the input itself began with ([`json::ON_TOP`]), as JSON text.
    /// It is known once `next` was called.
    fn schema(&self) -> Option<&str> {
        None
    }
}

/// Why a record could not be decoded or fitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError(pub String);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

fn err<T>(m: impl Into<String>) -> Result<T, DecodeError> {
    Err(DecodeError(m.into()))
}

/// Deepest nesting a binary decoder accepts: hostile input cannot overflow the stack.
pub(crate) const MAX_DEPTH: usize = 128;

/// Exactly `n` bytes. Memory grows with the bytes actually read, never with a length the
/// input merely declares (a 5-byte record cannot ask for 4 GiB).
pub(crate) fn take_exact(r: &mut dyn BufRead, n: usize, fmt: &str) -> Result<Vec<u8>, DecodeError> {
    use std::io::Read;
    let mut b = Vec::with_capacity(n.min(64 << 10));
    r.take(n as u64)
        .read_to_end(&mut b)
        .map_err(|e| DecodeError(format!("{fmt}: {e}")))?;
    if b.len() != n {
        return err(format!("{fmt}: truncated record"));
    }
    Ok(b)
}

/// The names `--emit` accepts. `text` is the applet's own rendering.
pub const ENCODERS: &[&str] = &[
    "text",
    "jsonl",
    "jsonl+schema",
    "ljsonl",
    "csv",
    "tsv",
    "msgpack",
    "cbor",
    "bson",
];
/// The names `--in` accepts.
pub const DECODERS: &[&str] = &["jsonl", "ljsonl", "csv", "tsv", "msgpack", "cbor", "bson"];

/// The encoder for `--emit NAME` over rows of `schema`. `Ok(None)` for `text`.
/// `fmt:TEMPLATE` is an inline template (02 §13.1).
pub fn encoder(name: &str, schema: &Schema) -> Result<Option<Box<dyn Encoder>>, String> {
    if let Some(t) = name.strip_prefix("fmt:") {
        return TemplateEncoder::new(t, schema)
            .map(|e| Some(Box::new(e) as Box<dyn Encoder>))
            .map_err(|m| format!("fmt: {m}"));
    }
    Ok(Some(match name {
        "text" => return Ok(None),
        "jsonl" => Box::new(JsonlEncoder::new(schema, false)),
        "jsonl+schema" => Box::new(JsonlEncoder::new(schema, false).with_schema(schema)),
        "ljsonl" => Box::new(JsonlEncoder::new(schema, true)),
        "csv" => Box::new(CsvEncoder::new(schema, b',')),
        "tsv" => Box::new(CsvEncoder::new(schema, b'\t')),
        "msgpack" => Box::new(MsgpackEncoder::new(schema)),
        "cbor" => Box::new(CborEncoder::new(schema)),
        "bson" => Box::new(BsonEncoder::new(schema)),
        other => {
            return Err(format!(
                "unknown format '{other}' (formats: {}, fmt:TEMPLATE)",
                ENCODERS.join(", ")
            ));
        }
    }))
}

/// The decoder for `--in NAME`.
pub fn decoder(name: &str) -> Result<Box<dyn Decoder>, String> {
    Ok(match name {
        "jsonl" => Box::new(JsonlDecoder::new(false)),
        "ljsonl" => Box::new(JsonlDecoder::new(true)),
        "csv" => Box::new(CsvDecoder::new(b',')),
        "tsv" => Box::new(CsvDecoder::new(b'\t')),
        "msgpack" => Box::new(MsgpackDecoder),
        "cbor" => Box::new(CborDecoder),
        "bson" => Box::new(BsonDecoder),
        other => {
            return Err(format!(
                "unknown input format '{other}' (formats: {})",
                DECODERS.join(", ")
            ));
        }
    })
}

/// The present fields of `schema`: `(field id, name)` in schema order.
pub(crate) fn present(schema: &Schema) -> Vec<(usize, String)> {
    schema
        .fields
        .iter()
        .enumerate()
        .filter(|(i, _)| schema.present.get(*i).copied().unwrap_or(false))
        .map(|(i, f)| (i, f.path.to_string()))
        .collect()
}

/// Places a record into `schema`'s fields, converting each value to the field's type.
/// Fields the record lacks are `Absent`; names the schema does not have are an error.
pub fn fit(schema: &Schema, rec: Record) -> Result<Vec<Value>, DecodeError> {
    let mut row = vec![Value::Absent; schema.fields.len()];
    for (name, v) in rec {
        let Some(id) = schema.field_id(&name) else {
            return err(format!("unknown field '{name}'"));
        };
        let f = &schema.fields[id as usize];
        row[id as usize] =
            coerce(f.ty, v).map_err(|m| DecodeError(format!("field '{name}': {m}")))?;
    }
    Ok(row)
}

/// `v` as a value of the type `ty`; an error when it is none.
pub fn coerce(ty: LogicalType, v: Value) -> Result<Value, String> {
    use LogicalType as T;
    if matches!(v, Value::Null | Value::Absent) {
        return Ok(v);
    }
    let text = |v: &Value| -> Option<String> {
        match v {
            Value::Str(s) => Some(s.to_string()),
            _ => None,
        }
    };
    let bad = |v: &Value| Err(format!("{} does not fit {ty:?}", kind(v)));
    Ok(match ty {
        T::Bool => match &v {
            Value::Bool(_) => v,
            _ => match text(&v).as_deref() {
                Some("true") => Value::Bool(true),
                Some("false") => Value::Bool(false),
                _ => return bad(&v),
            },
        },
        T::I64 | T::Time | T::Dur | T::Mode | T::U64 => {
            let n: Option<i128> = match &v {
                Value::I64(n) | Value::Time(n) | Value::Dur(n) => Some(i128::from(*n)),
                Value::U64(n) => Some(i128::from(*n)),
                Value::F64(x) if x.fract() == 0.0 && x.is_finite() => Some(*x as i128),
                Value::Str(s) => s.trim().parse::<i128>().ok(),
                _ => None,
            };
            let Some(n) = n else { return bad(&v) };
            let i = || i64::try_from(n).map_err(|_| format!("{n} is out of range for {ty:?}"));
            match ty {
                T::U64 | T::Mode => Value::U64(
                    u64::try_from(n).map_err(|_| format!("{n} is out of range for {ty:?}"))?,
                ),
                T::Time => Value::Time(i()?),
                T::Dur => Value::Dur(i()?),
                _ => Value::I64(i()?),
            }
        }
        T::F64 => match &v {
            Value::F64(_) => v,
            Value::I64(n) => Value::F64(*n as f64),
            Value::U64(n) => Value::F64(*n as f64),
            Value::Str(s) => match s.trim().parse::<f64>() {
                Ok(x) => Value::F64(x),
                Err(_) => return bad(&v),
            },
            _ => return bad(&v),
        },
        T::Str | T::StrOrBytes | T::Path | T::Bytes => match v {
            Value::Str(_) | Value::Bytes(_) => v,
            Value::Bool(_) | Value::I64(_) | Value::U64(_) | Value::F64(_) => {
                let mut b = Vec::new();
                scalar_text(&v, &mut b);
                Value::Str(String::from_utf8(b).unwrap_or_default().into())
            }
            _ => return bad(&v),
        },
        T::List => match v {
            Value::List(_) => v,
            _ => return bad(&v),
        },
        T::Map => v,
    })
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Absent => "absent",
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::I64(_) | Value::U64(_) => "an integer",
        Value::F64(_) => "a number",
        Value::Str(_) => "a string",
        Value::Bytes(_) => "bytes",
        Value::Time(_) => "a time",
        Value::Dur(_) => "a duration",
        Value::List(_) => "a list",
        Value::Map(_) => "a map",
    }
}

/// Text of a scalar (CSV/TSV cells; numbers as in text mode).
pub(crate) fn scalar_text(v: &Value, out: &mut Vec<u8>) {
    scalar_text_named(v, &[], out)
}

/// The names a nested map's keys have in field `id` of `schema`: its [`FieldDef::keys`]
/// (api-0.60), none when it has no such list.
///
/// [`FieldDef::keys`]: gvnix_core::FieldDef::keys
pub(crate) fn key_names(schema: &Schema, id: usize) -> &[gvnix_core::FieldDef] {
    schema
        .fields
        .get(id)
        .and_then(|f| f.keys.as_deref())
        .unwrap_or(&[])
}

/// The same; a nested value is JSON text, its maps' keys named by `names` (the field's
/// [`FieldDef::keys`](gvnix_core::FieldDef::keys)).
pub(crate) fn scalar_text_named(v: &Value, names: &[gvnix_core::FieldDef], out: &mut Vec<u8>) {
    match v {
        Value::Absent | Value::Null => {}
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::I64(n) | Value::Time(n) | Value::Dur(n) => {
            out.extend_from_slice(n.to_string().as_bytes())
        }
        Value::U64(n) => out.extend_from_slice(n.to_string().as_bytes()),
        Value::F64(x) => out.extend_from_slice(gvnix_core::float_text(*x).as_bytes()),
        Value::Str(s) => out.extend_from_slice(s.as_bytes()),
        Value::Bytes(b) => out.extend_from_slice(b),
        Value::List(_) | Value::Map(_) => json::write_value_named(v, names, out),
    }
}

#[cfg(test)]
mod tests;
