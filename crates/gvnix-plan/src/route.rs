//! Routing (`--out_<Port>[+]=<cond>`, `--err_<Port>[+]=<cond>`; 02 §6, C4.1). Rules are tested
//! in command-line order. A plain rule takes the row (first match wins, `RouteMode::First`);
//! a copy rule (`+=`, owner's decision 2026-11-14) sends a copy and lets the row go on. A row
//! no plain rule takes goes to the default port (`out`, or `err` for error records). An
//! ABSENT or NULL field makes a condition unknown, which does not match.

use crate::query::{Origin, QueryError};
use gvnix_core::{PlatformSet, Schema, Value};
use gvnix_sql::{BExpr, Env, FunctionRegistry, Scope, SqlError, bind_predicate, parse_fragment};
use std::sync::Arc;

/// One rule as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteCond {
    pub port: String,
    pub cond: String,
    pub copy: bool,
}

impl RouteCond {
    /// `--out_Big='size > 1M'` / `--err_Perm+='…'`, for messages.
    pub fn flag(&self, err: bool) -> String {
        format!(
            "--{}_{}{}",
            if err { "err" } else { "out" },
            self.port,
            if self.copy { "+" } else { "" }
        )
    }

    /// The fields the condition reads (pushdown: they must be computed).
    pub fn fields(&self) -> Vec<String> {
        parse_fragment(&format!("WHERE {}", self.cond))
            .ok()
            .and_then(|q| q.filter)
            .map(|e| e.fields())
            .unwrap_or_default()
    }
}

/// Rules bound to a schema.
#[derive(Clone)]
pub struct Router {
    rules: Vec<(usize, bool, BExpr)>,
    env: Env,
}

impl std::fmt::Debug for Router {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Router")
            .field("rules", &self.rules.len())
            .finish()
    }
}

impl Router {
    /// Parses and binds each condition over `schema`; `port` maps a rule's port name to the
    /// index the caller writes to. A condition that does not parse, names an unknown field or
    /// is not a boolean is a plan-time error naming the flag and the column.
    pub fn compile(
        rules: &[RouteCond],
        err: bool,
        port: impl Fn(&str) -> usize,
        schema: &Arc<Schema>,
        registry: &FunctionRegistry,
        platform: PlatformSet,
        env: Env,
    ) -> Result<Router, QueryError> {
        let scope = Scope {
            schema,
            registry,
            platform,
        };
        let mut out = Vec::new();
        for r in rules {
            let origin = Origin::Route(r.flag(err), r.cond.clone());
            let fail = |mut e: SqlError| {
                // positions are in `WHERE <cond>`: make them positions in the condition
                if e.pos.line == 1 && e.pos.col > 6 {
                    e.pos.col -= 6;
                }
                QueryError {
                    origin: origin.clone(),
                    err: e,
                }
            };
            let q = parse_fragment(&format!("WHERE {}", r.cond)).map_err(fail)?;
            let only_where = gvnix_sql::ast::Query {
                source: q.source.clone(),
                filter: q.filter.clone(),
                ..Default::default()
            } == q;
            let Some(cond) = q.filter.filter(|_| only_where) else {
                return Err(QueryError {
                    origin,
                    err: SqlError {
                        message: "a route condition is one boolean expression".into(),
                        pos: gvnix_sql::ast::Pos::NONE,
                    },
                });
            };
            let b = bind_predicate(&cond, &scope).map_err(fail)?;
            out.push((port(&r.port), r.copy, b));
        }
        Ok(Router { rules: out, env })
    }

