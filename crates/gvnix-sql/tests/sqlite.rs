//! Differential test against SQLite (C3.3): random well-typed expressions over integers,
//! text and NULLs, in the subset where gvnix means what SQLite means. Each expression is
//! printed as SQL, parsed back by `parse_fragment`, bound, and evaluated on every row;
//! SQLite evaluates the same text on the same rows.
//!
//! Outside the subset on purpose: floats (text rendering), case folding beyond ASCII,
//! integer overflow, and `LIKE` without `case_sensitive_like` (SQLite folds ASCII case by
//! default; gvnix's `LIKE` is case-sensitive, as in PostgreSQL and DuckDB).
//!
//! `GVNIX_SQLITE_CASES=<n>` and `GVNIX_SQLITE_SEED=<s>` change the run.

use gvnix_core::{FieldCost, FieldDef, LogicalType, Schema, SchemaId, Value};
use gvnix_sql::ast::{BinOp, Expr, SelectItem, UnOp};
use gvnix_sql::{Env, Scope, bind, parse_fragment};
use rusqlite::Connection;
use rusqlite::types::Value as SqlValue;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum K {
    Int,
    Text,
    Bool,
}

fn call(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        name: name.into(),
        args,
        star: false,
        distinct: false,
        pos: Default::default(),
    }
}

