//! `msgpack`: a stream of maps, one per row (field name → value). `Time` is the timestamp
//! extension (type -1, 96-bit form), non-UTF-8 `Bytes` are `bin`, `Dur` an integer of
//! nanoseconds. Self-delimiting, so no framing is added.

use crate::{Decoder, Encoder, Record, err, json, present};
use gvnix_core::{Schema, Value};
use std::io::BufRead;

pub struct MsgpackEncoder {
    id: gvnix_core::SchemaId,
    fields: Vec<(usize, String)>,
}

impl MsgpackEncoder {
    pub fn new(schema: &Schema) -> MsgpackEncoder {
        MsgpackEncoder {
            id: schema.id.clone(),
            fields: present(schema),
        }
    }
}

impl Encoder for MsgpackEncoder {
    fn row(&mut self, schema: &Schema, row: &[Value], out: &mut Vec<u8>) {
        if schema.id != self.id {
            return;
        }
        let vals: Vec<(&str, &Value)> = self
            .fields
            .iter()
            .map(|(id, n)| (n.as_str(), row.get(*id).unwrap_or(&Value::Absent)))
            .filter(|(_, v)| !matches!(v, Value::Absent))
            .collect();
        map_len(vals.len(), out);
        for (n, v) in vals {
            str_(n, out);
            value(v, out);
        }
    }
}

/// The head of a map of `n` pairs; the pairs follow.
pub fn map_len(n: usize, out: &mut Vec<u8>) {
    if n < 16 {
        out.push(0x80 | n as u8);
    } else if let Ok(n) = u16::try_from(n) {
        out.push(0xde);
        out.extend_from_slice(&n.to_be_bytes());
    } else {
        out.push(0xdf);
        out.extend_from_slice(&(n as u32).to_be_bytes());
    }
}

/// The head of a list of `n` values; the values follow.
pub fn list_len(n: usize, out: &mut Vec<u8>) {
    if n < 16 {
        out.push(0x90 | n as u8);
    } else if let Ok(x) = u16::try_from(n) {
        out.push(0xdc);
        out.extend_from_slice(&x.to_be_bytes());
    } else {
        out.push(0xdd);
        out.extend_from_slice(&(n as u32).to_be_bytes());
    }
}

pub fn str_(s: &str, out: &mut Vec<u8>) {
    let n = s.len();
    if n < 32 {
        out.push(0xa0 | n as u8);
    } else if let Ok(n) = u8::try_from(n) {
        out.extend_from_slice(&[0xd9, n]);
    } else if let Ok(n) = u16::try_from(n) {
        out.push(0xda);
        out.extend_from_slice(&n.to_be_bytes());
    } else {
        out.push(0xdb);
        out.extend_from_slice(&(n as u32).to_be_bytes());
    }
    out.extend_from_slice(s.as_bytes());
}

fn int(n: i64, out: &mut Vec<u8>) {
    if (0..128).contains(&n) {
        out.push(n as u8);
    } else if (-32..0).contains(&n) {
        out.push(n as i8 as u8);
    } else if n >= 0 {
        uint(n as u64, out);
    } else if let Ok(x) = i8::try_from(n) {
        out.extend_from_slice(&[0xd0, x as u8]);
    } else if let Ok(x) = i16::try_from(n) {
        out.push(0xd1);
        out.extend_from_slice(&x.to_be_bytes());
    } else if let Ok(x) = i32::try_from(n) {
        out.push(0xd2);
        out.extend_from_slice(&x.to_be_bytes());
    } else {
        out.push(0xd3);
        out.extend_from_slice(&n.to_be_bytes());
    }
}

fn uint(n: u64, out: &mut Vec<u8>) {
    if n < 128 {
        out.push(n as u8);
    } else if let Ok(x) = u8::try_from(n) {
        out.extend_from_slice(&[0xcc, x]);
    } else if let Ok(x) = u16::try_from(n) {
        out.push(0xcd);
        out.extend_from_slice(&x.to_be_bytes());
    } else if let Ok(x) = u32::try_from(n) {
        out.push(0xce);
        out.extend_from_slice(&x.to_be_bytes());
    } else {
        out.push(0xcf);
        out.extend_from_slice(&n.to_be_bytes());
    }
}