    /// Routes one row: pushes the port of every matching copy rule (in order) to `copies`
    /// and returns the port of the first matching plain rule, or `None` for the default.
    pub fn route(&self, row: &[Value], copies: &mut Vec<usize>) -> Option<usize> {
        for (port, copy, cond) in &self.rules {
            if cond.test(row, &self.env) {
                if *copy {
                    copies.push(*port);
                } else {
                    return Some(*port);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_core::{FieldCost, FieldDef, LogicalType, SchemaId};

    fn schema() -> Arc<Schema> {
        Arc::new(Schema::new(
            SchemaId::new("t", "1"),
            vec![
                FieldDef::new("name", LogicalType::Str, FieldCost::Free, "n"),
                FieldDef::new("size", LogicalType::U64, FieldCost::Free, "s"),
            ],
        ))
    }

    fn rule(p: &str, c: &str, copy: bool) -> RouteCond {
        RouteCond {
            port: p.into(),
            cond: c.into(),
            copy,
        }
    }

    fn router(rules: &[RouteCond]) -> Router {
        let names: Vec<String> = rules.iter().map(|r| r.port.clone()).collect();
        Router::compile(
            rules,
            false,
            |p| names.iter().position(|n| n == p).unwrap(),
            &schema(),
            FunctionRegistry::builtin(),
            PlatformSet::current(),
            Env::new(0),
        )
        .unwrap()
    }

    fn row(name: &str, size: Option<u64>) -> Vec<Value> {
        vec![
            Value::Str(name.into()),
            size.map_or(Value::Null, Value::U64),
        ]
    }

    #[test]
    fn first_match_wins_copies_go_on() {
        let r = router(&[
            rule("All", "TRUE", true),
            rule("Big", "size > 10", false),
            rule("Logs", "name LIKE '%.log'", false),
            rule("Late", "size > 0", true),
        ]);
        let mut c = Vec::new();
        assert_eq!(r.route(&row("a.log", Some(20)), &mut c), Some(1));
        assert_eq!(c, [0]);
        c.clear();
        assert_eq!(r.route(&row("a.log", Some(5)), &mut c), Some(2));
        assert_eq!(c, [0]);
        c.clear();
        assert_eq!(r.route(&row("a.txt", Some(5)), &mut c), None);
        assert_eq!(c, [0, 3]);
        c.clear();
        // NULL makes `size > 0` unknown: no match, the row falls through
        assert_eq!(r.route(&row("a.txt", None), &mut c), None);
        assert_eq!(c, [0]);
    }

    /// Property: every row goes to exactly one terminal port (a plain rule or the default),
    /// plus one copy per matching copy rule (03 C4.1).
    #[test]
    fn every_row_has_exactly_one_terminal_port() {
        let r = router(&[
            rule("A", "size % 2 = 0", false),
            rule("C", "size % 3 = 0", true),
            rule("B", "size % 5 = 0", false),
        ]);
        for n in 0..300u64 {
            let mut c = Vec::new();
            let t = r.route(&row("x", Some(n)), &mut c);
            let want = if n % 2 == 0 {
                Some(0)
            } else if n % 5 == 0 {
                Some(2)
            } else {
                None
            };
            assert_eq!(t, want, "{n}");
            let copied = n % 3 == 0 && n % 2 != 0;
            assert_eq!(c, if copied { vec![1] } else { vec![] }, "{n}");
        }
    }

    #[test]
    fn plan_time_errors_name_the_flag_and_column() {
        let e = Router::compile(
            &[rule("Big", "sise > 1", false)],
            false,
            |_| 0,
            &schema(),
            FunctionRegistry::builtin(),
            PlatformSet::current(),
            Env::new(0),
        )
        .unwrap_err()
        .to_string();
        assert_eq!(
            e,
            "--out_Big='sise > 1': column 1: unknown field 'sise' (fields: name, size)"
        );
        let e = Router::compile(
            &[rule("X", "size > 1 ORDER BY name", true)],
            true,
            |_| 0,
            &schema(),
            FunctionRegistry::builtin(),
            PlatformSet::current(),
            Env::new(0),
        )
        .unwrap_err()
        .to_string();
        assert!(e.starts_with("--err_X+='size > 1 ORDER BY name': "), "{e}");
        assert_eq!(
            rule("Big", "size > 1M AND name = 'x'", false).fields(),
            ["size", "name"]
        );
    }
}