fn gen_expr(r: &mut Rng, k: K, depth: u32) -> Expr {
    let leaf = depth == 0 || r.below(4) == 0;
    match k {
        K::Int => {
            if leaf {
                return match r.below(4) {
                    0 => Expr::field("a"),
                    1 => Expr::field("b"),
                    2 => Expr::lit(Value::Null),
                    _ => Expr::lit(r.below(41) as i64 - 20),
                };
            }
            let d = depth - 1;
            match r.below(10) {
                0..=4 => Expr::binary(
                    r.pick(&[BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Div, BinOp::Mod]),
                    gen_expr(r, K::Int, d),
                    gen_expr(r, K::Int, d),
                ),
                5 => Expr::Unary {
                    op: UnOp::Neg,
                    expr: Box::new(gen_expr(r, K::Int, d)),
                    pos: Default::default(),
                },
                6 => call("abs", vec![gen_expr(r, K::Int, d)]),
                7 => call(
                    r.pick(&["coalesce", "nullif", "ifnull"]),
                    vec![gen_expr(r, K::Int, d), gen_expr(r, K::Int, d)],
                ),
                8 => call("length", vec![gen_expr(r, K::Text, d)]),
                _ => Expr::Case {
                    operand: None,
                    whens: vec![(gen_expr(r, K::Bool, d), gen_expr(r, K::Int, d))],
                    otherwise: (r.below(2) == 0).then(|| Box::new(gen_expr(r, K::Int, d))),
                    pos: Default::default(),
                },
            }
        }
        K::Text => {
            if leaf {
                return match r.below(4) {
                    0 => Expr::field("s"),
                    1 => Expr::field("t"),
                    2 => Expr::lit(Value::Null),
                    _ => Expr::lit(r.pick(&["", "a", "ab", "B", "a b", " x ", "%", "_a"])),
                };
            }
            let d = depth - 1;
            match r.below(9) {
                0 | 1 => Expr::binary(
                    BinOp::Concat,
                    gen_expr(r, K::Text, d),
                    gen_expr(r, K::Text, d),
                ),
                2 => Expr::binary(
                    BinOp::Concat,
                    gen_expr(r, K::Text, d),
                    gen_expr(r, K::Int, d),
                ),
                3 => call(
                    r.pick(&["lower", "upper", "trim", "ltrim", "rtrim"]),
                    vec![gen_expr(r, K::Text, d)],
                ),
                4 => {
                    let mut args = vec![gen_expr(r, K::Text, d), gen_expr(r, K::Int, d)];
                    if r.below(2) == 0 {
                        args.push(gen_expr(r, K::Int, d));
                    }
                    call("substr", args)
                }
                5 => call(
                    "replace",
                    vec![
                        gen_expr(r, K::Text, d),
                        gen_expr(r, K::Text, d),
                        gen_expr(r, K::Text, d),
                    ],
                ),
                6 => call(
                    "coalesce",
                    vec![gen_expr(r, K::Text, d), gen_expr(r, K::Text, d)],
                ),
                7 => Expr::Case {
                    operand: Some(Box::new(gen_expr(r, K::Int, d))),
                    whens: vec![(gen_expr(r, K::Int, d), gen_expr(r, K::Text, d))],
                    otherwise: Some(Box::new(gen_expr(r, K::Text, d))),
                    pos: Default::default(),
                },
                _ => gen_expr(r, K::Text, 0),
            }
        }
        K::Bool => {
            let d = depth.saturating_sub(1);
            match r.below(if leaf { 4 } else { 11 }) {
                0 => Expr::binary(
                    r.pick(&[
                        BinOp::Eq,
                        BinOp::Ne,
                        BinOp::Lt,
                        BinOp::Le,
                        BinOp::Gt,
                        BinOp::Ge,
                    ]),
                    gen_expr(r, K::Int, d),
                    gen_expr(r, K::Int, d),
                ),
                1 => Expr::binary(
                    r.pick(&[BinOp::Eq, BinOp::Ne, BinOp::Lt, BinOp::Ge]),
                    gen_expr(r, K::Text, d),
                    gen_expr(r, K::Text, d),
                ),
                2 => Expr::IsNull {
                    expr: Box::new(if r.below(2) == 0 {
                        gen_expr(r, K::Int, d)
                    } else {
                        gen_expr(r, K::Text, d)
                    }),
                    negated: r.below(2) == 0,
                    pos: Default::default(),
                },
                3 => Expr::Like {
                    expr: Box::new(gen_expr(r, K::Text, d)),
                    pattern: Box::new(Expr::lit(
                        r.pick(&["%", "a%", "%b", "_", "a_", "%a%", "", "B%", "%_%"]),
                    )),
                    escape: None,
                    negated: r.below(3) == 0,
                    case_insensitive: false,
                    pos: Default::default(),
                },
                4 | 5 => Expr::binary(
                    r.pick(&[BinOp::And, BinOp::Or]),
                    gen_expr(r, K::Bool, d),
                    gen_expr(r, K::Bool, d),
                ),
                6 => Expr::Unary {
                    op: UnOp::Not,
                    expr: Box::new(gen_expr(r, K::Bool, d)),
                    pos: Default::default(),
                },
                7 => Expr::Between {
                    expr: Box::new(gen_expr(r, K::Int, d)),
                    low: Box::new(gen_expr(r, K::Int, d)),
                    high: Box::new(gen_expr(r, K::Int, d)),
                    negated: r.below(2) == 0,
                    pos: Default::default(),
                },
                8 => Expr::InList {
                    expr: Box::new(gen_expr(r, K::Int, d)),
                    list: (0..1 + r.below(3))
                        .map(|_| gen_expr(r, K::Int, d))
                        .collect(),
                    negated: r.below(2) == 0,
                    pos: Default::default(),
                },
                9 => Expr::IsBool {
                    expr: Box::new(gen_expr(r, K::Bool, d)),
                    value: r.below(2) == 0,
                    negated: r.below(2) == 0,
                    pos: Default::default(),
                },
                _ => Expr::lit(r.below(2) == 0),
            }
        }
    }
}

/// `(a, b, s, t)`
type Row = (
    Option<i64>,
    Option<i64>,
    Option<&'static str>,
    Option<&'static str>,
);

const ROWS: &[Row] = &[
    (Some(1), Some(2), Some("a"), Some("ab")),
    (Some(-3), Some(0), Some("B"), Some("")),
    (None, Some(5), None, Some("a b")),
    (Some(0), None, Some(" x "), None),
    (Some(7), Some(-7), Some("_a"), Some("%")),
    (Some(20), Some(3), Some("abba"), Some("ba")),
    (None, None, None, None),
];

