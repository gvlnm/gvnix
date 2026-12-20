//! Plan-time types of expressions (02 §5: type errors are reported at plan time).

use gvnix_core::LogicalType;
use std::fmt;

/// The SQL-level type of an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Ty {
    /// The `NULL` literal: compatible with everything.
    Null,
    Bool,
    Int,
    Float,
    /// `Str`, `Bytes`, `Path` (byte-wise text).
    Text,
    Time,
    Dur,
    List,
    Map,
    /// Not known until run time (`json_get`, list elements): checked per value.
    Any,
}

impl Ty {
    pub fn of(t: LogicalType) -> Ty {
        match t {
            LogicalType::Bool => Ty::Bool,
            LogicalType::I64 | LogicalType::U64 | LogicalType::Mode => Ty::Int,
            LogicalType::F64 => Ty::Float,
            LogicalType::Str | LogicalType::Bytes | LogicalType::StrOrBytes | LogicalType::Path => {
                Ty::Text
            }
            LogicalType::Time => Ty::Time,
            LogicalType::Dur => Ty::Dur,
            LogicalType::List => Ty::List,
            LogicalType::Map => Ty::Map,
        }
    }

    /// The logical type of a computed output field of this type.
    pub fn logical(self) -> LogicalType {
        match self {
            Ty::Bool => LogicalType::Bool,
            Ty::Int => LogicalType::I64,
            Ty::Float => LogicalType::F64,
            Ty::Text | Ty::Null | Ty::Any => LogicalType::StrOrBytes,
            Ty::Time => LogicalType::Time,
            Ty::Dur => LogicalType::Dur,
            Ty::List => LogicalType::List,
            Ty::Map => LogicalType::Map,
        }
    }

    pub fn is_numeric(self) -> bool {
        matches!(self, Ty::Int | Ty::Float)
    }

    /// Unknown at plan time: `NULL` or `Any`.
    pub fn is_open(self) -> bool {
        matches!(self, Ty::Null | Ty::Any)
    }

    /// Whether values of the two types can be compared (`=`, `<`, `IN`, `BETWEEN`).
    pub fn comparable(self, other: Ty) -> bool {
        self.is_open()
            || other.is_open()
            || self == other
            || (self.is_numeric() && other.is_numeric())
    }

    /// The type of `CASE`/`coalesce` over branches of these types.
    pub fn unify(self, other: Ty) -> Option<Ty> {
        Some(match (self, other) {
            (Ty::Null, t) | (t, Ty::Null) => t,
            (a, b) if a == b => a,
            (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int) => Ty::Float,
            (Ty::Any, _) | (_, Ty::Any) => Ty::Any,
            _ => return None,
        })
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Ty::Null => "null",
            Ty::Bool => "boolean",
            Ty::Int => "integer",
            Ty::Float => "real",
            Ty::Text => "text",
            Ty::Time => "time",
            Ty::Dur => "duration",
            Ty::List => "list",
            Ty::Map => "map",
            Ty::Any => "any",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_types_map_to_sql_types() {
        assert_eq!(Ty::of(LogicalType::U64), Ty::Int);
        assert_eq!(Ty::of(LogicalType::Mode), Ty::Int);
        assert_eq!(Ty::of(LogicalType::Path), Ty::Text);
        assert_eq!(Ty::of(LogicalType::StrOrBytes), Ty::Text);
        assert_eq!(Ty::Int.logical(), LogicalType::I64);
    }

    #[test]
    fn comparability() {
        assert!(Ty::Int.comparable(Ty::Float));
        assert!(Ty::Null.comparable(Ty::Time));
        assert!(Ty::Any.comparable(Ty::Text));
        assert!(!Ty::Text.comparable(Ty::Int));
        assert!(!Ty::Time.comparable(Ty::Dur));
    }

    #[test]
    fn unification() {
        assert_eq!(Ty::Int.unify(Ty::Float), Some(Ty::Float));
        assert_eq!(Ty::Null.unify(Ty::Text), Some(Ty::Text));
        assert_eq!(Ty::Text.unify(Ty::Int), None);
    }
}
