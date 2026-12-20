//! Order-preserving key encodings (F16): a key becomes bytes whose `memcmp` order is the
//! order gvnix sorts and groups in, so a store that only compares bytes (SQLite's BLOB
//! comparison, an index) gives exactly the rows and the order the in-memory sort gives.
//!
//! - [`encode_order`]: `ORDER BY`'s order ([`crate::order_flags`]): numbers by value across
//!   `I64`/`U64`/`F64` (an integer against a float as `cmp_int_float` does: floor first,
//!   then the fraction), text by bytes, then kinds in [`Key`]'s variant order; unknown
//!   values first or last as `NULLS FIRST`/`LAST` says, whatever `DESC` says. `None` for a
//!   key it cannot encode exactly (a NaN, a list or map, a float beyond `i128`): the store
//!   then keeps that sort in the spill backend.
//! - [`encode_keys`]: GROUP BY and DISTINCT's order ([`Key`]'s derived order), total.

use gvnix_core::Value;
use gvnix_sql::value_ops::{Key, key};

/// Appends `b` so that byte order is preserved and the end is marked: `0x00` becomes
/// `0x00 0xFF`, and `0x00 0x00` ends it (a shorter string sorts first).
fn put_text(out: &mut Vec<u8>, b: &[u8]) {
    for &c in b {
        out.push(c);
        if c == 0 {
            out.push(0xFF);
        }
    }
    out.extend_from_slice(&[0, 0]);
}

fn put_i128(out: &mut Vec<u8>, n: i128) {
    out.extend_from_slice(&((n as u128) ^ (1u128 << 127)).to_be_bytes());
}

fn put_i64(out: &mut Vec<u8>, n: i64) {
    out.extend_from_slice(&((n as u64) ^ (1u64 << 63)).to_be_bytes());
}

/// The kind ranks of [`Key`]'s variant order, with every number one kind (they compare by
/// value across `I64`/`U64`/`F64`).
const R_BOOL: u8 = 1;
const R_NUM: u8 = 2;
const R_TEXT: u8 = 4;
const R_TIME: u8 = 5;
const R_DUR: u8 = 6;

/// One known value in `compare`'s order, or `None` when that order cannot be bytes.
fn put_ordered(out: &mut Vec<u8>, v: &Value) -> Option<()> {
    match v {
        Value::Bool(b) => out.extend_from_slice(&[R_BOOL, u8::from(*b)]),
        Value::I64(n) => {
            out.push(R_NUM);
            put_i128(out, i128::from(*n));
            out.extend_from_slice(&0f64.to_bits().to_be_bytes());
        }
        Value::U64(n) => {
            out.push(R_NUM);
            put_i128(out, i128::from(*n));
            out.extend_from_slice(&0f64.to_bits().to_be_bytes());
        }
        Value::F64(f) if f.is_nan() => {
            // after every number ([`crate::order_flags`]): above any finite floor
            out.push(R_NUM);
            put_i128(out, i128::MAX);
            out.extend_from_slice(&u64::MAX.to_be_bytes());
        }
        Value::F64(f) => {
            if !f.is_finite() || f.abs() >= 1.0e38 {
                return None;
            }
            let fl = f.floor();
            // the fraction in [0, 1): positive, so its bits are in its numeric order;
            // `-0.0` and `0.0` are the same number
            let frac = f - fl;
            let frac = if frac == 0.0 { 0.0 } else { frac };
            out.push(R_NUM);
            put_i128(out, fl as i128);
            out.extend_from_slice(&frac.to_bits().to_be_bytes());
        }
        Value::Str(_) | Value::Bytes(_) => {
            out.push(R_TEXT);
            put_text(out, v.as_bytes().unwrap_or_default());
        }
        Value::Time(t) => {
            out.push(R_TIME);
            put_i64(out, *t);
        }
        Value::Dur(d) => {
            out.push(R_DUR);
            put_i64(out, *d);
        }
        Value::List(_) | Value::Map(_) | Value::Absent | Value::Null => return None,
    }
    Some(())
}

/// The bytes of an `ORDER BY` key tuple: `flags` is (descending, nulls first) per key, as
/// [`crate::SortCmp::Order`] holds them. `None` when one of the values has no exact
/// encoding.
pub fn encode_order(keys: &[Value], flags: &[(bool, bool)], out: &mut Vec<u8>) -> Option<()> {
    for (v, &(desc, nulls_first)) in keys.iter().zip(flags) {
        if v.is_unknown() {
            // placed by NULLS FIRST/LAST alone, never inverted
            out.push(if nulls_first { 0x00 } else { 0xFF });
            continue;
        }
        out.push(0x01);
        let at = out.len();
        put_ordered(out, v)?;
        if desc {
            for b in &mut out[at..] {
                *b = !*b;
            }
        }
    }
    Some(())
}

