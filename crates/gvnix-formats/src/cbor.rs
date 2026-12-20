//! `cbor` (RFC 8949): a CBOR sequence (RFC 8742) of maps, one per row (field name → value).
//! Self-delimiting, so no framing is added.
//!
//! Decoding: integers, floats (half, single, double), text, byte strings (definite and
//! indefinite length), arrays (lists), `true`/`false`/`null`/`undefined` (null). A nested map
//! becomes its JSON text, as in the other decoders. Tag 1 (epoch seconds, integer or float)
//! is a `Time`; tag 0 (an RFC 3339 text) stays text; other tags are read through (their
//! content is the value). Integer map keys are written as text.
//!
//! Tag 1001 (RFC 9581 extended time: `{1: seconds, -3|-6|-9: fraction}`) is a `Time` too.
//!
//! Encoding: `Time` is tag 1 with integer seconds when whole, else tag 1001 with seconds and
//! nanoseconds (exact); `Dur` integer nanoseconds; `Bytes` a byte string; `F64` a double;
//! field-id maps (`Value::Map`) integer-keyed maps.

use crate::{Decoder, Encoder, Record, err, json, present, take_exact};
use gvnix_core::{Schema, Value};
use std::io::BufRead;

pub struct CborEncoder {
    id: gvnix_core::SchemaId,
    fields: Vec<(usize, String)>,
}

impl CborEncoder {
    pub fn new(schema: &Schema) -> CborEncoder {
        CborEncoder {
            id: schema.id.clone(),
            fields: present(schema),
        }
    }
}

fn head(major: u8, n: u64, out: &mut Vec<u8>) {
    let m = major << 5;
    if n < 24 {
        out.push(m | n as u8);
    } else if let Ok(n) = u8::try_from(n) {
        out.extend_from_slice(&[m | 24, n]);
    } else if let Ok(n) = u16::try_from(n) {
        out.push(m | 25);
        out.extend_from_slice(&n.to_be_bytes());
    } else if let Ok(n) = u32::try_from(n) {
        out.push(m | 26);
        out.extend_from_slice(&n.to_be_bytes());
    } else {
        out.push(m | 27);
        out.extend_from_slice(&n.to_be_bytes());
    }
}

fn int(n: i64, out: &mut Vec<u8>) {
    if n >= 0 {
        head(0, n as u64, out);
    } else {
        head(1, !(n as u64), out);
    }
}

fn text(s: &str, out: &mut Vec<u8>) {
    head(3, s.len() as u64, out);
    out.extend_from_slice(s.as_bytes());
}

fn double(x: f64, out: &mut Vec<u8>) {
    out.push(0xfb);
    out.extend_from_slice(&x.to_bits().to_be_bytes());
}

fn value(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Absent | Value::Null => out.push(0xf6),
        Value::Bool(b) => out.push(if *b { 0xf5 } else { 0xf4 }),
        Value::I64(n) | Value::Dur(n) => int(*n, out),
        Value::U64(n) => head(0, *n, out),
        Value::F64(x) => double(*x, out),
        Value::Str(s) => text(s, out),
        Value::Bytes(b) => {
            head(2, b.len() as u64, out);
            out.extend_from_slice(b);
        }
        Value::Time(ns) => {
            let (s, frac) = (ns.div_euclid(1_000_000_000), ns.rem_euclid(1_000_000_000));
            if frac == 0 {
                out.push(0xc1); // tag 1: epoch seconds
                int(s, out);
            } else {
                // tag 1001 (RFC 9581): {1: seconds, -9: nanoseconds}, exact
                head(6, 1001, out);
                head(5, 2, out);
                int(1, out);
                int(s, out);
                int(-9, out);
                int(frac, out);
            }
        }
        Value::List(l) => {
            head(4, l.len() as u64, out);
            for x in l {
                value(x, out);
            }
        }
        Value::Map(m) => {
            head(5, m.len() as u64, out);
            for (k, x) in m {
                head(0, u64::from(*k), out);
                value(x, out);
            }
        }
    }
}

impl Encoder for CborEncoder {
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
        head(5, vals.len() as u64, out);
        for (n, v) in vals {
            text(n, out);
            value(v, out);
        }
    }
}

pub struct CborDecoder;

/// An item, or the "break" stop code of an indefinite-length item.
enum Item {
    Value(Value),
    Break,
}