pub fn value(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Absent | Value::Null => out.push(0xc0),
        Value::Bool(b) => out.push(if *b { 0xc3 } else { 0xc2 }),
        Value::I64(n) | Value::Dur(n) => int(*n, out),
        Value::U64(n) => uint(*n, out),
        Value::F64(x) => {
            out.push(0xcb);
            out.extend_from_slice(&x.to_bits().to_be_bytes());
        }
        Value::Str(s) => str_(s, out),
        Value::Bytes(b) => match std::str::from_utf8(b) {
            Ok(s) => str_(s, out),
            Err(_) => {
                let n = b.len();
                if let Ok(x) = u8::try_from(n) {
                    out.extend_from_slice(&[0xc4, x]);
                } else if let Ok(x) = u16::try_from(n) {
                    out.push(0xc5);
                    out.extend_from_slice(&x.to_be_bytes());
                } else {
                    out.push(0xc6);
                    out.extend_from_slice(&(n as u32).to_be_bytes());
                }
                out.extend_from_slice(b);
            }
        },
        Value::Time(ns) => {
            // timestamp 96: ext8, length 12, type -1, nanoseconds u32, seconds i64
            let (s, n) = (ns.div_euclid(1_000_000_000), ns.rem_euclid(1_000_000_000));
            out.extend_from_slice(&[0xc7, 12, 0xff]);
            out.extend_from_slice(&(n as u32).to_be_bytes());
            out.extend_from_slice(&s.to_be_bytes());
        }
        Value::List(l) => {
            list_len(l.len(), out);
            for x in l {
                value(x, out);
            }
        }
        Value::Map(m) => {
            map_len(m.len(), out);
            for (k, x) in m {
                uint(u64::from(*k), out);
                value(x, out);
            }
        }
    }
}

pub struct MsgpackDecoder;

/// What to do at a clean end of input: only before a record starts.
fn byte(r: &mut dyn BufRead) -> Result<Option<u8>, crate::DecodeError> {
    let mut b = [0u8; 1];
    match r.read(&mut b) {
        Ok(0) => Ok(None),
        Ok(_) => Ok(Some(b[0])),
        Err(e) => err(e.to_string()),
    }
}

fn take(r: &mut dyn BufRead, n: usize) -> Result<Vec<u8>, crate::DecodeError> {
    crate::take_exact(r, n, "msgpack")
}

fn be(r: &mut dyn BufRead, n: usize) -> Result<u64, crate::DecodeError> {
    Ok(take(r, n)?
        .iter()
        .fold(0u64, |a, &b| (a << 8) | u64::from(b)))
}