fn put_key(out: &mut Vec<u8>, k: &Key) {
    // tags from 1, so the 0x00 that ends a list sorts before any element
    match k {
        Key::Unknown => out.push(1),
        Key::Bool(b) => out.extend_from_slice(&[2, u8::from(*b)]),
        Key::Int(n) => {
            out.push(3);
            put_i128(out, *n);
        }
        Key::Float(bits) => {
            out.push(4);
            out.extend_from_slice(&bits.to_be_bytes());
        }
        Key::Text(t) => {
            out.push(5);
            put_text(out, t);
        }
        Key::Time(t) => {
            out.push(6);
            put_i64(out, *t);
        }
        Key::Dur(d) => {
            out.push(7);
            put_i64(out, *d);
        }
        Key::List(l) => {
            out.push(8);
            for x in l {
                put_key(out, x);
            }
            out.push(0);
        }
    }
}

/// The bytes of a group or distinct key tuple, in [`crate::SortCmp::Keys`]'s order.
pub fn encode_keys(keys: &[Value], out: &mut Vec<u8>) {
    for v in keys {
        put_key(out, &key(v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    fn values() -> Vec<Value> {
        let mut v = vec![
            Value::Null,
            Value::Absent,
            Value::Bool(false),
            Value::Bool(true),
            Value::Str("".into()),
            Value::Str("a".into()),
            Value::Str("a\0b".into()),
            Value::Str("a\0".into()),
            Value::Str("ab".into()),
            Value::Bytes(vec![0xff, 0x00].into()),
            Value::Str("é".into()),
            Value::Time(-5),
            Value::Time(7),
            Value::Dur(0),
            Value::Dur(-1),
        ];
        for n in [i64::MIN, -3, -1, 0, 1, 2, 3, i64::MAX] {
            v.push(Value::I64(n));
        }
        for n in [0u64, 2, 1 << 53, (1 << 53) + 1, u64::MAX] {
            v.push(Value::U64(n));
        }
        for f in [
            -1.0e30,
            -2.5,
            -2.0,
            -0.0,
            0.0,
            0.25,
            1.0,
            1.5,
            2.0,
            9.007_199_254_740_992e15,
            1.0e20,
            f64::NAN,
        ] {
            v.push(Value::F64(f));
        }
        v
    }

    /// The order is total: for any a, b, c, a ≤ b and b ≤ c give a ≤ c (NaN included).
    #[test]
    fn the_order_is_transitive() {
        let vs = values();
        let le = |a: &Value, b: &Value| {
            crate::order_flags(
                std::slice::from_ref(a),
                std::slice::from_ref(b),
                &[(false, false)],
            ) != std::cmp::Ordering::Greater
        };
        for a in &vs {
            for b in &vs {
                for c in &vs {
                    if le(a, b) && le(b, c) {
                        assert!(le(a, c), "{a:?} <= {b:?} <= {c:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn order_bytes_sort_as_the_engine_sorts() {
        let vs = values();
        for flags in [(false, false), (true, false), (false, true), (true, true)] {
            for a in &vs {
                for b in &vs {
                    let want = crate::order_flags(
                        std::slice::from_ref(a),
                        std::slice::from_ref(b),
                        &[flags],
                    );
                    let (mut x, mut y) = (Vec::new(), Vec::new());
                    encode_order(std::slice::from_ref(a), &[flags], &mut x).unwrap();
                    encode_order(std::slice::from_ref(b), &[flags], &mut y).unwrap();
                    assert_eq!(x.cmp(&y), want, "{a:?} {b:?} {flags:?}");
                }
            }
        }
    }

    #[test]
    fn two_column_keys_keep_column_order() {
        let vs = values();
        let flags = [(false, false), (true, true)];
        for a in vs.iter().step_by(3) {
            for b in vs.iter().step_by(2) {
                for c in vs.iter().step_by(5) {
                    let (k1, k2) = (vec![a.clone(), b.clone()], vec![a.clone(), c.clone()]);
                    let want = crate::order_flags(&k1, &k2, &flags);
                    let (mut x, mut y) = (Vec::new(), Vec::new());
                    encode_order(&k1, &flags, &mut x).unwrap();
                    encode_order(&k2, &flags, &mut y).unwrap();
                    assert_eq!(x.cmp(&y), want, "{k1:?} {k2:?}");
                }
            }
        }
    }

    #[test]
    fn what_cannot_be_encoded_says_so() {
        let mut o = Vec::new();
        for v in [Value::F64(f64::INFINITY), Value::List(vec![Value::I64(1)])] {
            assert!(encode_order(&[v], &[(false, false)], &mut o).is_none());
        }
    }

    #[test]
    fn group_bytes_sort_as_keys_sort() {
        let mut vs = values();
        vs.push(Value::List(vec![Value::I64(1), Value::Str("x".into())]));
        vs.push(Value::List(vec![Value::I64(1)]));
        vs.push(Value::List(vec![]));
        vs.push(Value::F64(f64::NAN));
        for a in &vs {
            for b in &vs {
                let (mut x, mut y) = (Vec::new(), Vec::new());
                encode_keys(std::slice::from_ref(a), &mut x);
                encode_keys(std::slice::from_ref(b), &mut y);
                let want = key(a).cmp(&key(b));
                assert_eq!(x.cmp(&y), want, "{a:?} {b:?}");
                assert_eq!(x == y, want == Ordering::Equal);
            }
        }
    }
}
