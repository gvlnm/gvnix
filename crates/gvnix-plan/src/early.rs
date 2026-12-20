//! Predicate pushdown (02 §4, C3.2): the part of a stage's `WHERE` that the stage itself may
//! test *before* its expensive work, on fields it knows early (`wc`'s `file` before opening
//! the file, `ls`'s `name` before `stat`).
//!
//! The rule that keeps this safe: pushdown only **skips work**. The query stage after the
//! applet still applies the whole `WHERE`, so a stage that ignores its early filter, or
//! applies only part of it, prints the same rows. What a stage gains is not having to open,
//! read or `stat` what the query would throw away.
//!
//! Only the first `--sql` fragment's `WHERE` is a candidate (later fragments filter the
//! result of earlier ones, after their `LIMIT`/`GROUP BY`), and of it only the top-level
//! `AND` terms whose every field is one the stage declared early.

use crate::query::StageQuery;
use gvnix_core::{FieldId, PlatformSet, Schema, Value};
use gvnix_sql::ast::{BinOp, Expr};
use gvnix_sql::{BExpr, Env, FunctionRegistry, Scope, bind_predicate};
use std::sync::Arc;

/// The top-level `AND` terms of `e`, left to right (`a AND (b AND c)` → `a`, `b`, `c`).
pub fn conjuncts(e: &Expr) -> Vec<&Expr> {
    let mut out = Vec::new();
    fn walk<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
        match e {
            Expr::Binary {
                op: BinOp::And,
                l,
                r,
                ..
            } => {
                walk(l, out);
                walk(r, out);
            }
            _ => out.push(e),
        }
    }
    walk(e, &mut out);
    out
}

impl StageQuery {
    /// The terms of the first fragment's `WHERE` that read only `early` fields (and at
    /// least one field: a constant term is the query stage's business). Empty when there is
    /// no `WHERE` or nothing qualifies.
    pub fn early_terms(&self, early: &[&str]) -> Vec<Expr> {
        let Some((_, q)) = self.parts.first() else {
            return Vec::new();
        };
        let Some(w) = &q.filter else {
            return Vec::new();
        };
        conjuncts(w)
            .into_iter()
            .filter(|t| {
                let f = t.fields();
                !f.is_empty() && f.iter().all(|n| early.contains(&n.as_str()))
            })
            .cloned()
            .collect()
    }
}

/// A conjunction of pushed `WHERE` terms, bound to the stage's output schema: what
/// `StageIo::early_filter()` hands to `run()`.
#[derive(Clone)]
pub struct EarlyFilter {
    terms: Vec<BExpr>,
    texts: Vec<String>,
    width: usize,
    env: Env,
}

impl std::fmt::Debug for EarlyFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("EarlyFilter").field(&self.texts).finish()
    }
}

impl EarlyFilter {
    /// Binds `terms` over `schema`. A term that does not bind (an unknown field, a type
    /// error) is left out: the query stage compiles the whole `WHERE` and reports it there.
    /// `None` when no term is left.
    pub fn compile(
        terms: &[Expr],
        schema: &Arc<Schema>,
        registry: &FunctionRegistry,
        platform: PlatformSet,
        env: Env,
    ) -> Option<EarlyFilter> {
        let scope = Scope {
            schema,
            registry,
            platform,
        };
        let mut f = EarlyFilter {
            terms: Vec::new(),
            texts: Vec::new(),
            width: schema.fields.len(),
            env,
        };
        for t in terms {
            // a volatile term (`random() < 0.5`) stays in the query stage (02 §5.2)
            if let Ok(b) = bind_predicate(t, &scope)
                && !b.is_volatile()
            {
                f.terms.push(b);
                f.texts.push(t.to_string());
            }
        }
        (!f.terms.is_empty()).then_some(f)
    }

    /// The terms as SQL text (for `Requirements::filters`, messages and `explain`).
    pub fn texts(&self) -> &[String] {
        &self.texts
    }

    /// A row of the stage's schema with every field `Absent`; set the early fields with
    /// [`EarlyRow::set`], then ask [`EarlyFilter::keeps`].
    pub fn row(&self) -> EarlyRow {
        EarlyRow(vec![Value::Absent; self.width])
    }

