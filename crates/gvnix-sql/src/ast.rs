//! The fragment AST (02 §5): what `--sql` and route conditions say, before names are
//! resolved. Serializable, because it is part of the logical plan (02 §4: the plan is
//! `serde`-serializable from day one).

use gvnix_core::Value;
use std::fmt;

/// A position in the fragment text: 1-based line and column (characters). `0:0` marks
/// something the core inserted (the implicit `FROM`, `SELECT *`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

impl Pos {
    pub const NONE: Pos = Pos { line: 0, col: 0 };

    pub fn new(line: u64, col: u64) -> Pos {
        Pos {
            line: u32::try_from(line).unwrap_or(u32::MAX),
            col: u32::try_from(col).unwrap_or(u32::MAX),
        }
    }

    pub fn is_none(self) -> bool {
        self.line == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum UnOp {
    Not,
    Neg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BinOp {
    And,
    Or,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    /// `||`
    Concat,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::And => "AND",
            BinOp::Or => "OR",
            BinOp::Eq => "=",
            BinOp::Ne => "<>",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Concat => "||",
        }
    }

    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        )
    }

    /// Binding strength for printing (higher binds tighter).
    fn prec(self) -> u8 {
        match self {
            BinOp::Or => 1,
            BinOp::And => 2,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 4,
            BinOp::Add | BinOp::Sub => 6,
            // sqlparser: `||` binds as `* / %` (SQLite binds it tighter; PostgreSQL looser),
            // so the printer parenthesises wherever the two meet.
            BinOp::Concat | BinOp::Mul | BinOp::Div | BinOp::Mod => 7,
        }
    }
}

/// `CAST(x AS <ty>)` targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CastTy {
    Int,
    Float,
    Text,
    Bool,
}

impl CastTy {
    fn name(self) -> &'static str {
        match self {
            CastTy::Int => "INTEGER",
            CastTy::Float => "REAL",
            CastTy::Text => "TEXT",
            CastTy::Bool => "BOOLEAN",
        }
    }
}

/// An expression as written.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Expr {
    /// A literal: `Null`, `Bool`, `I64`/`U64`/`F64` (size literals are integers), `Str`,
    /// `Dur` (duration literals).
    Lit(Value, Pos),
    /// A field reference, dotted for nested fields (`owner.name`). `quoted`: written as
    /// `"name"`; a quoted name that is no field is a string literal (SQLite's rule, so
    /// `name LIKE "%.log"` works as 02 §6 writes it).
    Field {
        path: String,
        quoted: bool,
        pos: Pos,
    },
    /// `list[i]` (0-based).
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
        pos: Pos,
    },
    Unary {
        op: UnOp,
        expr: Box<Expr>,
        pos: Pos,
    },
    Binary {
        op: BinOp,
        l: Box<Expr>,
        r: Box<Expr>,
        pos: Pos,
    },
    /// `[NOT] LIKE` / `[NOT] ILIKE`, with an optional one-character `ESCAPE`.
    Like {
        expr: Box<Expr>,
        pattern: Box<Expr>,
        escape: Option<char>,
        negated: bool,
        case_insensitive: bool,
        pos: Pos,
    },
    /// `[NOT] REGEXP` / `RLIKE` (Rust `regex` syntax, unanchored).
    Regexp {
        expr: Box<Expr>,
        pattern: Box<Expr>,
        negated: bool,
        pos: Pos,
    },
    Between {
        expr: Box<Expr>,
        low: Box<Expr>,
        high: Box<Expr>,
        negated: bool,
        pos: Pos,
    },
    InList {
        expr: Box<Expr>,
        list: Vec<Expr>,
        negated: bool,
        pos: Pos,
    },
    /// `IS [NOT] NULL`: true for `Null` and for `Absent` (both are unknown).
    IsNull {
        expr: Box<Expr>,
        negated: bool,
        pos: Pos,
    },
    /// `IS [NOT] ABSENT`: true only for `Absent` (not computed).
    IsAbsent {
        expr: Box<Expr>,
        negated: bool,
        pos: Pos,
    },
    /// `IS [NOT] TRUE` / `IS [NOT] FALSE`.
    IsBool {
        expr: Box<Expr>,
        value: bool,
        negated: bool,
        pos: Pos,
    },
    /// A function call. `star`: `count(*)`. `distinct`: `count(DISTINCT x)`.
    Call {
        name: String,
        args: Vec<Expr>,
        star: bool,
        distinct: bool,
        pos: Pos,
    },
    Cast {
        expr: Box<Expr>,
        ty: CastTy,
        pos: Pos,
    },
    Case {
        operand: Option<Box<Expr>>,
        whens: Vec<(Expr, Expr)>,
        otherwise: Option<Box<Expr>>,
        pos: Pos,
    },
}