fn read_value(r: &mut dyn BufRead, first: u8, depth: usize) -> Result<Value, crate::DecodeError> {
    if depth > crate::MAX_DEPTH {
        return err(format!(
            "msgpack: nested more than {} deep",
            crate::MAX_DEPTH
        ));
    }
    let s = |b: Vec<u8>| match String::from_utf8(b) {
        Ok(s) => Value::Str(s.into()),
        Err(e) => Value::Bytes(e.into_bytes().into()),
    };
    let next = |r: &mut dyn BufRead| match byte(r)? {
        Some(b) => read_value(r, b, depth + 1),
        None => err("msgpack: truncated record"),
    };
    Ok(match first {
        0x00..=0x7f => Value::I64(i64::from(first)),
        0xe0..=0xff => Value::I64(i64::from(first as i8)),
        0xc0 => Value::Null,
        0xc2 => Value::Bool(false),
        0xc3 => Value::Bool(true),
        0xcc => Value::I64(be(r, 1)? as i64),
        0xcd => Value::I64(be(r, 2)? as i64),
        0xce => Value::I64(be(r, 4)? as i64),
        0xcf => {
            let n = be(r, 8)?;
            i64::try_from(n).map_or(Value::U64(n), Value::I64)
        }
        0xd0 => Value::I64(i64::from(be(r, 1)? as u8 as i8)),
        0xd1 => Value::I64(i64::from(be(r, 2)? as u16 as i16)),
        0xd2 => Value::I64(i64::from(be(r, 4)? as u32 as i32)),
        0xd3 => Value::I64(be(r, 8)? as i64),
        0xca => Value::F64(f64::from(f32::from_bits(be(r, 4)? as u32))),
        0xcb => Value::F64(f64::from_bits(be(r, 8)?)),
        0xa0..=0xbf => s(take(r, usize::from(first & 0x1f))?),
        0xd9 => {
            let n = be(r, 1)? as usize;
            s(take(r, n)?)
        }
        0xda => {
            let n = be(r, 2)? as usize;
            s(take(r, n)?)
        }
        0xdb => {
            let n = be(r, 4)? as usize;
            s(take(r, n)?)
        }
        0xc4..=0xc6 => {
            let n = be(r, [1, 2, 4][usize::from(first - 0xc4)])? as usize;
            Value::Bytes(take(r, n)?.into())
        }
        0x90..=0x9f | 0xdc | 0xdd => {
            let n = match first {
                0xdc => be(r, 2)? as usize,
                0xdd => be(r, 4)? as usize,
                _ => usize::from(first & 0x0f),
            };
            let mut l = Vec::with_capacity(n.min(1024));
            for _ in 0..n {
                l.push(next(r)?);
            }
            Value::List(l)
        }
        0x80..=0x8f | 0xde | 0xdf => {
            // A nested map: its JSON text, as the JSON decoder does.
            let rec = read_map(r, first, depth + 1)?;
            let mut out = vec![b'{'];
            for (i, (k, v)) in rec.iter().enumerate() {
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
        0xd4..=0xd8 | 0xc7..=0xc9 => {
            let (n, ty) = match first {
                0xd4..=0xd8 => (1usize << (first - 0xd4), be(r, 1)? as u8 as i8),
                _ => {
                    let n = be(r, [1, 2, 4][usize::from(first - 0xc7)])? as usize;
                    (n, be(r, 1)? as u8 as i8)
                }
            };
            let data = take(r, n)?;
            if ty != -1 {
                return err(format!("msgpack: extension type {ty} is not supported"));
            }
            let num = |b: &[u8]| b.iter().fold(0u64, |a, &x| (a << 8) | u64::from(x));
            let ns = match n {
                4 => i128::from(num(&data)) * 1_000_000_000,
                8 => {
                    let v = num(&data);
                    i128::from(v & 0x3_ffff_ffff) * 1_000_000_000 + i128::from(v >> 34)
                }
                12 => {
                    let nsec = i128::from(num(&data[..4]));
                    let sec = i128::from(num(&data[4..]) as i64);
                    sec * 1_000_000_000 + nsec
                }
                _ => return err("msgpack: bad timestamp length"),
            };
            Value::Time(
                i64::try_from(ns)
                    .map_err(|_| crate::DecodeError("msgpack: timestamp out of range".into()))?,
            )
        }
        other => return err(format!("msgpack: unknown type byte 0x{other:02x}")),
    })
}

fn read_map(r: &mut dyn BufRead, first: u8, depth: usize) -> Result<Record, crate::DecodeError> {
    let n = match first {
        0x80..=0x8f => usize::from(first & 0x0f),
        0xde => be(r, 2)? as usize,
        0xdf => be(r, 4)? as usize,
        _ => return err("msgpack: a record is a map"),
    };
    let mut rec = Vec::with_capacity(n.min(1024));
    for _ in 0..n {
        let Some(kb) = byte(r)? else {
            return err("msgpack: truncated record");
        };
        let k = match read_value(r, kb, depth + 1)? {
            Value::Str(s) => s.to_string(),
            Value::I64(i) => i.to_string(),
            _ => return err("msgpack: map keys are strings"),
        };
        let Some(vb) = byte(r)? else {
            return err("msgpack: truncated record");
        };
        rec.push((k, read_value(r, vb, depth + 1)?));
    }
    Ok(rec)
}

impl Decoder for MsgpackDecoder {
    fn next(&mut self, r: &mut dyn BufRead) -> Result<Option<Record>, crate::DecodeError> {
        match byte(r)? {
            None => Ok(None),
            Some(b) => read_map(r, b, 0).map(Some),
        }
    }
}
