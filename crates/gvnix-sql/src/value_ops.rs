//! Operations on `Value`s with SQL semantics: three-valued comparison (`Absent` and
//! `Null` are unknown), integer arithmetic that widens to a float on overflow (SQLite),
//! division by zero is `NULL`, text renderings for `CAST` and `||`, and grouping keys.

use crate::ast::{BinOp, CastTy};
use gvnix_core::Value;
use std::cmp::Ordering;

/// SQL truth value (Kleene logic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tri {
    True,
    False,
    Unknown,
}

impl Tri {
    pub fn of(v: &Value) -> Tri {
        match v {
            Value::Bool(true) => Tri::True,
            Value::Bool(false) => Tri::False,
            _ => Tri::Unknown,
        }
    }

    pub fn value(self) -> Value {
        match self {
            Tri::True => Value::Bool(true),
            Tri::False => Value::Bool(false),
            Tri::Unknown => Value::Null,
        }
    }

    pub fn from_bool(b: bool) -> Tri {
        if b { Tri::True } else { Tri::False }
    }

    pub fn negate(self) -> Tri {
        match self {
            Tri::True => Tri::False,
            Tri::False => Tri::True,
            Tri::Unknown => Tri::Unknown,
        }
    }

    pub fn is_true(self) -> bool {
        self == Tri::True
    }
}

/// An integer value as `i128`.
fn int(v: &Value) -> Option<i128> {
    match *v {
        Value::I64(n) => Some(n.into()),
        Value::U64(n) => Some(n.into()),
        _ => None,
    }
}

fn float(v: &Value) -> Option<f64> {
    match *v {
        Value::I64(n) => Some(n as f64),
        Value::U64(n) => Some(n as f64),
        Value::F64(x) => Some(x),
        _ => None,
    }
}

/// An `i128` result as a value: `I64` when it fits, `U64` above that, a float beyond.
pub fn from_int(n: i128) -> Value {
    if let Ok(v) = i64::try_from(n) {
        Value::I64(v)
    } else if let Ok(v) = u64::try_from(n) {
        Value::U64(v)
    } else {
        Value::F64(n as f64)
    }
}

/// Text-like bytes (`Str` or `Bytes`).
pub fn text(v: &Value) -> Option<&[u8]> {
    v.as_bytes()
}

/// Three-valued comparison. `None` when either side is unknown or the kinds don't compare
/// (the binder rejects those at plan time; values of `Any` fields can still meet here).
pub fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    if a.is_unknown() || b.is_unknown() {
        return None;
    }
    if let (Some(x), Some(y)) = (int(a), int(b)) {
        return Some(x.cmp(&y));
    }
    if let (Some(x), Some(y)) = (float(a), float(b)) {
        // An integer above 2^53 against a float: compare exactly where it matters.
        return match (int(a), int(b)) {
            (Some(i), None) => cmp_int_float(i, y),
            (None, Some(i)) => cmp_int_float(i, x).map(Ordering::reverse),
            _ => x.partial_cmp(&y),
        };
    }
    match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
        (Value::Time(x), Value::Time(y)) | (Value::Dur(x), Value::Dur(y)) => Some(x.cmp(y)),
        _ => match (text(a), text(b)) {
            (Some(x), Some(y)) => Some(x.cmp(y)),
            _ => None,
        },
    }
}

fn cmp_int_float(i: i128, f: f64) -> Option<Ordering> {
    if f.is_nan() {
        return None;
    }
    if f >= 1.8e19 {
        return Some(Ordering::Less);
    }
    if f <= -1.0e19 {
        return Some(Ordering::Greater);
    }
    let fl = f.floor();
    match i.cmp(&(fl as i128)) {
        Ordering::Equal if f > fl => Some(Ordering::Less),
        o => Some(o),
    }
}