    /// Whether every term is true for `row`. `false` means the query would drop the row
    /// whatever the other fields hold, so the stage may skip the work behind it. (Unknown,
    /// as SQL's NULL, also drops: `WHERE` keeps only true.)
    pub fn keeps(&self, row: &EarlyRow) -> bool {
        self.terms.iter().all(|t| t.test(&row.0, &self.env))
    }
}

/// How a column compares, for [`EarlyFilter::to_sql`]: SQLite orders a number before any
/// text, so a term is sent only when both sides are the same kind (else `mtime > '2024…'`
/// would be stricter in SQLite than in gvnix).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlKind {
    /// Integers, reals, times and durations (nanoseconds), booleans (0/1).
    Num,
    /// UTF-8 text compared byte for byte (SQLite's BINARY collation).
    Text,
}

impl EarlyFilter {
    /// The pushed terms as a SQLite `WHERE` over a store's columns (api-0.111): `column`
    /// names a field's column and its kind, or `None` for a field the store cannot filter
    /// on. Each term is translated exactly or left out; inside a term, an `AND` side that
    /// does not translate is dropped (looser), while `OR`, `NOT` and `NOT IN` need every
    /// part exact. So the result is never stricter than the query: a read with it returns
    /// every row the query keeps. `None` when nothing translates.
    pub fn to_sql(
        &self,
        column: &dyn Fn(FieldId) -> Option<(String, SqlKind)>,
    ) -> Option<gvnix_store::snapshot::PushedWhere> {
        let mut parts = Vec::new();
        let mut params = Vec::new();
        for t in &self.terms {
            if let Some(x) = sql_of(t, column, &self.env) {
                parts.push(format!("({})", x.sql));
                params.extend(x.params);
            }
        }
        (!parts.is_empty()).then(|| gvnix_store::snapshot::PushedWhere {
            sql: parts.join(" AND "),
            params,
        })
    }
}

/// One translated expression: its SQL, its parameters in order, whether it means exactly
/// what gvnix means (`false`: looser), and its kind when it is a value.
struct Sql {
    sql: String,
    params: Vec<Value>,
    exact: bool,
    kind: Option<SqlKind>,
}

fn const_kind(v: &Value) -> Option<SqlKind> {
    match v {
        Value::Bool(_) | Value::I64(_) | Value::F64(_) | Value::Time(_) | Value::Dur(_) => {
            Some(SqlKind::Num)
        }
        Value::U64(n) if i64::try_from(*n).is_ok() => Some(SqlKind::Num),
        Value::Str(_) => Some(SqlKind::Text),
        _ => None,
    }
}

