//! The part of MessagePack that requests and rows use.

use std::io::{self, Read};

/// A value of the request.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// `str` or `bin`.
    Text(Vec<u8>),
    List(Vec<Val>),
    Map(Vec<(Val, Val)>),
}

/// Deeper than any request.
const DEPTH: usize = 16;

fn bad(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("MessagePack: {m}"))
}

fn be(r: &mut impl Read, n: usize) -> io::Result<u64> {
    let mut b = [0u8; 8];
    let b = b.get_mut(..n).ok_or_else(|| bad("a length"))?;
    r.read_exact(b)?;
    Ok(b.iter().fold(0, |a, &x| (a << 8) | u64::from(x)))
}

fn bytes(r: &mut impl Read, n: u64) -> io::Result<Val> {
    let mut b = Vec::new();
    // no room is made for a length that the data does not have
    if r.take(n).read_to_end(&mut b)? as u64 != n {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Val::Text(b))
}

pub fn read(r: &mut impl Read) -> io::Result<Val> {
    value(r, 0)
}

fn value<R: Read>(r: &mut R, depth: usize) -> io::Result<Val> {
    if depth > DEPTH {
        return Err(bad("nested too deep"));
    }
    let list = |r: &mut R, n: u64| -> io::Result<Val> {
        (0..n)
            .map(|_| value(r, depth + 1))
            .collect::<Result<_, _>>()
            .map(Val::List)
    };
    let map = |r: &mut R, n: u64| -> io::Result<Val> {
        (0..n)
            .map(|_| Ok((value(r, depth + 1)?, value(r, depth + 1)?)))
            .collect::<io::Result<_>>()
            .map(Val::Map)
    };
    let first = be(r, 1)? as u8;
    Ok(match first {
        0x00..=0x7f => Val::Int(i64::from(first)),
        0xe0..=0xff => Val::Int(i64::from(first as i8)),
        0x80..=0x8f => map(r, u64::from(first & 0xf))?,
        0x90..=0x9f => list(r, u64::from(first & 0xf))?,
        0xa0..=0xbf => bytes(r, u64::from(first & 0x1f))?,
        0xc0 => Val::Nil,
        0xc2 => Val::Bool(false),
        0xc3 => Val::Bool(true),
        0xc4 | 0xd9 => {
            let n = be(r, 1)?;
            bytes(r, n)?
        }
        0xc5 | 0xda => {
            let n = be(r, 2)?;
            bytes(r, n)?
        }
        0xc6 | 0xdb => {
            let n = be(r, 4)?;
            bytes(r, n)?
        }
        0xca => Val::Float(f64::from(f32::from_bits(be(r, 4)? as u32))),
        0xcb => Val::Float(f64::from_bits(be(r, 8)?)),
        0xcc => Val::Int(be(r, 1)? as i64),
        0xcd => Val::Int(be(r, 2)? as i64),
        0xce => Val::Int(be(r, 4)? as i64),
        0xcf => Val::Int(i64::try_from(be(r, 8)?).map_err(|_| bad("a number too large"))?),
        0xd0 => Val::Int(i64::from(be(r, 1)? as i8)),
        0xd1 => Val::Int(i64::from(be(r, 2)? as i16)),
        0xd2 => Val::Int(i64::from(be(r, 4)? as i32)),
        0xd3 => Val::Int(be(r, 8)? as i64),
        0xdc => {
            let n = be(r, 2)?;
            list(r, n)?
        }
        0xdd => {
            let n = be(r, 4)?;
            list(r, n)?
        }
        0xde => {
            let n = be(r, 2)?;
            map(r, n)?
        }
        0xdf => {
            let n = be(r, 4)?;
            map(r, n)?
        }
        _ => return Err(bad("a value of another kind")),
    })
}

fn head(n: usize, small: (u8, usize), wide: [u8; 2], out: &mut Vec<u8>) {
    if n < small.1 {
        out.push(small.0 | n as u8);
    } else if let Ok(n) = u16::try_from(n) {
        out.push(wide[0]);
        out.extend_from_slice(&n.to_be_bytes());
    } else {
        out.push(wide[1]);
        out.extend_from_slice(&(n as u32).to_be_bytes());
    }
}

pub fn map_len(n: usize, out: &mut Vec<u8>) {
    head(n, (0x80, 16), [0xde, 0xdf], out);
}

pub fn list_len(n: usize, out: &mut Vec<u8>) {
    head(n, (0x90, 16), [0xdc, 0xdd], out);
}

/// `str`, or `bin` when it is not UTF-8.
pub fn text(b: &[u8], out: &mut Vec<u8>) {
    if std::str::from_utf8(b).is_ok() {
        head(b.len(), (0xa0, 32), [0xda, 0xdb], out);
    } else {
        head(b.len(), (0, 0), [0xc5, 0xc6], out);
    }
    out.extend_from_slice(b);
}

pub fn int(n: i64, out: &mut Vec<u8>) {
    if (0..128).contains(&n) {
        out.push(n as u8);
    } else {
        out.push(0xd3);
        out.extend_from_slice(&n.to_be_bytes());
    }
}

#[cfg(test)]
pub fn write(v: &Val, out: &mut Vec<u8>) {
    match v {
        Val::Nil => out.push(0xc0),
        Val::Bool(b) => out.push(if *b { 0xc3 } else { 0xc2 }),
        Val::Int(n) => int(*n, out),
        Val::Float(x) => {
            out.push(0xcb);
            out.extend_from_slice(&x.to_bits().to_be_bytes());
        }
        Val::Text(b) => text(b, out),
        Val::List(l) => {
            list_len(l.len(), out);
            l.iter().for_each(|x| write(x, out));
        }
        Val::Map(m) => {
            map_len(m.len(), out);
            for (k, x) in m {
                write(k, out);
                write(x, out);
            }
        }
    }
}