/// `a <op> b` for a comparison operator.
pub fn cmp_op(op: BinOp, a: &Value, b: &Value) -> Tri {
    let Some(o) = compare(a, b) else {
        return Tri::Unknown;
    };
    Tri::from_bool(match op {
        BinOp::Eq => o == Ordering::Equal,
        BinOp::Ne => o != Ordering::Equal,
        BinOp::Lt => o == Ordering::Less,
        BinOp::Le => o != Ordering::Greater,
        BinOp::Gt => o == Ordering::Greater,
        BinOp::Ge => o != Ordering::Less,
        _ => return Tri::Unknown,
    })
}

/// Arithmetic: `+ - * / %` on numbers, durations and times.
pub fn arith(op: BinOp, a: &Value, b: &Value) -> Value {
    if a.is_unknown() || b.is_unknown() {
        return Value::Null;
    }
    // time and duration
    match (op, a, b) {
        (BinOp::Add, Value::Time(t), Value::Dur(d))
        | (BinOp::Add, Value::Dur(d), Value::Time(t)) => {
            return t.checked_add(*d).map_or(Value::Null, Value::Time);
        }
        (BinOp::Sub, Value::Time(t), Value::Dur(d)) => {
            return t.checked_sub(*d).map_or(Value::Null, Value::Time);
        }
        (BinOp::Sub, Value::Time(x), Value::Time(y)) => {
            return x.checked_sub(*y).map_or(Value::Null, Value::Dur);
        }
        (BinOp::Add, Value::Dur(x), Value::Dur(y)) => {
            return x.checked_add(*y).map_or(Value::Null, Value::Dur);
        }
        (BinOp::Sub, Value::Dur(x), Value::Dur(y)) => {
            return x.checked_sub(*y).map_or(Value::Null, Value::Dur);
        }
        (BinOp::Mul, Value::Dur(d), n) | (BinOp::Mul, n, Value::Dur(d)) => {
            return match (int(n), float(n)) {
                (Some(i), _) => i64::try_from(i128::from(*d) * i).map_or(Value::Null, Value::Dur),
                (None, Some(f)) => {
                    let v = *d as f64 * f;
                    if v.is_finite() && v.abs() < 9.2e18 {
                        Value::Dur(v as i64)
                    } else {
                        Value::Null
                    }
                }
                _ => Value::Null,
            };
        }
        (BinOp::Div, Value::Dur(x), Value::Dur(y)) => {
            return if *y == 0 {
                Value::Null
            } else {
                Value::F64(*x as f64 / *y as f64)
            };
        }
        (BinOp::Div, Value::Dur(d), n) => {
            return match (int(n), float(n)) {
                (Some(0), _) => Value::Null,
                (Some(i), _) => i64::try_from(i128::from(*d) / i).map_or(Value::Null, Value::Dur),
                (None, Some(f)) if f != 0.0 => Value::Dur((*d as f64 / f) as i64),
                _ => Value::Null,
            };
        }
        _ => {}
    }
    if let (Some(x), Some(y)) = (int(a), int(b)) {
        return match op {
            BinOp::Add => from_int(x + y),
            BinOp::Sub => from_int(x - y),
            BinOp::Mul => match x.checked_mul(y) {
                Some(p) => from_int(p),
                None => Value::F64(x as f64 * y as f64),
            },
            BinOp::Div if y == 0 => Value::Null,
            // truncating, as in SQLite and C
            BinOp::Div => from_int(x / y),
            BinOp::Mod if y == 0 => Value::Null,
            BinOp::Mod => from_int(x % y),
            _ => Value::Null,
        };
    }
    if let (Some(x), Some(y)) = (float(a), float(b)) {
        let r = match op {
            BinOp::Add => x + y,
            BinOp::Sub => x - y,
            BinOp::Mul => x * y,
            BinOp::Div if y == 0.0 => return Value::Null,
            BinOp::Div => x / y,
            BinOp::Mod if y == 0.0 => return Value::Null,
            // SQLite casts REAL operands of % to INTEGER
            BinOp::Mod => {
                let (xi, yi) = (x.trunc() as i128, y.trunc() as i128);
                return if yi == 0 {
                    Value::Null
                } else {
                    Value::F64((xi % yi) as f64)
                };
            }
            _ => return Value::Null,
        };
        return if r.is_nan() {
            Value::Null
        } else {
            Value::F64(r)
        };
    }
    Value::Null
}

