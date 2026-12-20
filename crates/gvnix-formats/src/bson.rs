//! `bson`: concatenated BSON documents (as `mongodump` writes them), one per row.
//! Self-delimiting (each document starts with its length).
//!
//! Decoding: double, string, embedded document (its JSON text, as in the other decoders),
//! array (a list), binary (bytes), ObjectId (24 hex digits), bool, UTC datetime (a `Time`,
//! milliseconds), null and undefined (null), regex (`/pattern/flags` text), int32, timestamp
//! (an unsigned integer), int64. Decimal128, JavaScript code and the min/max keys are refused.
//! A document may be at most 64 MiB.
//!
//! Encoding: `I64`/`Dur` int64, `U64` int64 when it fits (else its decimal text), `F64` double,
//! `Str` string, `Bytes` binary (subtype 0), `Time` UTC datetime (milliseconds: finer
//! precision is lost), `List` an array, `Null` null.

use crate::{Decoder, Encoder, Record, err, json, present, take_exact};
use gvnix_core::{Schema, Value};
use std::io::BufRead;

/// Largest document accepted (MongoDB's own limit is 16 MiB).
const MAX_DOC: usize = 64 << 20;

pub struct BsonEncoder {
    id: gvnix_core::SchemaId,
    fields: Vec<(usize, String)>,
}

impl BsonEncoder {
    pub fn new(schema: &Schema) -> BsonEncoder {
        BsonEncoder {
            id: schema.id.clone(),
            fields: present(schema),
        }
    }
}

fn cstring(s: &str, out: &mut Vec<u8>) {
    // a NUL cannot be in a BSON name: cut there
    out.extend(s.bytes().take_while(|&b| b != 0));
    out.push(0);
}

fn element(name: &str, v: &Value, out: &mut Vec<u8>) {
    let put = |ty: u8, out: &mut Vec<u8>| {
        out.push(ty);
        cstring(name, out);
    };
    match v {
        Value::Absent => {}
        Value::Null => put(0x0a, out),
        Value::Bool(b) => {
            put(0x08, out);
            out.push(u8::from(*b));
        }
        Value::I64(n) | Value::Dur(n) => {
            put(0x12, out);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::U64(n) => match i64::try_from(*n) {
            Ok(i) => {
                put(0x12, out);
                out.extend_from_slice(&i.to_le_bytes());
            }
            // BSON has no unsigned 64-bit integer: the decimal text, exact
            Err(_) => element(name, &Value::Str(n.to_string().into()), out),
        },
        Value::F64(x) => {
            put(0x01, out);
            out.extend_from_slice(&x.to_le_bytes());
        }
        Value::Str(s) => {
            put(0x02, out);
            out.extend_from_slice(&((s.len() + 1) as i32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
            out.push(0);
        }
        Value::Bytes(b) => {
            put(0x05, out);
            out.extend_from_slice(&(b.len() as i32).to_le_bytes());
            out.push(0);
            out.extend_from_slice(b);
        }
        Value::Time(ns) => {
            put(0x09, out);
            out.extend_from_slice(&ns.div_euclid(1_000_000).to_le_bytes());
        }
        Value::List(l) => {
            put(0x04, out);
            let items: Vec<(String, &Value)> = l
                .iter()
                .enumerate()
                .map(|(i, x)| (i.to_string(), x))
                .collect();
            document(items.iter().map(|(k, x)| (k.as_str(), *x)), out);
        }
        Value::Map(m) => {
            put(0x03, out);
            let items: Vec<(String, &Value)> = m.iter().map(|(k, x)| (k.to_string(), x)).collect();
            document(items.iter().map(|(k, x)| (k.as_str(), *x)), out);
        }
    }
}

fn document<'a>(items: impl Iterator<Item = (&'a str, &'a Value)>, out: &mut Vec<u8>) {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    for (k, v) in items {
        element(k, v, out);
    }
    out.push(0);
    let len = (out.len() - start) as i32;
    out[start..start + 4].copy_from_slice(&len.to_le_bytes());
}

impl Encoder for BsonEncoder {
    fn row(&mut self, schema: &Schema, row: &[Value], out: &mut Vec<u8>) {
        if schema.id != self.id {
            return;
        }
        let items = self
            .fields
            .iter()
            .map(|(id, n)| (n.as_str(), row.get(*id).unwrap_or(&Value::Absent)));
        document(items, out);
    }
}

pub struct BsonDecoder;

struct Doc<'a> {
    b: &'a [u8],
}

fn bad() -> crate::DecodeError {
    crate::DecodeError("bson: malformed document".into())
}