impl Expr {
    pub fn pos(&self) -> Pos {
        match self {
            Expr::Lit(_, pos) => *pos,
            Expr::Field { pos, .. }
            | Expr::Index { pos, .. }
            | Expr::Unary { pos, .. }
            | Expr::Binary { pos, .. }
            | Expr::Like { pos, .. }
            | Expr::Regexp { pos, .. }
            | Expr::Between { pos, .. }
            | Expr::InList { pos, .. }
            | Expr::IsNull { pos, .. }
            | Expr::IsAbsent { pos, .. }
            | Expr::IsBool { pos, .. }
            | Expr::Call { pos, .. }
            | Expr::Cast { pos, .. }
            | Expr::Case { pos, .. } => *pos,
        }
    }

    pub fn field(path: &str) -> Expr {
        Expr::Field {
            path: path.into(),
            quoted: false,
            pos: Pos::NONE,
        }
    }

    pub fn lit(v: impl Into<Value>) -> Expr {
        Expr::Lit(v.into(), Pos::NONE)
    }

    pub fn binary(op: BinOp, l: Expr, r: Expr) -> Expr {
        Expr::Binary {
            op,
            l: Box::new(l),
            r: Box::new(r),
            pos: Pos::NONE,
        }
    }

    /// Hands every field reference in it to `f`, which may put something else in its place.
    pub fn map_fields(&mut self, f: &mut dyn FnMut(&mut Expr)) {
        let more: Vec<&mut Expr> = match self {
            Expr::Field { .. } => return f(self),
            Expr::Lit(..) => Vec::new(),
            Expr::Index { base, index, .. } => vec![base, index],
            Expr::Binary { l, r, .. } => vec![l, r],
            Expr::Like { expr, pattern, .. } | Expr::Regexp { expr, pattern, .. } => {
                vec![expr, pattern]
            }
            Expr::Between {
                expr, low, high, ..
            } => vec![expr, low, high],
            Expr::InList { expr, list, .. } => {
                let mut v: Vec<&mut Expr> = vec![expr];
                v.extend(list);
                v
            }
            Expr::Unary { expr, .. }
            | Expr::IsNull { expr, .. }
            | Expr::IsAbsent { expr, .. }
            | Expr::IsBool { expr, .. }
            | Expr::Cast { expr, .. } => vec![expr],
            Expr::Call { args, .. } => args.iter_mut().collect(),
            Expr::Case {
                operand,
                whens,
                otherwise,
                ..
            } => {
                let mut v: Vec<&mut Expr> = Vec::new();
                v.extend(operand.as_deref_mut());
                v.extend(whens.iter_mut().flat_map(|(a, b)| [a, b]));
                v.extend(otherwise.as_deref_mut());
                v
            }
        };
        for e in more {
            e.map_fields(f);
        }
    }