/// Unary minus.
pub fn neg(v: &Value) -> Value {
    match *v {
        Value::I64(n) => from_int(-i128::from(n)),
        Value::U64(n) => from_int(-i128::from(n)),
        Value::F64(x) => Value::F64(-x),
        Value::Dur(d) => d.checked_neg().map_or(Value::Null, Value::Dur),
        _ => Value::Null,
    }
}

/// The text of a REAL (`gvnix_core::float_text`: shortest round-trip, `.0` when integral).
pub fn float_text(x: f64) -> String {
    gvnix_core::float_text(x)
}

/// The text of a value for `||` and `CAST(… AS TEXT)`; `None` for unknown. Text stays as
/// its bytes.
pub fn to_text(v: &Value) -> Option<Vec<u8>> {
    Some(match v {
        Value::Absent | Value::Null => return None,
        Value::Str(s) => s.as_bytes().to_vec(),
        Value::Bytes(b) => b.to_vec(),
        Value::Bool(b) => {
            if *b {
                b"true".to_vec()
            } else {
                b"false".to_vec()
            }
        }
        Value::I64(n) => n.to_string().into_bytes(),
        Value::U64(n) => n.to_string().into_bytes(),
        Value::F64(x) => float_text(*x).into_bytes(),
        Value::Time(t) => crate::timetext::format(*t).into_bytes(),
        Value::Dur(d) => crate::literal::dur_sql(*d).into_bytes(),
        Value::List(l) => {
            let mut out = b"[".to_vec();
            for (i, x) in l.iter().enumerate() {
                if i > 0 {
                    out.extend_from_slice(b", ");
                }
                out.extend(to_text(x).unwrap_or_else(|| b"NULL".to_vec()));
            }
            out.push(b']');
            out
        }
        Value::Map(m) => {
            let mut out = b"{".to_vec();
            for (i, (_, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.extend_from_slice(b", ");
                }
                out.extend(to_text(x).unwrap_or_else(|| b"NULL".to_vec()));
            }
            out.push(b'}');
            out
        }
    })
}

/// `a || b`.
pub fn concat(a: &Value, b: &Value) -> Value {
    match (to_text(a), to_text(b)) {
        (Some(mut x), Some(y)) => {
            x.extend(y);
            Value::from_bytes(&x)
        }
        _ => Value::Null,
    }
}

fn parse_int(s: &str) -> Option<i128> {
    let s = s.trim();
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<i128>().ok()
}

