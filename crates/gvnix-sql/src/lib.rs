//! SQL fragments (02 §5, C3.3/C3.4/C3.10): `--sql` and route conditions.
//!
//! - [`parse_fragment`] / [`parse_condition`]: text → [`ast::Query`] / [`ast::Expr`]
//!   (the `sqlparser` crate, generic dialect; the `FROM` is implicit).
//! - [`bind`] / [`bind_predicate`]: an expression resolved against a [`Schema`] in a
//!   [`Scope`] — unknown fields, fields this stage does not compute, fields the platform
//!   never has, and type mismatches are plan-time errors with a position.
//! - [`BExpr::eval`]: one row, three-valued logic.
//! - [`FunctionRegistry`]: every scalar, aggregate and table function.
//!
//! Semantics, where SQL dialects differ:
//! - `LIKE` is case-sensitive and has no default escape character; `ILIKE` folds case.
//! - `/` on two integers truncates; division or `%` by zero is `NULL`; integer overflow
//!   gives a float (SQLite).
//! - `ORDER BY` puts unknown values last for `ASC` and first for `DESC` (DuckDB,
//!   PostgreSQL).
//! - A double-quoted name that is no field is a string (SQLite), so `name LIKE "%.log"`
//!   works.
//! - `IS NULL` holds for `Null` and `Absent`; `IS ABSENT` only for fields not computed.
//! - Text compared with a time is read as a timestamp (UTC when no offset is written).

pub mod ast;
mod bind;
pub mod func;
pub mod generate;
mod like;
pub mod literal;
mod parse;
pub mod pattern;
pub mod split;
pub mod timetext;
mod types;
pub mod value_ops;

pub use ast::{Expr, Pos, Query};
pub use bind::{BExpr, Bound, Scope, bind, bind_predicate};
pub use func::{Accumulator, AggFn, Env, FnInfo, FunctionRegistry, ScalarFn, TableFn};
pub use gvnix_core::Schema;
pub use parse::{TableSource, parse_condition, parse_fragment, split_table_source};
pub use types::Ty;

/// A fragment error: the message and where in the fragment it is (`Pos::NONE` when the
/// fragment as a whole is at fault).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlError {
    pub message: String,
    pub pos: Pos,
}

impl std::fmt::Display for SqlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.pos {
            p if p.is_none() => f.write_str(&self.message),
            Pos { line: 1, col } => write!(f, "column {col}: {}", self.message),
            Pos { line, col } => write!(f, "line {line}, column {col}: {}", self.message),
        }
    }
}

impl std::error::Error for SqlError {}

/// The value of a constant expression (a table function's argument, `gvnix sql`): any
/// expression without fields or volatile calls, `1e12`, `2 * 3`, `abs(-4)`.
pub fn eval_const(text: &str) -> Result<gvnix_core::Value, SqlError> {
    let q = parse_fragment(&format!("SELECT {text}"))?;
    let item = match q.select.as_deref() {
        Some([ast::SelectItem::Expr { expr, .. }]) => expr.clone(),
        _ => {
            return Err(SqlError {
                message: format!("'{text}' is not one value"),
                pos: Pos::NONE,
            });
        }
    };
    let empty = Schema::new(gvnix_core::SchemaId::new("gvnix.const", "1"), Vec::new());
    let b = bind(&item, &Scope::new(&empty))?;
    if !b.expr.is_constant() {
        return Err(SqlError {
            message: format!("'{text}' must be a constant"),
            pos: Pos::NONE,
        });
    }
    Ok(b.expr.eval(&[], &Env::new(0)))
}