    /// The direct sub-expressions, in source order.
    pub fn children(&self) -> Vec<&Expr> {
        match self {
            Expr::Lit(..) | Expr::Field { .. } => vec![],
            Expr::Index { base, index, .. } => vec![base, index],
            Expr::Unary { expr, .. }
            | Expr::IsNull { expr, .. }
            | Expr::IsAbsent { expr, .. }
            | Expr::IsBool { expr, .. }
            | Expr::Cast { expr, .. } => vec![expr],
            Expr::Binary { l, r, .. } => vec![l, r],
            Expr::Like { expr, pattern, .. } | Expr::Regexp { expr, pattern, .. } => {
                vec![expr, pattern]
            }
            Expr::Between {
                expr, low, high, ..
            } => vec![expr, low, high],
            Expr::InList { expr, list, .. } => {
                let mut v: Vec<&Expr> = vec![expr];
                v.extend(list.iter());
                v
            }
            Expr::Call { args, .. } => args.iter().collect(),
            Expr::Case {
                operand,
                whens,
                otherwise,
                ..
            } => {
                let mut v: Vec<&Expr> = Vec::new();
                if let Some(o) = operand {
                    v.push(o);
                }
                for (w, t) in whens {
                    v.push(w);
                    v.push(t);
                }
                if let Some(e) = otherwise {
                    v.push(e);
                }
                v
            }
        }
    }

    /// Every field path this expression names (quoted names included: the binder decides
    /// whether they are fields), in first-use order without repeats.
    pub fn fields(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_fields(&mut out);
        out
    }

    fn collect_fields(&self, out: &mut Vec<String>) {
        if let Expr::Field { path, .. } = self {
            if !out.contains(path) {
                out.push(path.clone());
            }
            return;
        }
        for c in self.children() {
            c.collect_fields(out);
        }
    }

    /// Structural equality ignoring positions (GROUP BY matching).
    pub fn same(&self, other: &Expr) -> bool {
        self.to_string() == other.to_string()
    }

    fn prec(&self) -> u8 {
        match self {
            Expr::Binary { op, .. } => op.prec(),
            Expr::Unary { op: UnOp::Not, .. } => 3,
            Expr::Like { .. }
            | Expr::Regexp { .. }
            | Expr::Between { .. }
            | Expr::InList { .. }
            | Expr::IsNull { .. }
            | Expr::IsAbsent { .. }
            | Expr::IsBool { .. } => 4,
            Expr::Unary { op: UnOp::Neg, .. } => 8,
            _ => 9,
        }
    }
}

/// Writes `e`, parenthesised when it binds looser than `min`.
fn sub(f: &mut fmt::Formatter<'_>, e: &Expr, min: u8) -> fmt::Result {
    if e.prec() < min {
        write!(f, "({e})")
    } else {
        write!(f, "{e}")
    }
}

/// SQL text of a literal value.
pub fn lit_sql(v: &Value) -> String {
    match v {
        Value::Absent => "ABSENT".into(),
        Value::Null => "NULL".into(),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Value::I64(n) => n.to_string(),
        Value::U64(n) => n.to_string(),
        Value::F64(x) => {
            let s = format!("{x:?}");
            s
        }
        Value::Str(s) => format!("'{}'", s.replace('\'', "''")),
        Value::Dur(ns) => crate::literal::dur_sql(*ns),
        Value::Time(ns) => format!("<time {ns}>"),
        Value::Bytes(b) => format!("<{} bytes>", b.len()),
        Value::List(_) | Value::Map(_) => "<value>".into(),
    }
}