/// `CAST(v AS ty)`. Text that does not read as the target type is `NULL` (PostgreSQL
/// fails the query; SQLite reads a numeric prefix; gvnix keeps the row and says unknown).
pub fn cast(v: &Value, ty: CastTy) -> Value {
    if v.is_unknown() {
        return Value::Null;
    }
    match ty {
        CastTy::Int => match v {
            Value::I64(_) | Value::U64(_) => v.clone(),
            Value::F64(x) if x.is_finite() => from_int(x.trunc() as i128),
            Value::Bool(b) => Value::I64(i64::from(*b)),
            Value::Time(n) | Value::Dur(n) => Value::I64(*n),
            Value::Str(_) | Value::Bytes(_) => {
                let s = std::str::from_utf8(v.as_bytes().unwrap_or_default()).unwrap_or("");
                match parse_int(s) {
                    Some(n) => from_int(n),
                    None => match s.trim().parse::<f64>() {
                        Ok(x) if x.is_finite() && !s.trim().is_empty() => {
                            from_int(x.trunc() as i128)
                        }
                        _ => Value::Null,
                    },
                }
            }
            _ => Value::Null,
        },
        CastTy::Float => match v {
            Value::F64(_) => v.clone(),
            Value::I64(_) | Value::U64(_) => float(v).map_or(Value::Null, Value::F64),
            Value::Bool(b) => Value::F64(if *b { 1.0 } else { 0.0 }),
            Value::Time(n) | Value::Dur(n) => Value::F64(*n as f64),
            Value::Str(_) | Value::Bytes(_) => {
                let s = std::str::from_utf8(v.as_bytes().unwrap_or_default()).unwrap_or("");
                let t = s.trim();
                if t.is_empty() || t.chars().any(char::is_alphabetic) && !t.contains(['e', 'E']) {
                    return Value::Null;
                }
                t.parse::<f64>().map_or(Value::Null, Value::F64)
            }
            _ => Value::Null,
        },
        CastTy::Text => to_text(v).map_or(Value::Null, |b| Value::from_bytes(&b)),
        CastTy::Bool => match v {
            Value::Bool(_) => v.clone(),
            Value::I64(_) | Value::U64(_) | Value::F64(_) => {
                Value::Bool(float(v).is_some_and(|x| x != 0.0))
            }
            Value::Str(_) | Value::Bytes(_) => {
                match std::str::from_utf8(v.as_bytes().unwrap_or_default())
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "true" | "t" | "yes" | "y" | "on" | "1" => Value::Bool(true),
                    "false" | "f" | "no" | "n" | "off" | "0" => Value::Bool(false),
                    _ => Value::Null,
                }
            }
            _ => Value::Null,
        },
    }
}

/// A hashable key with SQL equality: numbers compare by value across `I64`/`U64`/`F64`,
/// `Str` and `Bytes` by their bytes, and every unknown value is the same key (GROUP BY and
/// DISTINCT put NULLs together).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Unknown,
    Bool(bool),
    Int(i128),
    /// A float that is not an integer: its bit pattern (−0.0 is 0 and became `Int`).
    Float(u64),
    Text(Vec<u8>),
    Time(i64),
    Dur(i64),
    List(Vec<Key>),
}