fn sql_of(
    e: &BExpr,
    column: &dyn Fn(FieldId) -> Option<(String, SqlKind)>,
    env: &Env,
) -> Option<Sql> {
    // a part with no field (`now() - 7d`, `1024 * 1024`) is computed here and sent as a value
    if e.field_ids().is_empty() {
        if e.is_volatile() {
            return None;
        }
        let v = e.eval(&[], env);
        let kind = const_kind(&v)?;
        return Some(Sql {
            sql: "?".into(),
            params: vec![v],
            exact: true,
            kind: Some(kind),
        });
    }
    let bool_of = |sql: String, params: Vec<Value>, exact: bool| Sql {
        sql,
        params,
        exact,
        kind: None,
    };
    match e {
        BExpr::Field(id) => {
            let (name, kind) = column(*id)?;
            Some(Sql {
                sql: name,
                params: Vec::new(),
                exact: true,
                kind: Some(kind),
            })
        }
        BExpr::Cmp(op, l, r)
            if matches!(
                op,
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
            ) =>
        {
            let (a, b) = (sql_of(l, column, env)?, sql_of(r, column, env)?);
            if a.kind.is_none() || a.kind != b.kind {
                return None;
            }
            let mut p = a.params;
            p.extend(b.params);
            Some(bool_of(
                format!("{} {} {}", a.sql, op.symbol(), b.sql),
                p,
                a.exact && b.exact,
            ))
        }
        BExpr::And(l, r) => match (sql_of(l, column, env), sql_of(r, column, env)) {
            (Some(a), Some(b)) if a.kind.is_none() && b.kind.is_none() => {
                let mut p = a.params;
                p.extend(b.params);
                Some(bool_of(
                    format!("({}) AND ({})", a.sql, b.sql),
                    p,
                    a.exact && b.exact,
                ))
            }
            // one side alone is a looser filter than both
            (Some(a), _) | (_, Some(a)) if a.kind.is_none() => {
                Some(bool_of(a.sql, a.params, false))
            }
            _ => None,
        },
        BExpr::Or(l, r) => {
            let (a, b) = (sql_of(l, column, env)?, sql_of(r, column, env)?);
            if a.kind.is_some() || b.kind.is_some() {
                return None;
            }
            let mut p = a.params;
            p.extend(b.params);
            Some(bool_of(
                format!("({}) OR ({})", a.sql, b.sql),
                p,
                a.exact && b.exact,
            ))
        }
        BExpr::Not(x) => {
            let a = sql_of(x, column, env)?;
            // NOT of a looser filter would be stricter
            (a.exact && a.kind.is_none())
                .then(|| bool_of(format!("NOT ({})", a.sql), a.params, true))
        }
        BExpr::IsNull { expr, negated } => {
            let a = sql_of(expr, column, env)?;
            a.kind?;
            let not = if *negated { "NOT " } else { "" };
            Some(bool_of(
                format!("{} IS {not}NULL", a.sql),
                a.params,
                a.exact,
            ))
        }
        BExpr::InList {
            expr,
            list,
            negated,
        } => {
            let a = sql_of(expr, column, env)?;
            if a.kind.is_none() || list.is_empty() {
                return None;
            }
            let mut items = Vec::new();
            let mut p = a.params;
            let mut exact = a.exact;
            for i in list {
                let x = sql_of(i, column, env)?;
                if x.kind != a.kind {
                    return None;
                }
                exact &= x.exact;
                items.push(x.sql);
                p.extend(x.params);
            }
            if *negated && !exact {
                return None;
            }
            let not = if *negated { "NOT " } else { "" };
            Some(bool_of(
                format!("{} {not}IN ({})", a.sql, items.join(", ")),
                p,
                exact,
            ))
        }
        _ => None,
    }
}

/// A partial row for [`EarlyFilter::keeps`].
#[derive(Clone, Debug)]
pub struct EarlyRow(Vec<Value>);