fn schema() -> Schema {
    let f = |n: &str, t| FieldDef::new(n, t, FieldCost::Free, "t");
    Schema::new(
        SchemaId::new("test.sqlite", "1"),
        vec![
            f("a", LogicalType::I64),
            f("b", LogicalType::I64),
            f("s", LogicalType::Str),
            f("t", LogicalType::Str),
        ],
    )
}

fn ours(v: &Value) -> SqlValue {
    match v {
        Value::Null | Value::Absent => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(i64::from(*b)),
        Value::I64(n) => SqlValue::Integer(*n),
        Value::U64(n) => SqlValue::Integer(*n as i64),
        Value::F64(x) => SqlValue::Real(*x),
        Value::Str(s) => SqlValue::Text(s.to_string()),
        other => SqlValue::Text(format!("{other:?}")),
    }
}

#[test]
fn random_expressions_match_sqlite() {
    let n: usize = std::env::var("GVNIX_SQLITE_CASES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3000);
    let seed: u64 = std::env::var("GVNIX_SQLITE_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x5eed_u64);
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA case_sensitive_like = ON; CREATE TABLE t(a INTEGER, b INTEGER, s TEXT, t TEXT);",
    )
    .unwrap();
    for (a, b, s, t) in ROWS {
        db.execute(
            "INSERT INTO t VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![a, b, s, t],
        )
        .unwrap();
    }
    let sch = schema();
    let scope = Scope::new(&sch);
    let rows: Vec<Vec<Value>> = ROWS
        .iter()
        .map(|(a, b, s, t)| {
            vec![
                Value::from(*a),
                Value::from(*b),
                s.map_or(Value::Null, Value::from),
                t.map_or(Value::Null, Value::from),
            ]
        })
        .collect();
    let mut r = Rng(seed | 1);
    let mut fails = Vec::new();
    for _ in 0..n {
        let k = r.pick(&[K::Int, K::Text, K::Bool, K::Bool]);
        let e = gen_expr(&mut r, k, 3);
        let text = e.to_string();
        // our printer → our parser: the same expression
        let q = parse_fragment(&format!("SELECT {text}"))
            .unwrap_or_else(|err| panic!("{text}: does not parse back: {err}"));
        let Some(SelectItem::Expr { expr: back, .. }) = q.select.as_ref().and_then(|s| s.first())
        else {
            panic!("{text}: not one item");
        };
        // literal folding (`-(-6)` is `6`) may change the text once, then it is stable
        let once = back.to_string();
        let again = parse_fragment(&format!("SELECT {once}")).unwrap();
        let Some(SelectItem::Expr { expr: twice, .. }) =
            again.select.as_ref().and_then(|s| s.first())
        else {
            panic!("{once}: not one item");
        };
        assert_eq!(
            twice.to_string(),
            once,
            "printing is not stable (from {text})"
        );
        let b = bind(back, &scope).unwrap_or_else(|err| panic!("{text}: {err}"));
        let mut stmt = db
            .prepare(&format!("SELECT {text} FROM t ORDER BY rowid"))
            .unwrap();
        let theirs: Vec<SqlValue> = stmt
            .query_map([], |row| row.get::<_, SqlValue>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for (i, row) in rows.iter().enumerate() {
            let got = ours(&b.expr.eval(row, &Env::default()));
            if got != theirs[i] {
                fails.push(format!(
                    "{text}\n    row {i}: gvnix {got:?}, sqlite {:?}",
                    theirs[i]
                ));
                break;
            }
        }
        if fails.len() >= 20 {
            break;
        }
    }
    assert!(
        fails.is_empty(),
        "{} differ:\n{}",
        fails.len(),
        fails.join("\n")
    );
}