pub fn key(v: &Value) -> Key {
    match v {
        Value::Absent | Value::Null => Key::Unknown,
        Value::Bool(b) => Key::Bool(*b),
        Value::I64(_) | Value::U64(_) => Key::Int(int(v).unwrap_or(0)),
        Value::F64(x) => {
            if x.fract() == 0.0 && x.abs() < 1.0e30 {
                Key::Int(*x as i128)
            } else {
                Key::Float(x.to_bits())
            }
        }
        Value::Str(_) | Value::Bytes(_) => Key::Text(v.as_bytes().unwrap_or_default().to_vec()),
        Value::Time(t) => Key::Time(*t),
        Value::Dur(d) => Key::Dur(*d),
        Value::List(l) => Key::List(l.iter().map(key).collect()),
        Value::Map(m) => Key::List(m.iter().map(|(_, x)| key(x)).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparisons_across_integer_kinds_and_floats() {
        assert_eq!(
            compare(&Value::I64(-1), &Value::U64(1)),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare(&Value::U64(u64::MAX), &Value::I64(i64::MAX)),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare(&Value::I64(2), &Value::F64(2.0)),
            Some(Ordering::Equal)
        );
        assert_eq!(
            compare(&Value::I64(2), &Value::F64(2.5)),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare(&Value::F64(2.5), &Value::I64(2)),
            Some(Ordering::Greater)
        );
        // 2^53 + 1 is not representable as a float; the comparison is still exact
        let big = (1i64 << 53) + 1;
        assert_eq!(
            compare(&Value::I64(big), &Value::F64((1i64 << 53) as f64)),
            Some(Ordering::Greater)
        );
        assert_eq!(compare(&Value::F64(f64::NAN), &Value::I64(1)), None);
    }

    #[test]
    fn unknown_compares_to_nothing() {
        for u in [Value::Null, Value::Absent] {
            assert_eq!(cmp_op(BinOp::Eq, &u, &Value::I64(1)), Tri::Unknown);
            assert_eq!(cmp_op(BinOp::Ne, &u, &u), Tri::Unknown);
        }
        assert_eq!(
            cmp_op(BinOp::Eq, &Value::from("a"), &Value::I64(1)),
            Tri::Unknown
        );
    }

    #[test]
    fn text_compares_bytewise() {
        assert_eq!(
            cmp_op(BinOp::Lt, &Value::from("B"), &Value::from("a")),
            Tri::True
        );
        let raw = Value::Bytes(std::sync::Arc::from(&b"a\xff"[..]));
        assert_eq!(cmp_op(BinOp::Gt, &raw, &Value::from("a")), Tri::True);
        assert_eq!(
            cmp_op(
                BinOp::Eq,
                &Value::Bytes(b"ab"[..].into()),
                &Value::from("ab")
            ),
            Tri::True
        );
    }

    #[test]
    fn integer_arithmetic() {
        assert_eq!(
            arith(BinOp::Div, &Value::I64(7), &Value::I64(2)),
            Value::I64(3)
        );
        assert_eq!(
            arith(BinOp::Div, &Value::I64(-7), &Value::I64(2)),
            Value::I64(-3)
        );
        assert_eq!(
            arith(BinOp::Mod, &Value::I64(-7), &Value::I64(2)),
            Value::I64(-1)
        );
        assert_eq!(
            arith(BinOp::Div, &Value::I64(1), &Value::I64(0)),
            Value::Null
        );
        assert_eq!(
            arith(BinOp::Mod, &Value::I64(1), &Value::I64(0)),
            Value::Null
        );
        assert_eq!(
            arith(BinOp::Add, &Value::U64(u64::MAX), &Value::I64(-1)),
            Value::U64(u64::MAX - 1)
        );
        assert_eq!(
            arith(BinOp::Sub, &Value::I64(0), &Value::U64(1)),
            Value::I64(-1)
        );
        assert!(matches!(
            arith(BinOp::Mul, &Value::U64(u64::MAX), &Value::U64(u64::MAX)),
            Value::F64(_)
        ));
        assert_eq!(arith(BinOp::Add, &Value::Null, &Value::I64(1)), Value::Null);
    }

    /// api-0.145: a duration over a duration is their ratio, a real number.
    #[test]
    fn duration_over_duration_is_a_ratio() {
        const D: i64 = 86_400_000_000_000;
        assert_eq!(
            arith(BinOp::Div, &Value::Dur(36 * D), &Value::Dur(D)),
            Value::F64(36.0)
        );
        assert_eq!(
            arith(BinOp::Div, &Value::Dur(D / 2), &Value::Dur(D)),
            Value::F64(0.5)
        );
        assert_eq!(
            arith(BinOp::Div, &Value::Dur(D), &Value::Dur(0)),
            Value::Null
        );
        assert_eq!(
            arith(BinOp::Div, &Value::Dur(D), &Value::I64(2)),
            Value::Dur(D / 2)
        );
    }

    #[test]
    fn float_arithmetic() {
        assert_eq!(
            arith(BinOp::Div, &Value::F64(7.0), &Value::I64(2)),
            Value::F64(3.5)
        );
        assert_eq!(
            arith(BinOp::Div, &Value::F64(1.0), &Value::F64(0.0)),
            Value::Null
        );
        assert_eq!(
            arith(BinOp::Mod, &Value::F64(7.5), &Value::I64(2)),
            Value::F64(1.0)
        );
    }

    #[test]
    fn time_and_duration_arithmetic() {
        let d = 86_400_000_000_000i64;
        assert_eq!(
            arith(BinOp::Sub, &Value::Time(10 * d), &Value::Dur(d)),
            Value::Time(9 * d)
        );
        assert_eq!(
            arith(BinOp::Add, &Value::Dur(d), &Value::Time(d)),
            Value::Time(2 * d)
        );
        assert_eq!(
            arith(BinOp::Sub, &Value::Time(3 * d), &Value::Time(d)),
            Value::Dur(2 * d)
        );
        assert_eq!(
            arith(BinOp::Mul, &Value::Dur(d), &Value::I64(7)),
            Value::Dur(7 * d)
        );
        assert_eq!(
            arith(BinOp::Div, &Value::Dur(d), &Value::I64(2)),
            Value::Dur(d / 2)
        );
        assert_eq!(
            arith(BinOp::Div, &Value::Dur(d), &Value::I64(0)),
            Value::Null
        );
        assert_eq!(
            arith(BinOp::Add, &Value::Time(i64::MAX), &Value::Dur(1)),
            Value::Null
        );
        assert_eq!(neg(&Value::Dur(5)), Value::Dur(-5));
    }

    #[test]
    fn float_text_round_trips() {
        assert_eq!(float_text(1.0), "1.0");
        assert_eq!(float_text(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(float_text(1e20), "1e20");
    }

    #[test]
    fn casts() {
        assert_eq!(cast(&Value::from(" 42 "), CastTy::Int), Value::I64(42));
        assert_eq!(cast(&Value::from("-7"), CastTy::Int), Value::I64(-7));
        assert_eq!(cast(&Value::from("3.9"), CastTy::Int), Value::I64(3));
        assert_eq!(cast(&Value::from("abc"), CastTy::Int), Value::Null);
        assert_eq!(cast(&Value::from(""), CastTy::Int), Value::Null);
        assert_eq!(cast(&Value::from("1e3"), CastTy::Float), Value::F64(1000.0));
        assert_eq!(cast(&Value::from("inf"), CastTy::Float), Value::Null);
        assert_eq!(cast(&Value::F64(-3.9), CastTy::Int), Value::I64(-3));
        assert_eq!(cast(&Value::I64(5), CastTy::Text), Value::from("5"));
        assert_eq!(cast(&Value::F64(5.0), CastTy::Text), Value::from("5.0"));
        assert_eq!(cast(&Value::from("yes"), CastTy::Bool), Value::Bool(true));
        assert_eq!(cast(&Value::I64(0), CastTy::Bool), Value::Bool(false));
        assert_eq!(cast(&Value::Absent, CastTy::Text), Value::Null);
        assert_eq!(
            cast(&Value::U64(u64::MAX), CastTy::Int),
            Value::U64(u64::MAX)
        );
    }

    #[test]
    fn concat_renders_values() {
        assert_eq!(concat(&Value::from("a"), &Value::I64(1)), Value::from("a1"));
        assert_eq!(concat(&Value::from("a"), &Value::Null), Value::Null);
        assert_eq!(
            concat(&Value::Bool(true), &Value::F64(0.5)),
            Value::from("true0.5")
        );
    }

    #[test]
    fn keys_follow_sql_equality() {
        assert_eq!(key(&Value::I64(1)), key(&Value::U64(1)));
        assert_eq!(key(&Value::I64(1)), key(&Value::F64(1.0)));
        assert_ne!(key(&Value::F64(1.5)), key(&Value::I64(1)));
        assert_eq!(key(&Value::Null), key(&Value::Absent));
        assert_eq!(key(&Value::from("a")), key(&Value::Bytes(b"a"[..].into())));
        assert_eq!(key(&Value::F64(-0.0)), key(&Value::I64(0)));
    }

    #[test]
    fn tri_logic() {
        assert_eq!(Tri::Unknown.negate(), Tri::Unknown);
        assert_eq!(Tri::of(&Value::I64(1)), Tri::Unknown);
        assert_eq!(Tri::True.value(), Value::Bool(true));
    }
}