fn ident(f: &mut fmt::Formatter<'_>, path: &str, quoted: bool) -> fmt::Result {
    let plain = !quoted
        && path.split('.').all(|p| {
            let mut cs = p.chars();
            cs.next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && cs.all(|c| c.is_alphanumeric() || c == '_')
        });
    if plain {
        f.write_str(path)
    } else {
        write!(f, "\"{}\"", path.replace('"', "\"\""))
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let not = |n: bool| if n { "NOT " } else { "" };
        match self {
            Expr::Lit(v, _) => f.write_str(&lit_sql(v)),
            Expr::Field { path, quoted, .. } => ident(f, path, *quoted),
            Expr::Index { base, index, .. } => {
                sub(f, base, 9)?;
                write!(f, "[{index}]")
            }
            Expr::Unary { op, expr, .. } => match op {
                UnOp::Not => {
                    f.write_str("NOT ")?;
                    sub(f, expr, 3)
                }
                UnOp::Neg => {
                    let inner = expr.to_string();
                    // `--x` would start a comment
                    if inner.starts_with('-') || expr.prec() < 8 {
                        write!(f, "-({inner})")
                    } else {
                        write!(f, "-{inner}")
                    }
                }
            },
            Expr::Binary { op, l, r, .. } => {
                let p = op.prec();
                let mixed = |c: &Expr| {
                    matches!(c, Expr::Binary { op: cop, .. }
                        if cop.prec() == 7 && (*cop == BinOp::Concat) != (*op == BinOp::Concat))
                };
                sub(f, l, if mixed(l) { p + 1 } else { p })?;
                write!(f, " {} ", op.symbol())?;
                // a AND (b AND c) is a AND b AND c
                let same = matches!(op, BinOp::And | BinOp::Or)
                    && matches!(&**r, Expr::Binary { op: rop, .. } if rop == op);
                sub(f, r, if same { p } else { p + 1 })
            }
            Expr::Like {
                expr,
                pattern,
                escape,
                negated,
                case_insensitive,
                ..
            } => {
                sub(f, expr, 5)?;
                write!(
                    f,
                    " {}{} ",
                    not(*negated),
                    if *case_insensitive { "ILIKE" } else { "LIKE" }
                )?;
                sub(f, pattern, 5)?;
                if let Some(c) = escape {
                    write!(f, " ESCAPE '{}'", c.to_string().replace('\'', "''"))?;
                }
                Ok(())
            }
            Expr::Regexp {
                expr,
                pattern,
                negated,
                ..
            } => {
                sub(f, expr, 5)?;
                write!(f, " {}REGEXP ", not(*negated))?;
                sub(f, pattern, 5)
            }
            Expr::Between {
                expr,
                low,
                high,
                negated,
                ..
            } => {
                sub(f, expr, 5)?;
                write!(f, " {}BETWEEN ", not(*negated))?;
                sub(f, low, 5)?;
                f.write_str(" AND ")?;
                sub(f, high, 5)
            }
            Expr::InList {
                expr,
                list,
                negated,
                ..
            } => {
                sub(f, expr, 5)?;
                write!(f, " {}IN (", not(*negated))?;
                for (i, e) in list.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{e}")?;
                }
                f.write_str(")")
            }
            Expr::IsNull { expr, negated, .. } => {
                sub(f, expr, 5)?;
                write!(f, " IS {}NULL", not(*negated))
            }
            Expr::IsAbsent { expr, negated, .. } => {
                sub(f, expr, 5)?;
                write!(f, " IS {}ABSENT", not(*negated))
            }
            Expr::IsBool {
                expr,
                value,
                negated,
                ..
            } => {
                sub(f, expr, 5)?;
                write!(
                    f,
                    " IS {}{}",
                    not(*negated),
                    if *value { "TRUE" } else { "FALSE" }
                )
            }
            Expr::Call {
                name,
                args,
                star,
                distinct,
                ..
            } => {
                write!(f, "{name}(")?;
                if *distinct {
                    f.write_str("DISTINCT ")?;
                }
                if *star {
                    f.write_str("*")?;
                }
                for (i, e) in args.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{e}")?;
                }
                f.write_str(")")
            }
            Expr::Cast { expr, ty, .. } => write!(f, "CAST({expr} AS {})", ty.name()),
            Expr::Case {
                operand,
                whens,
                otherwise,
                ..
            } => {
                f.write_str("CASE")?;
                if let Some(o) = operand {
                    write!(f, " {o}")?;
                }
                for (w, t) in whens {
                    write!(f, " WHEN {w} THEN {t}")?;
                }
                if let Some(e) = otherwise {
                    write!(f, " ELSE {e}")?;
                }
                f.write_str(" END")
            }
        }
    }
}