impl EarlyRow {
    pub fn set(mut self, id: FieldId, v: impl Into<Value>) -> EarlyRow {
        if let Some(slot) = self.0.get_mut(id as usize) {
            *slot = v.into();
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_core::{FieldCost, FieldDef, LogicalType, SchemaId};

    fn schema() -> Arc<Schema> {
        let f = |n: &str, ty, cost| FieldDef::new(n, ty, cost, "");
        Arc::new(Schema::new(
            SchemaId::new("test.early", "1"),
            vec![
                f("file", LogicalType::Path, FieldCost::Free),
                f("lines", LogicalType::U64, FieldCost::Expensive),
                f("is_total", LogicalType::Bool, FieldCost::Free),
            ],
        ))
    }

    fn q(sql: &str) -> StageQuery {
        StageQuery::parse(&[sql.to_string()], &[]).expect("parse")
    }

    fn filter(sql: &str, early: &[&str]) -> Option<EarlyFilter> {
        let terms = q(sql).early_terms(early);
        EarlyFilter::compile(
            &terms,
            &schema(),
            FunctionRegistry::builtin(),
            PlatformSet::current(),
            Env::new(0),
        )
    }

    #[test]
    fn volatile_terms_are_never_pushed() {
        // `random()` stays in the query stage (02 §5.2): the producer would draw in a
        // different order, and a seeded run would no longer repeat
        let f = filter("WHERE file LIKE 'a%' AND random() < 0.5", &["file"]).unwrap();
        assert_eq!(f.texts(), ["file LIKE 'a%'"]);
        assert!(filter("WHERE length(file) > random_int(0, 3)", &["file"]).is_none());
    }

    #[test]
    fn only_and_terms_on_early_fields_are_pushed() {
        let t = |sql: &str| {
            q(sql)
                .early_terms(&["file"])
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(t("WHERE file LIKE 'a%'"), ["file LIKE 'a%'"]);
        // the term on a late field stays with the query stage
        assert_eq!(t("WHERE file LIKE 'a%' AND lines > 3"), ["file LIKE 'a%'"]);
        assert_eq!(
            t("WHERE (file = 'x' AND lines > 1) AND file <> 'y'"),
            ["file = 'x'", "file <> 'y'"]
        );
        // an OR that reaches a late field cannot be split
        assert!(t("WHERE file LIKE 'a%' OR lines > 3").is_empty());
        // a term with no field at all is not this stage's to test
        assert!(t("WHERE 1 = 1").is_empty());
        // no WHERE, or WHERE only in a later fragment (it filters the earlier result)
        assert!(t("ORDER BY file").is_empty());
        let two =
            StageQuery::parse(&["LIMIT 1".into(), "WHERE file = 'a'".into()], &[]).expect("parse");
        assert!(two.early_terms(&["file"]).is_empty());
    }

    #[test]
    fn keeps_is_true_only_when_every_term_is() {
        let f = filter("WHERE file LIKE 'a%' AND file <> 'ab'", &["file"]).expect("filter");
        let row = |s: &str| f.row().set(0, Value::from(s));
        assert!(f.keeps(&row("a.txt")));
        assert!(!f.keeps(&row("b.txt")));
        assert!(!f.keeps(&row("ab")));
        // a NULL name (wc's total row) is unknown, and unknown is not kept
        assert!(!f.keeps(&f.row().set(0, Value::Null)));
    }

    #[test]
    fn a_term_that_does_not_bind_is_left_to_the_query_stage() {
        // `nope` is no field: the query stage reports it; here it simply is not pushed
        assert!(filter("WHERE nope = 1", &["nope"]).is_none());
        let f = filter("WHERE file = 'a' AND nope = 1", &["file", "nope"]).expect("filter");
        assert_eq!(f.texts(), ["file = 'a'"]);
    }

    fn col(id: FieldId) -> Option<(String, SqlKind)> {
        match id {
            1 => Some(("\"lines\"".into(), SqlKind::Num)),
            2 => Some(("\"is_total\"".into(), SqlKind::Num)),
            _ => None, // `file`: a path, not a plain column
        }
    }

    fn pushed(sql: &str) -> Option<(String, Vec<Value>)> {
        filter(sql, &["file", "lines", "is_total"])?
            .to_sql(&col)
            .map(|w| (w.sql, w.params))
    }

    /// api-0.111: what is sent to SQLite, and what is not.
    #[test]
    fn to_sql_translates_exactly_or_leaves_out() {
        assert_eq!(
            pushed("WHERE lines > 3"),
            Some(("(\"lines\" > ?)".into(), vec![Value::I64(3)]))
        );
        // a constant part is computed first
        assert_eq!(
            pushed("WHERE lines >= 2 * 3").unwrap().1,
            vec![Value::I64(6)]
        );
        // the term on an unmapped field stays with the query; the other one goes
        assert_eq!(
            pushed("WHERE lines > 3 AND file = 'x'").unwrap().0,
            "(\"lines\" > ?)"
        );
        // OR needs both sides
        assert_eq!(pushed("WHERE lines > 3 OR file = 'x'"), None);
        assert!(pushed("WHERE lines > 3 OR lines < 1").is_some());
        // NOT of an exact term goes; NOT of a loosened one would be stricter: never
        assert!(pushed("WHERE NOT (lines > 3)").is_some());
        assert_eq!(pushed("WHERE NOT (lines > 3 AND file = 'x')"), None);
        // IN, NOT IN, IS NULL
        assert_eq!(
            pushed("WHERE lines IN (1, 2)"),
            Some((
                "(\"lines\" IN (?, ?))".into(),
                vec![Value::I64(1), Value::I64(2)]
            ))
        );
        assert!(pushed("WHERE lines NOT IN (1, 2)").is_some());
        assert!(pushed("WHERE lines IS NOT NULL").is_some());
        // different kinds never compare in SQLite: left out
        assert_eq!(pushed("WHERE lines > 'abc'"), None);
        // nothing that translates: no WHERE at all
        assert_eq!(pushed("WHERE file LIKE 'a%'"), None);
    }
}
