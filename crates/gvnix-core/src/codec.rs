//! A byte encoding of [`Value`]s for data that leaves memory and comes back in the same
//! process: the query engine's sort runs and spilled groups (api-0.72). The format is the
//! one `gvnix-ports`' spill edges write for row values (a tag byte, then little-endian
//! fixed-width numbers and length-prefixed bytes), so it is not versioned: nothing
//! outlives the process.

use crate::Value;
use std::io::{self, Read};

/// Appends `v` to `out`.
pub fn put_value(out: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Absent => out.push(0),
        Value::Null => out.push(1),
        Value::Bool(b) => out.extend_from_slice(&[2, u8::from(*b)]),
        Value::I64(n) => {
            out.push(3);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::U64(n) => {
            out.push(4);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::F64(x) => {
            out.push(5);
            out.extend_from_slice(&x.to_bits().to_le_bytes());
        }
        Value::Str(s) => {
            out.push(6);
            put_len(out, s.len());
            out.extend_from_slice(s.as_bytes());
        }
        Value::Bytes(b) => {
            out.push(7);
            put_len(out, b.len());
            out.extend_from_slice(b);
        }
        Value::Time(n) => {
            out.push(8);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::Dur(n) => {
            out.push(9);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::List(l) => {
            out.push(10);
            put_len(out, l.len());
            for x in l {
                put_value(out, x);
            }
        }
        Value::Map(m) => {
            out.push(11);
            put_len(out, m.len());
            for (k, x) in m {
                out.extend_from_slice(&k.to_le_bytes());
                put_value(out, x);
            }
        }
    }
}

/// Appends a list of values: its length, then each value.
pub fn put_values(out: &mut Vec<u8>, vs: &[Value]) {
    put_len(out, vs.len());
    for v in vs {
        put_value(out, v);
    }
}

fn put_len(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n as u64).to_le_bytes());
}

fn corrupt() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "temporary file is corrupt")
}

fn arr<const N: usize, R: Read>(r: &mut R) -> io::Result<[u8; N]> {
    let mut a = [0; N];
    r.read_exact(&mut a)?;
    Ok(a)
}

fn len<R: Read>(r: &mut R) -> io::Result<usize> {
    usize::try_from(u64::from_le_bytes(arr(r)?)).map_err(|_| corrupt())
}

fn bytes<R: Read>(r: &mut R) -> io::Result<Vec<u8>> {
    let n = len(r)?;
    let mut v = Vec::new();
    // `take` + `read_to_end` never reserves more than the file holds
    r.take(n as u64).read_to_end(&mut v)?;
    if v.len() != n {
        return Err(corrupt());
    }
    Ok(v)
}

/// Reads one value written by [`put_value`].
pub fn get_value<R: Read>(r: &mut R) -> io::Result<Value> {
    let [tag] = arr::<1, R>(r)?;
    Ok(match tag {
        0 => Value::Absent,
        1 => Value::Null,
        2 => Value::Bool(arr::<1, R>(r)?[0] != 0),
        3 => Value::I64(i64::from_le_bytes(arr(r)?)),
        4 => Value::U64(u64::from_le_bytes(arr(r)?)),
        5 => Value::F64(f64::from_bits(u64::from_le_bytes(arr(r)?))),
        6 => Value::Str(String::from_utf8(bytes(r)?).map_err(|_| corrupt())?.into()),
        7 => Value::Bytes(bytes(r)?.into()),
        8 => Value::Time(i64::from_le_bytes(arr(r)?)),
        9 => Value::Dur(i64::from_le_bytes(arr(r)?)),
        10 => {
            let n = len(r)?;
            let mut l = Vec::new();
            for _ in 0..n {
                l.push(get_value(r)?);
            }
            Value::List(l)
        }
        11 => {
            let n = len(r)?;
            let mut m = Vec::new();
            for _ in 0..n {
                let k = u32::from_le_bytes(arr(r)?);
                m.push((k, get_value(r)?));
            }
            Value::Map(m)
        }
        _ => return Err(corrupt()),
    })
}

/// Reads a list written by [`put_values`]; `Ok(None)` at a clean end of input.
pub fn get_values<R: Read>(r: &mut R) -> io::Result<Option<Vec<Value>>> {
    let mut first = [0u8; 8];
    let mut got = 0;
    while got < 8 {
        let n = r.read(&mut first[got..])?;
        if n == 0 {
            return if got == 0 { Ok(None) } else { Err(corrupt()) };
        }
        got += n;
    }
    let n = usize::try_from(u64::from_le_bytes(first)).map_err(|_| corrupt())?;
    let mut v = Vec::with_capacity(n.min(1024));
    for _ in 0..n {
        v.push(get_value(r)?);
    }
    Ok(Some(v))
}

impl Value {
    /// An estimate of the memory one value takes, its own slot included: what a buffer
    /// of rows counts against its budget. Shared `Arc` data is counted in full (a row that
    /// was cloned from another may share it), so the estimate errs high.
    pub fn mem_size(&self) -> usize {
        // a heap block costs its header and rounding too: ~16 bytes past the data
        std::mem::size_of::<Value>()
            + match self {
                Value::Str(s) => s.len() + 32,
                Value::Bytes(b) => b.len() + 32,
                Value::List(l) => l.iter().map(Value::mem_size).sum(),
                Value::Map(m) => m.iter().map(|(_, v)| 8 + v.mem_size()).sum(),
                _ => 0,
            }
    }
}

/// [`Value::mem_size`] of a row, with the row's own vector.
pub fn row_mem_size(row: &[Value]) -> usize {
    // the vector itself, its heap block's header, then the values
    24 + 16 + row.iter().map(Value::mem_size).sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_value_comes_back() {
        let row = vec![
            Value::Absent,
            Value::Null,
            Value::Bool(true),
            Value::I64(-5),
            Value::U64(u64::MAX),
            Value::F64(1.5),
            Value::Str("é".into()),
            Value::Bytes(vec![0xff, 0].into()),
            Value::Time(7),
            Value::Dur(-7),
            Value::List(vec![Value::U64(1), Value::Str("x".into())]),
            Value::Map(vec![(3, Value::Bool(false))]),
        ];
        let mut out = Vec::new();
        put_values(&mut out, &row);
        put_values(&mut out, &[]);
        let mut r = out.as_slice();
        assert_eq!(get_values(&mut r).unwrap(), Some(row));
        assert_eq!(get_values(&mut r).unwrap(), Some(vec![]));
        assert_eq!(get_values(&mut r).unwrap(), None);
        // a truncated record is an error, not an end
        let mut cut = &out[..out.len() / 2];
        assert!(get_values(&mut cut).is_err());
    }
}