/// One item of a `SELECT` list.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SelectItem {
    /// `*`: every present field of the input, in schema order.
    Wildcard,
    Expr {
        expr: Expr,
        alias: Option<String>,
    },
}

impl SelectItem {
    /// The output name: the alias, a field's own path, or the expression's text.
    pub fn name(&self) -> Option<String> {
        match self {
            SelectItem::Wildcard => None,
            SelectItem::Expr { alias: Some(a), .. } => Some(a.clone()),
            SelectItem::Expr {
                expr: Expr::Field { path, .. },
                ..
            } => Some(path.clone()),
            SelectItem::Expr { expr, .. } => Some(expr.to_string()),
        }
    }
}

/// One `ORDER BY` key.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OrderItem {
    pub expr: Expr,
    pub desc: bool,
    /// `NULLS FIRST` (`Some(true)`) / `NULLS LAST`. Default: last for `ASC`, first for
    /// `DESC` (unknown sorts as the largest value, as in DuckDB and PostgreSQL).
    pub nulls_first: Option<bool>,
}

impl OrderItem {
    pub fn nulls_first(&self) -> bool {
        self.nulls_first.unwrap_or(self.desc)
    }
}

/// One `--sql` fragment: every clause is optional, the `FROM` is implicit.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Query {
    /// The text as given (for messages and `explain`).
    pub source: String,
    /// `None`: no `SELECT` (= `SELECT *`).
    pub select: Option<Vec<SelectItem>>,
    pub distinct: bool,
    pub filter: Option<Expr>,
    pub group_by: Vec<Expr>,
    pub having: Option<Expr>,
    pub order_by: Vec<OrderItem>,
    pub limit: Option<u64>,
    pub offset: u64,
}

impl Query {
    /// Whether the fragment keeps the input's fields as they are (no `SELECT` list other
    /// than `*`, no aggregation, no `DISTINCT`): then the producer's own text rendering
    /// still applies to the result.
    pub fn keeps_schema(&self) -> bool {
        let star = match &self.select {
            None => true,
            Some(items) => items.len() == 1 && items[0] == SelectItem::Wildcard,
        };
        star && self.group_by.is_empty() && self.having.is_none() && !self.distinct
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_parenthesises_by_precedence() {
        let e = Expr::binary(
            BinOp::Mul,
            Expr::binary(BinOp::Add, Expr::field("a"), Expr::lit(1i64)),
            Expr::field("b"),
        );
        assert_eq!(e.to_string(), "(a + 1) * b");
        let e = Expr::binary(
            BinOp::Sub,
            Expr::field("a"),
            Expr::binary(BinOp::Sub, Expr::field("b"), Expr::field("c")),
        );
        assert_eq!(e.to_string(), "a - (b - c)");
        let e = Expr::binary(
            BinOp::Or,
            Expr::binary(BinOp::And, Expr::field("a"), Expr::field("b")),
            Expr::field("c"),
        );
        assert_eq!(e.to_string(), "a AND b OR c");
    }

    #[test]
    fn display_quotes_odd_names_and_strings() {
        assert_eq!(Expr::field("owner.name").to_string(), "owner.name");
        assert_eq!(Expr::field("a b").to_string(), "\"a b\"");
        assert_eq!(Expr::lit("it's").to_string(), "'it''s'");
    }

    #[test]
    fn fields_in_first_use_order() {
        let e = Expr::binary(
            BinOp::And,
            Expr::binary(BinOp::Gt, Expr::field("size"), Expr::lit(1i64)),
            Expr::binary(BinOp::Lt, Expr::field("name"), Expr::field("size")),
        );
        assert_eq!(e.fields(), vec!["size", "name"]);
    }

    #[test]
    fn serde_round_trip() {
        let e = Expr::Like {
            expr: Box::new(Expr::field("name")),
            pattern: Box::new(Expr::lit("%.log")),
            escape: Some('\\'),
            negated: true,
            case_insensitive: false,
            pos: Pos::new(1, 6),
        };
        let j = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Expr>(&j).unwrap(), e);
    }
}