fn byte(r: &mut dyn BufRead) -> Result<Option<u8>, crate::DecodeError> {
    let mut b = [0u8; 1];
    match r.read(&mut b) {
        Ok(0) => Ok(None),
        Ok(_) => Ok(Some(b[0])),
        Err(e) => err(format!("cbor: {e}")),
    }
}

fn need(r: &mut dyn BufRead) -> Result<u8, crate::DecodeError> {
    byte(r)?.ok_or_else(|| crate::DecodeError("cbor: truncated record".into()))
}

fn be(r: &mut dyn BufRead, n: usize) -> Result<u64, crate::DecodeError> {
    Ok(take_exact(r, n, "cbor")?
        .iter()
        .fold(0u64, |a, &b| (a << 8) | u64::from(b)))
}

/// The argument of a head: `None` for indefinite length (info 31).
fn arg(r: &mut dyn BufRead, info: u8) -> Result<Option<u64>, crate::DecodeError> {
    Ok(Some(match info {
        0..=23 => u64::from(info),
        24 => be(r, 1)?,
        25 => be(r, 2)?,
        26 => be(r, 4)?,
        27 => be(r, 8)?,
        31 => return Ok(None),
        _ => return err(format!("cbor: reserved additional information {info}")),
    }))
}

fn half(bits: u16) -> f64 {
    let exp = (bits >> 10) & 0x1f;
    let mant = f64::from(bits & 0x3ff);
    let v = match exp {
        0 => mant * 2f64.powi(-24),
        31 if mant == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        e => (mant + 1024.0) * 2f64.powi(i32::from(e) - 25),
    };
    if bits & 0x8000 != 0 { -v } else { v }
}

fn string_bytes(
    r: &mut dyn BufRead,
    major: u8,
    len: Option<u64>,
) -> Result<Vec<u8>, crate::DecodeError> {
    match len {
        Some(n) => {
            let n = usize::try_from(n)
                .map_err(|_| crate::DecodeError("cbor: string too long".into()))?;
            take_exact(r, n, "cbor")
        }
        // indefinite: definite chunks of the same major type, then break
        None => {
            let mut all = Vec::new();
            loop {
                let b = need(r)?;
                if b == 0xff {
                    return Ok(all);
                }
                if b >> 5 != major {
                    return err("cbor: bad chunk in an indefinite-length string");
                }
                match arg(r, b & 0x1f)? {
                    Some(n) => {
                        let n = usize::try_from(n)
                            .map_err(|_| crate::DecodeError("cbor: string too long".into()))?;
                        all.extend(take_exact(r, n, "cbor")?);
                    }
                    None => return err("cbor: nested indefinite-length string"),
                }
            }
        }
    }
}

