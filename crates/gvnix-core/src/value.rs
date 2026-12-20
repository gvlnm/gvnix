use std::sync::Arc;

/// A single field value (02 §2.1). The variant set is closed.
///
/// `Absent` (not computed: the arguments or pushdown did not ask for it) and `Null`
/// (computed, no value) are deliberately different. In SQL comparisons both behave like
/// SQL `NULL`.
#[derive(Clone, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum Value {
    #[default]
    Absent,
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(Arc<str>),
    /// Non-UTF-8 data, e.g. raw file names on Unix. Never lossy-convert.
    Bytes(Arc<[u8]>),
    /// Nanoseconds since the Unix epoch, UTC.
    Time(i64),
    /// Nanoseconds.
    Dur(i64),
    List(Vec<Value>),
    Map(Vec<(crate::FieldId, Value)>),
}

impl Value {
    pub fn is_absent(&self) -> bool {
        matches!(self, Value::Absent)
    }

    /// `Absent` or `Null`: both are "unknown" in SQL three-valued logic.
    pub fn is_unknown(&self) -> bool {
        matches!(self, Value::Absent | Value::Null)
    }

    /// `Str` when `b` is valid UTF-8, `Bytes` otherwise (the `StrOrBytes`/`Path` rule).
    pub fn from_bytes(b: &[u8]) -> Value {
        match std::str::from_utf8(b) {
            Ok(s) => Value::Str(s.into()),
            Err(_) => Value::Bytes(b.into()),
        }
    }

    /// The raw bytes of a `Str` or `Bytes` value.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Str(s) => Some(s.as_bytes()),
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match *self {
            Value::U64(v) => Some(v),
            Value::I64(v) => u64::try_from(v).ok(),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Value::I64(v) => Some(v),
            Value::U64(v) => i64::try_from(v).ok(),
            _ => None,
        }
    }
}

/// The text of a float everywhere gvnix writes one (the text boundary, `CAST`, `||`): the
/// shortest form that reads back to the same value, with `.0` on an integral value and an
/// exponent at the extremes (`2.0`, `0.30000000000000004`, `1e20`, `1.5e-7`, `NaN`, `inf`).
pub fn float_text(x: f64) -> String {
    format!("{x:?}")
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::I64(v)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::I64(v.into())
    }
}
impl From<u64> for Value {
    fn from(v: u64) -> Self {
        Value::U64(v)
    }
}
impl From<u32> for Value {
    fn from(v: u32) -> Self {
        Value::U64(v.into())
    }
}
impl From<usize> for Value {
    fn from(v: usize) -> Self {
        Value::U64(v as u64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::F64(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Str(v.into())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Str(v.into())
    }
}
impl From<&[u8]> for Value {
    fn from(v: &[u8]) -> Self {
        Value::from_bytes(v)
    }
}
impl From<&std::ffi::OsStr> for Value {
    fn from(v: &std::ffi::OsStr) -> Self {
        Value::from_bytes(v.as_encoded_bytes())
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    /// `None` is `Null` (computed, no value), never `Absent`.
    fn from(v: Option<T>) -> Self {
        v.map_or(Value::Null, Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_is_not_null() {
        assert_ne!(Value::Absent, Value::Null);
        assert!(Value::default().is_absent());
        assert!(!Value::Null.is_absent());
        assert!(Value::Null.is_unknown() && Value::Absent.is_unknown());
        assert!(!Value::U64(0).is_unknown());
    }

    #[test]
    fn none_is_null_not_absent() {
        assert_eq!(Value::from(None::<u64>), Value::Null);
        assert_eq!(Value::from(Some(3u64)), Value::U64(3));
    }

    #[test]
    fn bytes_stay_bytes_when_not_utf8() {
        assert_eq!(Value::from_bytes(b"abc"), Value::Str("abc".into()));
        let v = Value::from_bytes(b"a\xffb");
        assert_eq!(v, Value::Bytes(Arc::from(&b"a\xffb"[..])));
        assert_eq!(v.as_bytes(), Some(&b"a\xffb"[..]));
    }

    #[test]
    fn float_text_is_shortest_round_trip() {
        assert_eq!(float_text(2.0), "2.0");
        assert_eq!(float_text(0.5), "0.5");
        assert_eq!(float_text(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(float_text(1e20), "1e20");
        assert_eq!(float_text(1.5e-7), "1.5e-7");
        assert_eq!(float_text(-0.0), "-0.0");
        assert_eq!(float_text(f64::NAN), "NaN");
        assert_eq!(float_text(f64::INFINITY), "inf");
        for x in [1.0 / 3.0, 123456.789, 1e-300, 4.9e-324] {
            assert_eq!(float_text(x).parse::<f64>().unwrap(), x);
        }
    }

    #[test]
    fn integer_views() {
        assert_eq!(Value::I64(-1).as_u64(), None);
        assert_eq!(Value::U64(5).as_i64(), Some(5));
        assert_eq!(Value::Str("x".into()).as_u64(), None);
    }

    #[test]
    fn serde_round_trip() {
        let v = Value::List(vec![
            Value::Absent,
            Value::Null,
            Value::Str("é".into()),
            Value::Bytes(Arc::from(&b"\xff"[..])),
            Value::Map(vec![(1, Value::Time(-5))]),
        ]);
        let j = serde_json::to_string(&v).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&j).unwrap(), v);
    }
}