impl<'a> Doc<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], crate::DecodeError> {
        if self.b.len() < n {
            return Err(bad());
        }
        let (h, t) = self.b.split_at(n);
        self.b = t;
        Ok(h)
    }
    fn i32(&mut self) -> Result<i32, crate::DecodeError> {
        let mut a = [0; 4];
        a.copy_from_slice(self.take(4)?);
        Ok(i32::from_le_bytes(a))
    }
    fn i64(&mut self) -> Result<i64, crate::DecodeError> {
        let mut a = [0; 8];
        a.copy_from_slice(self.take(8)?);
        Ok(i64::from_le_bytes(a))
    }
    fn cstring(&mut self) -> Result<String, crate::DecodeError> {
        let n = self.b.iter().position(|&c| c == 0).ok_or_else(bad)?;
        let s = std::str::from_utf8(&self.b[..n])
            .map_err(|_| crate::DecodeError("bson: a name is not UTF-8".into()))?
            .to_string();
        self.b = &self.b[n + 1..];
        Ok(s)
    }
    /// An embedded document or array: its elements.
    fn sub(&mut self, depth: usize) -> Result<Record, crate::DecodeError> {
        let len = self.i32()?;
        let len = usize::try_from(len).map_err(|_| bad())?;
        if len < 5 {
            return Err(bad());
        }
        let body = self.take(len - 4)?;
        elements(body, depth + 1)
    }
}

/// The elements of a document body (after its length, including the final NUL).
fn elements(body: &[u8], depth: usize) -> Result<Record, crate::DecodeError> {
    if depth > crate::MAX_DEPTH {
        return err(format!("bson: nested more than {} deep", crate::MAX_DEPTH));
    }
    let Some((&0, body)) = body.split_last() else {
        return Err(bad());
    };
    let mut d = Doc { b: body };
    let mut rec = Vec::new();
    while !d.b.is_empty() {
        let ty = d.take(1)?[0];
        let name = d.cstring()?;
        let v = match ty {
            0x01 => {
                let mut a = [0; 8];
                a.copy_from_slice(d.take(8)?);
                Value::F64(f64::from_le_bytes(a))
            }
            0x02 => {
                let n = usize::try_from(d.i32()?).map_err(|_| bad())?;
                let s = d.take(n)?;
                let Some((&0, s)) = s.split_last() else {
                    return Err(bad());
                };
                match std::str::from_utf8(s) {
                    Ok(s) => Value::Str(s.into()),
                    Err(_) => Value::Bytes(s.to_vec().into()),
                }
            }
            0x03 => {
                let sub = d.sub(depth)?;
                let mut out = vec![b'{'];
                for (i, (k, v)) in sub.iter().enumerate() {
                    if i > 0 {
                        out.push(b',');
                    }
                    json::write_value(&Value::Str(k.as_str().into()), &mut out);
                    out.push(b':');
                    json::write_value(v, &mut out);
                }
                out.push(b'}');
                Value::Str(String::from_utf8(out).unwrap_or_default().into())
            }
            0x04 => Value::List(d.sub(depth)?.into_iter().map(|(_, v)| v).collect()),
            0x05 => {
                let n = usize::try_from(d.i32()?).map_err(|_| bad())?;
                let sub = d.take(1)?[0];
                let mut b = d.take(n)?;
                // the old binary subtype 2 repeats the length inside
                if sub == 2 && b.len() >= 4 {
                    b = &b[4..];
                }
                Value::Bytes(b.to_vec().into())
            }
            0x06 | 0x0a => Value::Null,
            0x07 => Value::Str(
                d.take(12)?
                    .iter()
                    .map(|x| format!("{x:02x}"))
                    .collect::<String>()
                    .into(),
            ),
            0x08 => Value::Bool(d.take(1)?[0] != 0),
            0x09 => Value::Time(
                d.i64()?
                    .checked_mul(1_000_000)
                    .ok_or_else(|| crate::DecodeError("bson: datetime out of range".into()))?,
            ),
            0x0b => {
                let p = d.cstring()?;
                let f = d.cstring()?;
                Value::Str(format!("/{p}/{f}").into())
            }
            0x10 => Value::I64(i64::from(d.i32()?)),
            0x11 => Value::U64(d.i64()? as u64),
            0x12 => Value::I64(d.i64()?),
            0x13 => return err(format!("bson: field '{name}': decimal128 is not supported")),
            0x0d..=0x0f => {
                return err(format!(
                    "bson: field '{name}': JavaScript code is not supported"
                ));
            }
            other => {
                return err(format!(
                    "bson: field '{name}': type 0x{other:02x} is not supported"
                ));
            }
        };
        rec.push((name, v));
    }
    Ok(rec)
}

impl Decoder for BsonDecoder {
    fn next(&mut self, r: &mut dyn BufRead) -> Result<Option<Record>, crate::DecodeError> {
        let mut len = [0u8; 4];
        let mut got = 0;
        while got < 4 {
            match r.read(&mut len[got..]) {
                Ok(0) if got == 0 => return Ok(None),
                Ok(0) => return err("bson: truncated record"),
                Ok(n) => got += n,
                Err(e) => return err(format!("bson: {e}")),
            }
        }
        let n = i32::from_le_bytes(len);
        let n = usize::try_from(n).map_err(|_| bad())?;
        if n < 5 {
            return Err(bad());
        }
        if n > MAX_DOC {
            return err(format!("bson: a {n}-byte document is larger than 64 MiB"));
        }
        let body = take_exact(r, n - 4, "bson")?;
        elements(&body, 0).map(Some)
    }
}