fn read_item(r: &mut dyn BufRead, first: u8, depth: usize) -> Result<Item, crate::DecodeError> {
    if depth > crate::MAX_DEPTH {
        return err(format!("cbor: nested more than {} deep", crate::MAX_DEPTH));
    }
    let (major, info) = (first >> 5, first & 0x1f);
    let next = |r: &mut dyn BufRead| -> Result<Item, crate::DecodeError> {
        let b = need(r)?;
        read_item(r, b, depth + 1)
    };
    Ok(Item::Value(match major {
        0 => {
            let n = arg(r, info)?.ok_or_else(|| crate::DecodeError("cbor: bad integer".into()))?;
            i64::try_from(n).map_or(Value::U64(n), Value::I64)
        }
        1 => {
            let n = arg(r, info)?.ok_or_else(|| crate::DecodeError("cbor: bad integer".into()))?;
            match i64::try_from(n) {
                Ok(n) => Value::I64(-1 - n),
                Err(_) => return err("cbor: negative integer out of range"),
            }
        }
        2 => {
            let len = arg(r, info)?;
            Value::Bytes(string_bytes(r, 2, len)?.into())
        }
        3 => {
            let len = arg(r, info)?;
            let b = string_bytes(r, 3, len)?;
            match String::from_utf8(b) {
                Ok(s) => Value::Str(s.into()),
                Err(_) => return err("cbor: a text string is not UTF-8"),
            }
        }
        4 => {
            let mut l = Vec::new();
            match arg(r, info)? {
                Some(n) => {
                    for _ in 0..n {
                        match next(r)? {
                            Item::Value(v) => l.push(v),
                            Item::Break => return err("cbor: unexpected break"),
                        }
                    }
                }
                None => {
                    while let Item::Value(v) = next(r)? {
                        l.push(v);
                    }
                }
            }
            Value::List(l)
        }
        5 => {
            let rec = read_map_body(r, info, depth + 1)?;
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
        6 => {
            let tag = arg(r, info)?.ok_or_else(|| crate::DecodeError("cbor: bad tag".into()))?;
            if tag == 1001 {
                return extended_time(r, depth + 1).map(Item::Value);
            }
            let inner = match next(r)? {
                Item::Value(v) => v,
                Item::Break => return err("cbor: unexpected break"),
            };
            match (tag, inner) {
                (1, Value::I64(s)) => Value::Time(
                    s.checked_mul(1_000_000_000)
                        .ok_or_else(|| crate::DecodeError("cbor: time out of range".into()))?,
                ),
                (1, Value::F64(x)) if x.is_finite() && (x * 1e9).abs() < 9.2e18 => {
                    Value::Time((x * 1e9).round() as i64)
                }
                (1, _) => return err("cbor: tag 1 needs a number of seconds"),
                (_, v) => v,
            }
        }
        _ => match info {
            20 => Value::Bool(false),
            21 => Value::Bool(true),
            22 | 23 => Value::Null,
            25 => Value::F64(half(be(r, 2)? as u16)),
            26 => Value::F64(f64::from(f32::from_bits(be(r, 4)? as u32))),
            27 => Value::F64(f64::from_bits(be(r, 8)?)),
            31 => return Ok(Item::Break),
            24 => return err(format!("cbor: simple value {} is not supported", be(r, 1)?)),
            n => return err(format!("cbor: simple value {n} is not supported")),
        },
    }))
}

/// Tag 1001's map: seconds (key 1) and an optional fraction in ms, µs or ns (-3, -6, -9).
fn extended_time(r: &mut dyn BufRead, depth: usize) -> Result<Value, crate::DecodeError> {
    let b = need(r)?;
    if b >> 5 != 5 {
        return err("cbor: tag 1001 needs a map");
    }
    let mut ns: i128 = 0;
    let mut have_s = false;
    for (k, v) in read_map_body(r, b & 0x1f, depth)? {
        let Value::I64(n) = v else {
            return err("cbor: tag 1001 values are integers");
        };
        let scale: i128 = match k.as_str() {
            "1" => {
                have_s = true;
                1_000_000_000
            }
            "-3" => 1_000_000,
            "-6" => 1_000,
            "-9" => 1,
            _ => continue,
        };
        ns += i128::from(n) * scale;
    }
    if !have_s {
        return err("cbor: tag 1001 needs seconds (key 1)");
    }
    i64::try_from(ns)
        .map(Value::Time)
        .map_err(|_| crate::DecodeError("cbor: time out of range".into()))
}

fn read_map_body(
    r: &mut dyn BufRead,
    info: u8,
    depth: usize,
) -> Result<Record, crate::DecodeError> {
    let n = arg(r, info)?;
    let mut rec = Vec::new();
    let mut i = 0u64;
    loop {
        if n.is_some_and(|n| i >= n) {
            break;
        }
        let kb = need(r)?;
        let k = match read_item(r, kb, depth + 1)? {
            Item::Break if n.is_none() => break,
            Item::Break => return err("cbor: unexpected break"),
            Item::Value(Value::Str(s)) => s.to_string(),
            Item::Value(Value::I64(i)) => i.to_string(),
            Item::Value(Value::U64(i)) => i.to_string(),
            Item::Value(_) => return err("cbor: map keys are text or integers"),
        };
        let vb = need(r)?;
        match read_item(r, vb, depth + 1)? {
            Item::Value(v) => rec.push((k, v)),
            Item::Break => return err("cbor: a map key without a value"),
        }
        i += 1;
    }
    Ok(rec)
}

impl Decoder for CborDecoder {
    fn next(&mut self, r: &mut dyn BufRead) -> Result<Option<Record>, crate::DecodeError> {
        let Some(mut b) = byte(r)? else {
            return Ok(None);
        };
        // a self-describe tag (55799, d9 d9 f7) may start the data
        if b == 0xd9
            && r.fill_buf()
                .map(|x| x.starts_with(&[0xd9, 0xf7]))
                .unwrap_or(false)
        {
            r.consume(2);
            match byte(r)? {
                Some(x) => b = x,
                None => return Ok(None),
            }
        }
        if b >> 5 != 5 {
            return err("cbor: a record is a map");
        }
        read_map_body(r, b & 0x1f, 0).map(Some)
    }
}
