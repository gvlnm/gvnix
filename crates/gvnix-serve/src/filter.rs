//! The page's filter builder: reads the SQL of a command into groups and conditions, and
//! writes them back. The SQL stays the one truth: a part that the builder does not know is
//! shown and kept as written, and a part that nobody changed stays letter for letter.
//!
//! The values of a form (`{min}`) are replaced by stand-ins that the SQL parser takes, and put
//! back in the end. Only this file puts SQL together; the page sends no SQL of its own.

use crate::snippets::{Param, ParamType, Piece, pieces};
use gvnix_core::Value;
use gvnix_sql::ast::{BinOp, UnOp};
use gvnix_sql::split::{self, Clauses, Cond};
use gvnix_sql::{Expr, parse_condition, parse_fragment};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Join {
    All,
    Any,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Contains,
    NotContains,
    Starts,
    NotStarts,
    Ends,
    NotEnds,
    Is,
    IsNot,
    OneOf,
    NotOneOf,
    Matches,
    NotMatches,
    More,
    AtLeast,
    Less,
    AtMost,
    Between,
    /// A time: in the last `7d`.
    InLast,
    NotInLast,
    Since,
    Before,
    Yes,
    No,
    HasValue,
    HasNone,
}

impl Op {
    /// The ops that leave out rows without a value although a person asked for "not".
    fn negative(self) -> bool {
        matches!(
            self,
            Op::NotContains
                | Op::NotStarts
                | Op::NotEnds
                | Op::IsNot
                | Op::NotOneOf
                | Op::NotMatches
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Val {
    /// A value of the form.
    Param(String),
    Text(String),
    /// With its unit: `100M`, `7d`.
    Number(String),
    /// `2026-01-01 00:00+05:30`
    Time(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Node {
    Group {
        join: Join,
        items: Vec<Node>,
        /// Of "none": keeps rows where a condition has no value to look at.
        #[serde(default)]
        unknown: bool,
    },
    Cond {
        /// A field's name, or `ext(name)`, `basename(path)`, `dirname(path)`.
        field: String,
        op: Op,
        #[serde(default)]
        values: Vec<Val>,
        #[serde(default)]
        any_case: bool,
        /// Of a "not": keeps rows without a value.
        #[serde(default)]
        unknown: bool,
    },
    /// A condition the builder does not know.
    Sql { text: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    By { field: String, desc: bool },
    Sql(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    /// Always a group.
    pub root: Node,
    #[serde(default)]
    pub sort: Vec<Sort>,
    #[serde(default)]
    pub limit: Option<Val>,
}

/// What a condition can ask of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Text,
    Number,
    Real,
    Time,
    Duration,
    YesNo,
    List,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
    /// The kind of the page's columns, for the unit it shows.
    pub doc: String,
    /// Made from another field.
    pub made: bool,
}

/// What is wrong with a filter, and with which part (the positions in the groups).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Wrong {
    pub at: Vec<usize>,
    /// For the page's texts.
    pub code: &'static str,
    pub why: String,
}

pub struct Read {
    pub filter: Filter,
    pub sql: String,
    /// Those of the command, and the made ones that its filter uses.
    pub fields: Vec<Field>,
    /// What can be sorted by, when the query makes its own columns.
    pub sorts: Vec<String>,
}

pub struct Written {
    pub argv: Vec<String>,
    pub sql: String,
    /// The same command, answering only how many rows match.
    pub count: Vec<String>,
}

/// The fields a filter can use, from a command's description; those that this system does not
/// have or the command does not compute with its options, and permissions (numbers that mean
/// something else), are left out.
pub fn fields(described: &serde_json::Value, os: &str) -> Vec<Field> {
    let mut out = Vec::new();
    let never = described["unavailable"].as_array();
    for f in described
        .pointer("/schema/fields")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
    {
        let here = f["platforms"]
            .as_array()
            .is_none_or(|p| p.iter().any(|x| x == os))
            && never.is_none_or(|n| !n.contains(&f["name"]));
        let kind = match f["type"].as_str().unwrap_or_default() {
            "Str" | "Path" | "StrOrBytes" | "Bytes" => Kind::Text,
            "U64" | "I64" => Kind::Number,
            "F64" => Kind::Real,
            "Time" => Kind::Time,
            "Dur" => Kind::Duration,
            "Bool" => Kind::YesNo,
            "List" => Kind::List,
            _ => continue,
        };
        let name = f["name"].as_str().unwrap_or_default();
        if here && !name.is_empty() {
            out.push(Field {
                name: name.into(),
                kind,
                doc: f["doc"].as_str().unwrap_or_default().into(),
                made: false,
            });
        }
    }
    let is_path = |n: &str| {
        described
            .pointer("/schema/fields")
            .and_then(|f| f.as_array())
            .is_some_and(|v| v.iter().any(|f| f["name"] == n && f["type"] == "Path"))
            && out.iter().any(|f| f.name == n)
    };
    let mut made = Vec::new();
    let path = ["path", "file"].into_iter().find(|n| is_path(n));
    if let Some(p) = path {
        if !is_path("name") {
            made.push(format!("basename({p})"));
        }
        made.push(format!("dirname({p})"));
    }
    if let Some(n) = ["name", "path", "file"].into_iter().find(|n| is_path(n)) {
        made.push(format!("ext({n})"));
    }
    out.extend(made.into_iter().map(|name| Field {
        name,
        kind: Kind::Text,
        doc: String::new(),
        made: true,
    }));
    out
}

// ---- the values of the form ----

const NUMBER: &str = "88800000000";
const MARK: char = '\u{E000}';

/// What stands for the `k`-th value of the form, so that the parser takes the SQL.
fn stand_in(p: &Param, k: usize) -> String {
    let n = format!("{NUMBER}{k:04}");
    match p.ty {
        ParamType::Int | ParamType::Size => n,
        ParamType::Duration => format!("{n}ns"),
        ParamType::Text | ParamType::Pattern => format!("'{MARK}{k:04}{MARK}'"),
        _ if !p.choices.is_empty() && p.choices.iter().all(|c| c.parse::<u64>().is_ok()) => n,
        _ => format!("gvnix_value_{k:04}"),
    }
}

/// SQL with stand-ins for a form's values. `params`: `None` for a typed command, whose
/// braces mean nothing.
struct Form<'a>(Option<&'a [Param]>);

impl Form<'_> {
    fn take(&self, word: &str) -> Result<String, String> {
        let Some(params) = self.0 else {
            return Ok(word.to_string());
        };
        let mut out = String::new();
        for p in pieces(word)? {
            match p {
                Piece::Lit(l) => out.push_str(l),
                Piece::Var { name, sql } => {
                    let (k, p) = self.find(params, name)?;
                    let text = matches!(p.ty, ParamType::Text | ParamType::Pattern);
                    if text != sql {
                        return Err("a value that is not in quotes".into());
                    }
                    out.push_str(&stand_in(p, k));
                }
            }
        }
        Ok(out)
    }

    fn find<'p>(&self, params: &'p [Param], name: &str) -> Result<(usize, &'p Param), String> {
        params
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == name)
            .ok_or_else(|| format!("no value {name:?} in the form"))
    }

    fn put(&self, sql: &str) -> String {
        let Some(params) = self.0 else {
            return sql.to_string();
        };
        let mut s = sql.replace('{', "{{").replace('}', "}}");
        for (k, p) in params.iter().enumerate() {
            let quoted = matches!(p.ty, ParamType::Text | ParamType::Pattern);
            let hole = format!("{{{}{}}}", p.name, if quoted { ":sql" } else { "" });
            s = s.replace(&stand_in(p, k), &hole);
        }
        s
    }

    /// The form's value that some SQL stands for.
    fn name(&self, sql: &str) -> Option<String> {
        self.0?
            .iter()
            .enumerate()
            .find(|(k, p)| stand_in(p, *k) == sql)
            .map(|(_, p)| p.name.clone())
    }
}

// ---- reading ----

/// The one query of a command: where it is among the words, and its text.
fn query_at(argv: &[String]) -> Result<Option<(usize, bool)>, String> {
    let end = argv.iter().position(|a| a == "--").unwrap_or(argv.len());
    let mut at = None;
    for (i, a) in argv[..end].iter().enumerate() {
        let glued = a.starts_with("--sql=");
        if a == "--sql" || glued {
            if at.is_some() {
                return Err("it has more than one query".into());
            }
            at = Some((i, glued));
        }
    }
    if let Some((i, glued)) = at {
        let t = if glued {
            argv[i].trim_start_matches("--sql=")
        } else {
            argv.get(i + 1).ok_or("--sql without a query")?
        };
        if t.starts_with('@') {
            return Err("its query is in a file".into());
        }
    }
    Ok(at)
}

struct Source {
    at: Option<(usize, bool)>,
    /// With stand-ins.
    sql: String,
    parts: Clauses,
}

fn source(argv: &[String], form: &Form) -> Result<Source, String> {
    let at = query_at(argv)?;
    let sql = match at {
        None => String::new(),
        Some((i, true)) => form.take(argv[i].trim_start_matches("--sql="))?,
        Some((i, false)) => form.take(&argv[i + 1])?,
    };
    let parts = if at.is_none() {
        Clauses::default()
    } else {
        split::clauses(&sql).map_err(|e| e.to_string())?
    };
    Ok(Source { at, sql, parts })
}

struct Reader<'a> {
    form: &'a Form<'a>,
    fields: &'a [Field],
    /// Each condition as it was written.
    was: Vec<(Node, String)>,
}

impl Reader<'_> {
    fn kind(&self, field: &str) -> Option<Kind> {
        self.fields.iter().find(|f| f.name == field).map(|f| f.kind)
    }

    /// The field that one side of a condition is, and whether it is in lower case.
    fn target(&self, e: &Expr) -> Option<(String, bool, Kind)> {
        if let Expr::Call { name, args, .. } = e
            && name.eq_ignore_ascii_case("lower")
            && let [a] = args.as_slice()
        {
            let (f, low, k) = self.target(a)?;
            return (!low && k == Kind::Text).then_some((f, true, k));
        }
        let name = match e {
            Expr::Field { path, .. } => path.clone(),
            Expr::Call { name, args, .. } => match args.as_slice() {
                [Expr::Field { path, .. }] => format!("{}({path})", name.to_ascii_lowercase()),
                _ => return None,
            },
            _ => return None,
        };
        // the end of a path works on each field that is one
        let kind = self.kind(&name).or_else(|| {
            let inner = name.strip_suffix(')')?.split_once('(')?;
            (matches!(inner.0, "ext" | "basename" | "dirname")
                && self.kind(inner.1) == Some(Kind::Text))
            .then_some(Kind::Text)
        })?;
        Some((name, false, kind))
    }

    fn value(&self, src: &str, e: &Expr, kind: Kind) -> Option<Val> {
        if let Some(p) = self.form.name(&e.to_string()) {
            return Some(Val::Param(p));
        }
        match (e, kind) {
            (Expr::Lit(Value::I64(_) | Value::U64(_), _), Kind::Number | Kind::Real)
            | (Expr::Lit(Value::F64(_), _), Kind::Number | Kind::Real)
            | (Expr::Lit(Value::Dur(_), _), Kind::Duration) => {
                let t = split::number_text(src, e)?;
                Some(match self.form.name(&t) {
                    Some(p) => Val::Param(p),
                    None => Val::Number(t),
                })
            }
            (
                Expr::Unary {
                    op: UnOp::Neg,
                    expr,
                    ..
                },
                Kind::Number | Kind::Real,
            ) => match self.value(src, expr, kind)? {
                Val::Number(n) => Some(Val::Number(format!("-{n}"))),
                _ => None,
            },
            (Expr::Lit(Value::Str(s), _), Kind::Time) => {
                gvnix_sql::timetext::parse(s).map(|_| Val::Time(s.to_string()))
            }
            (Expr::Lit(Value::Str(s), _), Kind::Text | Kind::List) => {
                Some(Val::Text(s.to_string()))
            }
            _ => None,
        }
    }

    fn cond(&self, src: &str) -> Option<Node> {
        let e = parse_condition(src).ok()?;
        let done = |field: String, op, values, any_case| {
            Some(Node::Cond {
                field,
                op,
                values,
                any_case,
                unknown: false,
            })
        };
        // in lower case on both sides: any case
        let folded = |v: &Val| match v {
            Val::Text(t) => t.to_lowercase() == *t,
            _ => false,
        };
        match &e {
            Expr::Binary { op, l, r, .. } if op.is_comparison() => {
                let (f, low, kind) = self.target(l)?;
                if kind == Kind::Time
                    && let Expr::Binary {
                        op: BinOp::Sub,
                        l: now,
                        r: d,
                        ..
                    } = &**r
                {
                    if now.to_string() != "now()" {
                        return None;
                    }
                    let v = self.value(src, d, Kind::Duration)?;
                    return match op {
                        BinOp::Gt | BinOp::Ge => done(f, Op::InLast, vec![v], false),
                        BinOp::Lt | BinOp::Le => done(f, Op::NotInLast, vec![v], false),
                        _ => None,
                    };
                }
                if kind == Kind::YesNo {
                    let Expr::Lit(Value::Bool(b), _) = **r else {
                        return None;
                    };
                    return match (op, b) {
                        (BinOp::Eq, true) | (BinOp::Ne, false) => done(f, Op::Yes, vec![], false),
                        (BinOp::Eq, false) | (BinOp::Ne, true) => done(f, Op::No, vec![], false),
                        _ => None,
                    };
                }
                // lower(x) = lower({name:sql})
                let form = match &**r {
                    Expr::Call { name, args, .. } if low && name == "lower" => args.first(),
                    _ => None,
                };
                let v = self.value(src, form.unwrap_or(r), kind)?;
                if low && !folded(&v) && form.is_none() {
                    return None;
                }
                let op = match (kind, op) {
                    (Kind::Text | Kind::Number | Kind::Real, BinOp::Eq) => Op::Is,
                    (Kind::Text | Kind::Number | Kind::Real, BinOp::Ne) => Op::IsNot,
                    (Kind::Time, BinOp::Gt | BinOp::Ge) => Op::Since,
                    (Kind::Time, BinOp::Lt | BinOp::Le) => Op::Before,
                    (Kind::Number | Kind::Real | Kind::Duration, BinOp::Gt) => Op::More,
                    (Kind::Number | Kind::Real | Kind::Duration, BinOp::Ge) => Op::AtLeast,
                    (Kind::Number | Kind::Real | Kind::Duration, BinOp::Lt) => Op::Less,
                    (Kind::Number | Kind::Real | Kind::Duration, BinOp::Le) => Op::AtMost,
                    _ => return None,
                };
                done(f, op, vec![v], low)
            }
            Expr::Like {
                expr,
                pattern,
                escape,
                negated,
                case_insensitive,
                ..
            } => {
                let (f, low, kind) = self.target(expr)?;
                if !matches!(kind, Kind::Text | Kind::List) {
                    return None;
                }
                let (op, v) = self.like(pattern, *escape)?;
                if low && !*case_insensitive && !folded(&v) {
                    return None;
                }
                let op = match (op, negated) {
                    (Op::Contains, true) => Op::NotContains,
                    (Op::Starts, true) => Op::NotStarts,
                    (Op::Ends, true) => Op::NotEnds,
                    (o, _) => o,
                };
                done(f, op, vec![v], *case_insensitive || low)
            }
            Expr::Regexp {
                expr,
                pattern,
                negated,
                ..
            } => {
                let (f, low, kind) = self.target(expr)?;
                if !matches!(kind, Kind::Text | Kind::List) {
                    return None;
                }
                // '(?i)' || {x:sql}
                let (pattern, folds) = match &**pattern {
                    Expr::Binary {
                        op: BinOp::Concat,
                        l,
                        r,
                        ..
                    } if matches!(&**l, Expr::Lit(Value::Str(s), _) if &**s == "(?i)") => (r, true),
                    _ => (pattern, false),
                };
                let mut v = self.value(src, pattern, Kind::Text)?;
                let mut any = low || folds;
                if let Val::Text(t) = &mut v
                    && let Some(rest) = t.strip_prefix("(?i)")
                {
                    *t = rest.to_string();
                    any = true;
                } else if low && !folded(&v) {
                    return None;
                }
                let op = if *negated {
                    Op::NotMatches
                } else {
                    Op::Matches
                };
                done(f, op, vec![v], any)
            }
            Expr::InList {
                expr,
                list,
                negated,
                ..
            } => {
                let (f, low, kind) = self.target(expr)?;
                if !matches!(kind, Kind::Text | Kind::Number) {
                    return None;
                }
                let vs: Vec<Val> = list
                    .iter()
                    .map(|x| self.value(src, x, kind))
                    .collect::<Option<_>>()?;
                if low && !vs.iter().all(folded) {
                    return None;
                }
                let op = if *negated { Op::NotOneOf } else { Op::OneOf };
                done(f, op, vs, low)
            }
            Expr::Between {
                expr,
                low,
                high,
                negated: false,
                ..
            } => {
                let (f, folded, kind) = self.target(expr)?;
                if folded
                    || !matches!(
                        kind,
                        Kind::Number | Kind::Real | Kind::Time | Kind::Duration
                    )
                {
                    return None;
                }
                let vs = vec![self.value(src, low, kind)?, self.value(src, high, kind)?];
                done(f, Op::Between, vs, false)
            }
            Expr::IsNull { expr, negated, .. } => {
                let (f, low, _) = self.target(expr)?;
                let op = if *negated { Op::HasValue } else { Op::HasNone };
                (!low).then(|| done(f, op, vec![], false))?
            }
            Expr::IsBool {
                expr,
                value,
                negated: false,
                ..
            } => {
                let (f, _, kind) = self.target(expr)?;
                let op = if *value { Op::Yes } else { Op::No };
                (kind == Kind::YesNo).then(|| done(f, op, vec![], false))?
            }
            Expr::Field { path, .. } if self.kind(path) == Some(Kind::YesNo) => {
                done(path.clone(), Op::Yes, vec![], false)
            }
            _ => None,
        }
    }

    /// `%x%`, `x%` or `%x`, also with a value of the form in it.
    fn like(&self, pattern: &Expr, escape: Option<char>) -> Option<(Op, Val)> {
        let op = |a: bool, b: bool| match (a, b) {
            (true, true) => Some(Op::Contains),
            (false, true) => Some(Op::Starts),
            (true, false) => Some(Op::Ends),
            _ => None,
        };
        if let Expr::Lit(Value::Str(s), _) = pattern {
            let mut text = String::new();
            let (mut start, mut end) = (false, false);
            let mut it = s.chars().peekable();
            let mut first = true;
            while let Some(c) = it.next() {
                if Some(c) == escape {
                    text.push(it.next()?);
                } else if c == '%' && first {
                    start = true;
                } else if c == '%' && it.peek().is_none() {
                    end = true;
                } else if c == '%' || c == '_' {
                    return None;
                } else {
                    text.push(c);
                }
                first = false;
            }
            return (!text.is_empty()).then(|| Some((op(start, end)?, Val::Text(text))))?;
        }
        // '%' || {x:sql} || '%'
        let mut parts = Vec::new();
        let mut e = pattern;
        while let Expr::Binary {
            op: BinOp::Concat,
            l,
            r,
            ..
        } = e
        {
            parts.push(&**r);
            e = l;
        }
        parts.push(e);
        parts.reverse();
        let any = |e: &Expr| matches!(e, Expr::Lit(Value::Str(s), _) if &**s == "%");
        let (start, end) = (
            any(parts[0]),
            parts.len() > 1 && any(parts[parts.len() - 1]),
        );
        let mid = &parts[usize::from(start)..parts.len() - usize::from(end)];
        let [v] = mid else { return None };
        Some((op(start, end)?, Val::Param(self.form.name(&v.to_string())?)))
    }

    fn node(&mut self, c: &Cond) -> Node {
        // x <> 'a' OR x IS NULL
        if let Cond::Any(v) = c
            && let [Cond::Leaf(a), Cond::Leaf(b)] = v.as_slice()
            && let (
                Some(Node::Cond {
                    field,
                    op,
                    values,
                    any_case,
                    ..
                }),
                Some(Node::Cond {
                    field: f2,
                    op: Op::HasNone,
                    ..
                }),
            ) = (self.cond(a), self.cond(b))
            && op.negative()
            && field == f2
        {
            let n = Node::Cond {
                field,
                op,
                values,
                any_case,
                unknown: true,
            };
            self.was.push((n.clone(), c.to_string()));
            return n;
        }
        let group = |join, items, unknown| Node::Group {
            join,
            items,
            unknown,
        };
        match c {
            Cond::All(v) => group(Join::All, v.iter().map(|c| self.node(c)).collect(), false),
            Cond::Any(v) => group(Join::Any, v.iter().map(|c| self.node(c)).collect(), false),
            Cond::Not(inner) | Cond::NotTrue(inner) => {
                let items = match &**inner {
                    // "none of" is not (a or b); the pair with IS NULL is one condition
                    Cond::Any(v) => match self.node(inner) {
                        n @ Node::Cond { .. } => vec![n],
                        _ => v.iter().map(|c| self.node(c)).collect(),
                    },
                    c => vec![self.node(c)],
                };
                group(Join::None, items, matches!(c, Cond::NotTrue(_)))
            }
            Cond::Leaf(s) => {
                let n = self.cond(s).unwrap_or_else(|| Node::Sql {
                    text: self.form.put(s),
                });
                self.was.push((n.clone(), s.clone()));
                n
            }
        }
    }
}

/// Reads a command's filter. The error says why the builder cannot open it.
pub fn read(argv: &[String], params: Option<&[Param]>, fields: &[Field]) -> Result<Read, String> {
    let form = Form(params);
    let src = source(argv, &form)?;
    let (filter, was, sorts) = read_source(&src, &form, fields)?;
    let mut all = fields.to_vec();
    for (n, _) in &was {
        if let Node::Cond { field, .. } = n
            && !all.iter().any(|f| f.name == *field)
        {
            all.push(Field {
                name: field.clone(),
                kind: Kind::Text,
                doc: String::new(),
                made: true,
            });
        }
    }
    Ok(Read {
        filter,
        sql: form.put(&src.parts.to_string()),
        fields: all,
        sorts,
    })
}

type Was = Vec<(Node, String)>;

fn read_source(
    src: &Source,
    form: &Form,
    fields: &[Field],
) -> Result<(Filter, Was, Vec<String>), String> {
    let mut r = Reader {
        form,
        fields,
        was: Vec::new(),
    };
    let root = match &src.parts.filter {
        None => None,
        Some(f) => Some(r.node(&split::condition(f).map_err(|e| e.to_string())?)),
    };
    let root = match root {
        Some(g @ Node::Group { .. }) => g,
        n => Node::Group {
            join: Join::All,
            items: n.into_iter().collect(),
            unknown: false,
        },
    };
    let sorts = match parse_fragment(&src.sql) {
        Ok(q) => q
            .select
            .iter()
            .flatten()
            .filter_map(|i| i.name())
            .collect::<Vec<_>>(),
        Err(_) => Vec::new(),
    };
    let mut sort = Vec::new();
    if let Some(o) = &src.parts.order_by {
        for t in split::items(o).map_err(|e| e.to_string())? {
            sort.push(sort_of(&t, &r, &sorts).unwrap_or_else(|| Sort::Sql(form.put(&t))));
        }
    }
    let limit = src.parts.limit.as_ref().map(|l| match form.name(l) {
        Some(p) => Val::Param(p),
        None => Val::Number(l.clone()),
    });
    let was = r.was;
    Ok((Filter { root, sort, limit }, was, sorts))
}

fn sort_of(text: &str, r: &Reader, sorts: &[String]) -> Option<Sort> {
    let q = parse_fragment(&format!("ORDER BY {text}")).ok()?;
    let [o] = q.order_by.as_slice() else {
        return None;
    };
    let field = match &o.expr {
        Expr::Field { path, .. } if sorts.contains(path) => path.clone(),
        e => match r.target(e)? {
            (f, false, _) => f,
            _ => return None,
        },
    };
    o.nulls_first.is_none().then_some(Sort::By {
        field,
        desc: o.desc,
    })
}

// ---- writing ----

/// How tightly a written condition holds together: what needs brackets inside another.
#[derive(PartialEq, Eq)]
enum Holds {
    One,
    Several,
}

struct Writer<'a> {
    form: &'a Form<'a>,
    fields: &'a [Field],
    was: Was,
}

fn wrong(at: &[usize], code: &'static str, why: impl Into<String>) -> Wrong {
    Wrong {
        at: at.to_vec(),
        code,
        why: why.into(),
    }
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// A field in SQL: `group` is a word of SQL, `"group"` a field.
fn ident(name: &str) -> String {
    match parse_condition(&format!("{name} IS NULL")) {
        Ok(Expr::IsNull { expr, .. }) if matches!(&*expr, Expr::Field { path, .. } if path == name) => {
            name.to_string()
        }
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

fn field_sql(name: &str) -> String {
    match name.strip_suffix(')').and_then(|n| n.split_once('(')) {
        Some((f @ ("ext" | "basename" | "dirname"), inner)) => format!("{f}({})", ident(inner)),
        _ => ident(name),
    }
}

impl Writer<'_> {
    fn node(&self, n: &Node, at: &mut Vec<usize>) -> Result<Option<(String, Holds)>, Wrong> {
        if at.len() > 20 {
            return Err(wrong(at, "deep", "groups too deep"));
        }
        if let Some((_, t)) = self.was.iter().find(|(w, _)| w == n) {
            let pair = matches!(n, Node::Cond { unknown: true, .. });
            let holds = if pair { Holds::Several } else { Holds::One };
            return Ok(Some((t.clone(), holds)));
        }
        match n {
            Node::Sql { .. } => Err(wrong(at, "changed", "this part can only be removed")),
            Node::Cond { .. } => self.cond(n, at).map(Some),
            Node::Group {
                join,
                items,
                unknown,
            } => {
                let mut parts = Vec::new();
                for (i, n) in items.iter().enumerate() {
                    at.push(i);
                    parts.extend(self.node(n, at)?);
                    at.pop();
                }
                if parts.is_empty() {
                    return Ok(None);
                }
                let one = parts.len() == 1;
                let word = if *join == Join::All { " AND " } else { " OR " };
                let mut text = String::new();
                let mut holds = Holds::Several;
                for (i, (t, h)) in parts.into_iter().enumerate() {
                    if i > 0 {
                        text.push_str(word);
                    }
                    if h == Holds::Several && !one {
                        text.push_str(&format!("({t})"));
                    } else {
                        text.push_str(&t);
                    }
                    if one {
                        holds = h;
                    }
                }
                Ok(Some(match (join, unknown) {
                    (Join::None, true) => (format!("({text}) IS NOT TRUE"), Holds::One),
                    (Join::None, false) => (format!("NOT ({text})"), Holds::One),
                    _ => (text, holds),
                }))
            }
        }
    }

    fn cond(&self, n: &Node, at: &[usize]) -> Result<(String, Holds), Wrong> {
        let Node::Cond {
            field,
            op,
            values,
            any_case,
            unknown,
        } = n
        else {
            unreachable!("only for conditions")
        };
        let known = self.fields.iter().find(|f| f.name == *field);
        let kind = known
            .map(|f| f.kind)
            .or_else(|| {
                Reader {
                    form: self.form,
                    fields: self.fields,
                    was: Vec::new(),
                }
                .target(&parse_condition(&field_sql(field)).ok()?)
                .map(|t| t.2)
            })
            .ok_or_else(|| wrong(at, "field", format!("no field {field:?}")))?;
        let f = field_sql(field);
        let want = match op {
            Op::Yes | Op::No | Op::HasValue | Op::HasNone => 0,
            Op::Between => 2,
            Op::OneOf | Op::NotOneOf => values.len().max(1),
            _ => 1,
        };
        if values.len() != want || values.len() > 500 {
            return Err(wrong(at, "empty", "a value is missing"));
        }
        let of = if matches!(op, Op::InLast | Op::NotInLast) {
            Kind::Duration
        } else {
            kind
        };
        let v = |i: usize| self.value(&values[i], of, at);
        let texts = matches!(kind, Kind::Text | Kind::List);
        let numbers = matches!(kind, Kind::Number | Kind::Real | Kind::Duration);
        let fits = match op {
            Op::Contains
            | Op::NotContains
            | Op::Starts
            | Op::NotStarts
            | Op::Ends
            | Op::NotEnds
            | Op::Matches
            | Op::NotMatches => texts,
            Op::Is | Op::IsNot => matches!(kind, Kind::Text | Kind::Number | Kind::Real),
            Op::OneOf | Op::NotOneOf => matches!(kind, Kind::Text | Kind::Number),
            Op::More | Op::AtLeast | Op::Less | Op::AtMost => numbers,
            Op::Between => numbers || kind == Kind::Time,
            Op::InLast | Op::NotInLast | Op::Since | Op::Before => kind == Kind::Time,
            Op::Yes | Op::No => kind == Kind::YesNo,
            Op::HasValue | Op::HasNone => true,
        };
        if !fits {
            return Err(wrong(at, "op", format!("{field} cannot be asked that")));
        }
        let fold = *any_case && kind == Kind::Text;
        let cmp = |sign: &str| -> Result<String, Wrong> {
            Ok(match (&values[0], fold) {
                (Val::Text(t), true) => {
                    let t = self.value(&Val::Text(t.to_lowercase()), of, at)?;
                    format!("lower({f}) {sign} {t}")
                }
                (_, true) => format!("lower({f}) {sign} lower({})", v(0)?),
                _ => format!("{f} {sign} {}", v(0)?),
            })
        };
        let not = if op.negative() { "NOT " } else { "" };
        let text = match op {
            Op::Contains
            | Op::NotContains
            | Op::Starts
            | Op::NotStarts
            | Op::Ends
            | Op::NotEnds => {
                let like = if *any_case { "ILIKE" } else { "LIKE" };
                let before = matches!(op, Op::Contains | Op::NotContains | Op::Ends | Op::NotEnds);
                let after = matches!(
                    op,
                    Op::Contains | Op::NotContains | Op::Starts | Op::NotStarts
                );
                let pattern = match &values[0] {
                    Val::Text(t) => {
                        v(0)?;
                        let hard = t.contains(['%', '_']);
                        let mut p = String::new();
                        for c in t.chars() {
                            if hard && matches!(c, '%' | '_' | '!') {
                                p.push('!');
                            }
                            p.push(c);
                        }
                        let any = |b| if b { "%" } else { "" };
                        let p = quote(&format!("{}{p}{}", any(before), any(after)));
                        if hard { format!("{p} ESCAPE '!'") } else { p }
                    }
                    _ => format!(
                        "{}{}{}",
                        if before { "'%' || " } else { "" },
                        v(0)?,
                        if after { " || '%'" } else { "" }
                    ),
                };
                format!("{f} {not}{like} {pattern}")
            }
            Op::Matches | Op::NotMatches => {
                let re = match (&values[0], any_case) {
                    (Val::Text(t), true) if !t.is_empty() => {
                        self.value(&Val::Text(format!("(?i){t}")), of, at)?
                    }
                    (Val::Param(_), true) => format!("'(?i)' || {}", v(0)?),
                    _ => v(0)?,
                };
                if let Val::Text(_) = values[0]
                    && let Err(e) = gvnix_sql::eval_const(&format!("'' REGEXP {re}"))
                {
                    // the part after "invalid regular expression '…': "
                    let why = e.message.rsplit("': ").next().unwrap_or_default();
                    return Err(wrong(at, "pattern", why));
                }
                format!("{f} {not}REGEXP {re}")
            }
            Op::Is => cmp("=")?,
            Op::IsNot => cmp("<>")?,
            Op::More => cmp(">")?,
            Op::AtLeast | Op::Since => cmp(">=")?,
            Op::Less | Op::Before => cmp("<")?,
            Op::AtMost => cmp("<=")?,
            Op::OneOf | Op::NotOneOf => {
                let list = values
                    .iter()
                    .map(|x| match x {
                        Val::Text(t) if fold => self.value(&Val::Text(t.to_lowercase()), of, at),
                        Val::Param(_) => Err(wrong(at, "op", "a value of the form in a list")),
                        x => self.value(x, of, at),
                    })
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", ");
                let f = if fold {
                    format!("lower({f})")
                } else {
                    f.clone()
                };
                format!("{f} {not}IN ({list})")
            }
            Op::Between => format!("{f} BETWEEN {} AND {}", v(0)?, v(1)?),
            Op::InLast => format!("{f} > now() - {}", v(0)?),
            Op::NotInLast => format!("{f} < now() - {}", v(0)?),
            Op::Yes => format!("{f} = TRUE"),
            Op::No => format!("{f} = FALSE"),
            Op::HasValue => format!("{f} IS NOT NULL"),
            Op::HasNone => format!("{f} IS NULL"),
        };
        Ok(if *unknown && op.negative() {
            (format!("{text} OR {f} IS NULL"), Holds::Several)
        } else {
            (text, Holds::One)
        })
    }

    fn value(&self, v: &Val, kind: Kind, at: &[usize]) -> Result<String, Wrong> {
        let bad = |t: &str| t.contains(['\0', MARK]) || t.contains(NUMBER) || t.len() > 4096;
        match (v, kind) {
            (Val::Param(name), _) => {
                let (k, p) = self
                    .form
                    .find(self.form.0.unwrap_or_default(), name)
                    .map_err(|e| wrong(at, "param", e))?;
                let fits = match kind {
                    Kind::Text | Kind::List => {
                        matches!(p.ty, ParamType::Text | ParamType::Pattern)
                    }
                    Kind::Number => matches!(p.ty, ParamType::Int | ParamType::Size),
                    Kind::Real => p.ty == ParamType::Int,
                    Kind::Duration => p.ty == ParamType::Duration,
                    _ => false,
                };
                if !fits {
                    return Err(wrong(at, "param", format!("{} does not fit here", p.label)));
                }
                Ok(stand_in(p, k))
            }
            (Val::Text(t), Kind::Text | Kind::List) => {
                if t.is_empty() {
                    return Err(wrong(at, "empty", "a value is missing"));
                }
                if bad(t) {
                    return Err(wrong(at, "text", "a text that cannot be searched for"));
                }
                Ok(quote(t))
            }
            (Val::Number(n), Kind::Number | Kind::Real | Kind::Duration) => {
                if n.is_empty() {
                    return Err(wrong(at, "empty", "a value is missing"));
                }
                let plain = n.strip_prefix('-').filter(|_| kind != Kind::Duration);
                let digits = plain.unwrap_or(n);
                let end = digits
                    .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                    .unwrap_or(digits.len());
                let (num, unit) = digits.split_at(end);
                let ok = num.starts_with(|c: char| c.is_ascii_digit())
                    && num.ends_with(|c: char| c.is_ascii_digit())
                    && num.matches('.').count() <= 1
                    && match kind {
                        Kind::Duration => gvnix_sql::literal::dur(num, unit).is_ok(),
                        Kind::Number if !unit.is_empty() => {
                            gvnix_sql::literal::size(num, unit).is_ok()
                        }
                        _ => unit.is_empty(),
                    };
                if !ok || bad(n) {
                    return Err(wrong(at, "number", format!("{n:?} is not a number here")));
                }
                Ok(n.clone())
            }
            (Val::Time(t), Kind::Time) => match gvnix_sql::timetext::parse(t) {
                Some(_) if !bad(t) => Ok(quote(t)),
                _ => Err(wrong(at, "time", format!("{t:?} is not a date"))),
            },
            _ => Err(wrong(at, "value", "a value of another kind")),
        }
    }
}

/// The same filter in one form: without empty groups and groups of one, and without what a
/// condition cannot have.
fn normal(n: &Node) -> Option<Node> {
    match n {
        Node::Sql { .. } => Some(n.clone()),
        Node::Cond {
            field,
            op,
            values,
            any_case,
            unknown,
        } => {
            let mut values = values.clone();
            let mut any = *any_case;
            match op {
                Op::Is | Op::IsNot | Op::OneOf | Op::NotOneOf if any => {
                    for v in &mut values {
                        match v {
                            Val::Text(t) => *t = t.to_lowercase(),
                            Val::Number(_) => any = false,
                            _ => {}
                        }
                    }
                }
                Op::Matches | Op::NotMatches => {
                    if let Some(Val::Text(t)) = values.first_mut()
                        && let Some(r) = t.strip_prefix("(?i)")
                    {
                        *t = r.to_string();
                        any = true;
                    }
                }
                Op::Contains
                | Op::NotContains
                | Op::Starts
                | Op::NotStarts
                | Op::Ends
                | Op::NotEnds
                | Op::Is
                | Op::IsNot
                | Op::OneOf
                | Op::NotOneOf => {}
                _ => any = false,
            }
            Some(Node::Cond {
                field: field.clone(),
                op: *op,
                values,
                any_case: any,
                unknown: *unknown && op.negative(),
            })
        }
        Node::Group {
            join,
            items,
            unknown,
        } => {
            let mut items: Vec<Node> = items.iter().filter_map(normal).collect();
            if items.is_empty() {
                return None;
            }
            if *join == Join::None
                && let [
                    Node::Group {
                        join: Join::Any,
                        items: inner,
                        ..
                    },
                ] = items.as_slice()
            {
                items = inner.clone();
            }
            // x is not a, or has no value: one condition
            if *join != Join::All
                && let [
                    Node::Cond {
                        field,
                        op,
                        values,
                        any_case,
                        unknown: false,
                    },
                    Node::Cond {
                        field: f2,
                        op: Op::HasNone,
                        ..
                    },
                ] = items.as_slice()
                && op.negative()
                && field == f2
            {
                items = vec![Node::Cond {
                    field: field.clone(),
                    op: *op,
                    values: values.clone(),
                    any_case: *any_case,
                    unknown: true,
                }];
            }
            if *join != Join::None && items.len() == 1 {
                return items.pop();
            }
            Some(Node::Group {
                join: *join,
                items,
                unknown: *unknown && *join == Join::None,
            })
        }
    }
}

/// Puts a filter into a command, in place of the one it has.
pub fn write(
    argv: &[String],
    params: Option<&[Param]>,
    fields: &[Field],
    new: &Filter,
) -> Result<Written, Wrong> {
    let no = |e: String| wrong(&[], "command", e);
    let form = Form(params);
    let src = source(argv, &form).map_err(no)?;
    let (old, was, sorts) = read_source(&src, &form, fields).map_err(no)?;
    let mut parts = src.parts.clone();
    if new.root != old.root {
        let w = Writer {
            form: &form,
            fields,
            was,
        };
        parts.filter = w.node(&new.root, &mut Vec::new())?.map(|t| t.0);
    }
    if new.sort != old.sort {
        let olds = match &src.parts.order_by {
            Some(o) => split::items(o).map_err(|e| no(e.to_string()))?,
            None => Vec::new(),
        };
        let mut out = Vec::new();
        for s in &new.sort {
            if let Some(i) = old.sort.iter().position(|o| o == s) {
                out.push(olds[i].clone());
                continue;
            }
            match s {
                Sort::By { field, desc }
                    if sorts.contains(field) || fields.iter().any(|f| f.name == *field) =>
                {
                    let f = if sorts.contains(field) {
                        ident(field)
                    } else {
                        field_sql(field)
                    };
                    out.push(format!("{f}{}", if *desc { " DESC" } else { "" }));
                }
                _ => return Err(wrong(&[], "sort", "it cannot be sorted by that")),
            }
        }
        parts.order_by = (!out.is_empty()).then(|| out.join(", "));
    }
    if new.limit != old.limit {
        parts.limit = match &new.limit {
            None => None,
            Some(Val::Number(n)) if n.parse::<u32>().is_ok() => Some(n.clone()),
            Some(v @ Val::Param(_)) => {
                let w = Writer {
                    form: &form,
                    fields,
                    was: Vec::new(),
                };
                Some(w.value(v, Kind::Number, &[])?)
            }
            _ => return Err(wrong(&[], "limit", "not a whole number")),
        };
    }
    let sql = parts.to_string();
    if !sql.is_empty() {
        // what a person sees in the builder must be what the query means
        let check = Source {
            at: src.at,
            parts: split::clauses(&sql).map_err(|e| no(e.to_string()))?,
            sql: sql.clone(),
        };
        let (again, _, _) = read_source(&check, &form, fields).map_err(no)?;
        if normal(&again.root) != normal(&new.root)
            || again.sort != new.sort
            || again.limit != new.limit
        {
            return Err(no("this filter cannot be written as SQL".into()));
        }
    }
    let end = |a: &[String]| a.iter().position(|w| w == "--").unwrap_or(a.len());
    let put = |query: &str| {
        let mut a = argv.to_vec();
        let q = form.put(query);
        match (src.at, query.is_empty()) {
            (Some((i, true)), false) => a[i] = format!("--sql={q}"),
            (Some((i, false)), false) => a[i + 1] = q,
            (Some((i, glued)), true) => {
                a.drain(i..=i + usize::from(!glued));
            }
            (None, false) => {
                let e = end(&a);
                // before --select, so that a query can name fields it does not show
                let e = a[..e]
                    .iter()
                    .position(|w| w == "--select" || w.starts_with("--select="))
                    .unwrap_or(e);
                a.splice(e..e, ["--sql".to_string(), q]);
            }
            (None, true) => {}
        }
        a
    };
    let same = parts == src.parts;
    let argv_new = if same { argv.to_vec() } else { put(&sql) };
    let mut count = put(&Clauses {
        order_by: None,
        limit: None,
        offset: None,
        ..parts
    }
    .to_string());
    while let Some(i) = count[..end(&count)]
        .iter()
        .position(|w| w == "--select" || w.starts_with("--select="))
    {
        let words = if count[i] == "--select" { 2 } else { 1 };
        count.drain(i..(i + words).min(count.len()));
    }
    let e = end(&count);
    count.splice(
        e..e,
        ["--sql".into(), "SELECT count(*) AS matches".to_string()],
    );
    Ok(Written {
        argv: argv_new,
        sql: form.put(&sql),
        count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snippets::join_command as line;
    use gvnix_core::{FieldCost, FieldDef, LogicalType as T, Rng, Schema, SchemaId};
    use gvnix_sql::{Env, Scope, bind_predicate};

    fn fields() -> Vec<Field> {
        super::fields(
            &serde_json::json!({"schema": {"fields": [
                {"name": "path", "type": "Path", "doc": "", "platforms": ["linux", "windows"]},
                {"name": "name", "type": "Path", "doc": ""},
                {"name": "group", "type": "Str", "doc": ""},
                {"name": "size", "type": "U64", "doc": "bytes"},
                {"name": "pcpu", "type": "F64", "doc": ""},
                {"name": "mtime", "type": "Time", "doc": ""},
                {"name": "cputime", "type": "Dur", "doc": ""},
                {"name": "is_total", "type": "Bool", "doc": ""},
                {"name": "args", "type": "List", "doc": ""},
                {"name": "mode", "type": "Mode", "doc": ""},
                {"name": "atime", "type": "Time", "doc": "", "platforms": ["macos"]},
            ]}}),
            "linux",
        )
    }

    fn words(line: &str) -> Vec<String> {
        crate::snippets::split_command(line).unwrap()
    }

    fn params() -> Vec<Param> {
        serde_json::from_value(serde_json::json!([
            {"name": "path", "label": "Folder", "type": "path"},
            {"name": "min", "label": "Larger than", "type": "size"},
            {"name": "limit", "label": "How many", "type": "int"},
            {"name": "age", "label": "Older than", "type": "duration"},
            {"name": "name", "label": "Name", "type": "text"},
            {"name": "lvl", "label": "Level", "type": "choice", "choices": ["4", "5"]},
        ]))
        .unwrap()
    }

    fn cond(field: &str, op: Op, values: Vec<Val>) -> Node {
        Node::Cond {
            field: field.into(),
            op,
            values,
            any_case: false,
            unknown: false,
        }
    }
    fn text(t: &str) -> Val {
        Val::Text(t.into())
    }
    fn number(t: &str) -> Val {
        Val::Number(t.into())
    }

    #[test]
    fn the_fields_of_a_command() {
        let names: Vec<_> = fields().into_iter().map(|f| f.name).collect();
        assert_eq!(
            names.join(" "),
            "path name group size pcpu mtime cputime is_total args dirname(path) ext(name)"
        );
    }

    #[test]
    fn reads_what_people_write() {
        let argv = words(
            r#"find {path} --sql "WHERE size > {min} AND lower(ext(name)) IN ('iso', 'zip') AND mtime > now() - {age} AND name ILIKE '%a!_b%' ESCAPE '!' AND comm = 1 AND (\"group\" <> 'x' OR \"group\" IS NULL) AND NOT (is_total OR path LIKE '%' || {name:sql} || '%') ORDER BY size DESC, recv + 1 LIMIT {limit}" --select path"#,
        );
        let p = params();
        let r = read(&argv, Some(&p), &fields()).unwrap();
        let Node::Group { join, items, .. } = &r.filter.root else {
            panic!()
        };
        assert_eq!(*join, Join::All);
        assert_eq!(
            items[0],
            cond("size", Op::More, vec![Val::Param("min".into())])
        );
        assert_eq!(
            items[2],
            cond("mtime", Op::InLast, vec![Val::Param("age".into())])
        );
        let any = |field: &str, op, values| Node::Cond {
            field: field.into(),
            op,
            values,
            any_case: true,
            unknown: false,
        };
        assert_eq!(
            items[1],
            any("ext(name)", Op::OneOf, vec![text("iso"), text("zip")])
        );
        assert_eq!(items[3], any("name", Op::Contains, vec![text("a_b")]));
        assert_eq!(
            items[4],
            Node::Sql {
                text: "comm = 1".into()
            }
        );
        assert_eq!(
            items[5],
            Node::Cond {
                field: "group".into(),
                op: Op::IsNot,
                values: vec![text("x")],
                any_case: false,
                unknown: true
            }
        );
        assert_eq!(
            items[6],
            Node::Group {
                join: Join::None,
                items: vec![
                    cond("is_total", Op::Yes, vec![]),
                    cond("path", Op::Contains, vec![Val::Param("name".into())])
                ],
                unknown: false
            }
        );
        assert_eq!(
            r.filter.sort,
            [
                Sort::By {
                    field: "size".into(),
                    desc: true
                },
                Sort::Sql("recv + 1".into())
            ]
        );
        assert_eq!(r.filter.limit, Some(Val::Param("limit".into())));

        // nothing changed: letter for letter
        let w = write(&argv, Some(&p), &fields(), &r.filter).unwrap();
        assert_eq!(w.argv, argv);
        assert!(!line(&w.count).contains("--select"), "{:?}", w.count);
        assert!(!line(&w.count).contains("LIMIT"), "{:?}", w.count);

        // one more condition: the others stay as they were written
        let mut f = r.filter.clone();
        let Node::Group { items, .. } = &mut f.root else {
            panic!()
        };
        items.push(cond("name", Op::Contains, vec![text("50% {off}")]));
        let w = write(&argv, Some(&p), &fields(), &f).unwrap();
        let q = &w.argv[3];
        assert!(q.contains("AND comm = 1 AND"), "{q}");
        assert!(
            q.contains(r"AND name LIKE '%50!% {{off}}%' ESCAPE '!' ORDER BY size DESC, recv + 1 LIMIT {limit}"),
            "{q}"
        );
        assert_eq!(read(&w.argv, Some(&p), &fields()).unwrap().filter, f);
    }

    #[test]
    fn a_command_without_a_query_gets_one_and_loses_it() {
        let f = |items| Filter {
            root: Node::Group {
                join: Join::All,
                items,
                unknown: false,
            },
            sort: vec![Sort::By {
                field: "group".into(),
                desc: false,
            }],
            limit: Some(number("5")),
        };
        let argv = words("grep -n --select path x -- a b");
        let w = write(
            &argv,
            None,
            &fields(),
            &f(vec![cond("size", Op::More, vec![number("1.5M")])]),
        )
        .unwrap();
        assert_eq!(
            line(&w.argv),
            r#"grep -n --sql "WHERE size > 1.5M ORDER BY group LIMIT 5" --select path x -- a b"#
        );
        assert_eq!(
            line(&w.count),
            r#"grep -n --sql "WHERE size > 1.5M" x --sql "SELECT count(*) AS matches" -- a b"#
        );
        let empty = Filter {
            root: Node::Group {
                join: Join::Any,
                items: vec![],
                unknown: false,
            },
            sort: vec![],
            limit: None,
        };
        assert_eq!(write(&w.argv, None, &fields(), &empty).unwrap().argv, argv);
        assert!(
            read(
                &words("ps --sql 'pid > 1' --sql 'pid < 9'"),
                None,
                &fields()
            )
            .is_err()
        );
        assert!(read(&words("ps --sql @mine"), None, &fields()).is_err());
    }

    #[test]
    fn a_wrong_value_is_told_with_its_place() {
        let argv = words("find .");
        let tell = |n: Node| {
            let root = Node::Group {
                join: Join::All,
                items: vec![
                    cond("size", Op::More, vec![number("1")]),
                    Node::Group {
                        join: Join::Any,
                        items: vec![n],
                        unknown: false,
                    },
                ],
                unknown: false,
            };
            let f = Filter {
                root,
                sort: vec![],
                limit: None,
            };
            let e = write(&argv, None, &fields(), &f).err().expect("refused");
            assert_eq!(e.at, [1, 0], "{e:?}");
            e.code
        };
        for (n, code) in [
            (cond("size", Op::More, vec![number("")]), "empty"),
            (cond("size", Op::More, vec![]), "empty"),
            (cond("size", Op::More, vec![number("5x")]), "number"),
            (cond("size", Op::More, vec![number("1 OR 1=1")]), "number"),
            (cond("size", Op::More, vec![text("1")]), "value"),
            (cond("cputime", Op::More, vec![number("5")]), "number"),
            (
                cond("mtime", Op::Since, vec![Val::Time("soon".into())]),
                "time",
            ),
            (cond("name", Op::Matches, vec![text("(")]), "pattern"),
            (cond("name", Op::More, vec![text("x")]), "op"),
            (cond("nope", Op::Is, vec![text("x")]), "field"),
            (cond("a = 1 OR b", Op::Is, vec![text("x")]), "field"),
            (
                cond("size", Op::More, vec![Val::Param("min".into())]),
                "param",
            ),
            (
                Node::Sql {
                    text: "1 = 1".into(),
                },
                "changed",
            ),
        ] {
            assert_eq!(tell(n.clone()), code, "{n:?}");
        }
    }

    // ---- random filters against a second, simple implementation ----

    const NOW: i64 = 1_767_225_600 * 1_000_000_000;
    const TEXTS: [&str; 14] = [
        "a", "A", "report", "Report", "50%", "a_b", "aXb", "!", "it's", "{x}", "É é", "\\", "x\ny",
        "''\"--",
    ];
    const NUMBERS: [(&str, u64); 5] = [
        ("0", 0),
        ("7", 7),
        ("1K", 1024),
        ("1.5K", 1536),
        ("2KB", 2000),
    ];
    const DAYS: [i64; 4] = [0, 1, 7, 30];

    /// text, list, number, time (days ago), yes or no, length of time (minutes), decimals
    #[derive(Clone, Debug)]
    struct Row(
        Option<String>,
        Option<Vec<String>>,
        Option<u64>,
        Option<i64>,
        Option<bool>,
        Option<i64>,
        Option<f64>,
    );

    fn pick<'a, X>(r: &Rng, v: &'a [X]) -> &'a X {
        &v[usize::try_from(r.below(v.len() as u64)).unwrap()]
    }

    fn some<X>(r: &Rng, x: X) -> Option<X> {
        (r.below(4) > 0).then_some(x)
    }

    /// A regular expression, and the same said without one.
    type Same = fn(&str) -> bool;
    const PATTERNS: [(&str, Same); 10] = [
        ("^a", |s| s.starts_with('a')),
        ("b$", |s| s.ends_with('b')),
        ("a.*b", |s| {
            s.split('\n')
                .any(|l| l.find('a').is_some_and(|i| l[i + 1..].contains('b')))
        }),
        ("[0-9]+%", |s| {
            s.chars()
                .zip(s.chars().skip(1))
                .any(|(a, b)| a.is_ascii_digit() && b == '%')
        }),
        ("report|!", |s| s.contains("report") || s.contains('!')),
        ("^(a|a_b)$", |s| s == "a" || s == "a_b"),
        (r"\\", |s| s.contains('\\')),
        ("'", |s| s.contains('\'')),
        (r"^\{x\}", |s| s.starts_with("{x}")),
        ("a{2}", |s| s.contains("aa")),
    ];
    /// Days as a person chooses them, and their beginning by a clock 5 hours 30 before UTC.
    const DATES: [(&str, i64); 3] = [("2025-12-01", 30), ("2025-12-24", 7), ("2025-12-31", 0)];
    const HOUR: i64 = 3_600 * 1_000_000_000;

    fn random_cond(r: &Rng) -> Node {
        if r.below(3) == 0 {
            return random_other(r);
        }
        use Op::*;
        let t = |r: &Rng| text(pick::<&str>(r, &TEXTS));
        let n = |r: &Rng| number(pick(r, &NUMBERS).0);
        let (field, op, values) = match r.below(6) {
            0 | 1 => {
                let op = *pick(
                    r,
                    &[
                        Contains,
                        NotContains,
                        Starts,
                        NotStarts,
                        Ends,
                        NotEnds,
                        Is,
                        IsNot,
                        OneOf,
                        NotOneOf,
                        HasValue,
                        HasNone,
                    ],
                );
                let values = match op {
                    HasValue | HasNone => vec![],
                    OneOf | NotOneOf => vec![t(r), t(r)],
                    _ => vec![t(r)],
                };
                ("group", op, values)
            }
            2 => (
                "args",
                *pick(
                    r,
                    &[Contains, NotContains, Starts, NotStarts, Ends, NotEnds],
                ),
                vec![t(r)],
            ),
            3 => {
                let op = *pick(r, &[Is, IsNot, More, AtLeast, Less, AtMost, Between, OneOf]);
                let two = matches!(op, Between | OneOf);
                let values = if two { vec![n(r), n(r)] } else { vec![n(r)] };
                ("size", op, values)
            }
            4 => {
                let op = *pick(r, &[InLast, NotInLast]);
                (
                    "mtime",
                    op,
                    vec![number(&format!("{}d", pick(r, &DAYS[1..])))],
                )
            }
            _ => ("is_total", *pick(r, &[Yes, No]), vec![]),
        };
        Node::Cond {
            field: field.into(),
            op,
            values,
            any_case: r.below(2) == 0,
            unknown: r.below(2) == 0,
        }
    }

    fn random_other(r: &Rng) -> Node {
        use Op::*;
        let (field, op, values) = match r.below(4) {
            0 => (
                *pick(r, &["group", "args"]),
                *pick(r, &[Matches, NotMatches]),
                vec![text(pick(r, &PATTERNS).0)],
            ),
            1 => {
                let op = *pick(r, &[Since, Before, Between]);
                let day = |r: &Rng, end: bool| {
                    let clock = if end { "23:59:59.999999999" } else { "00:00" };
                    Val::Time(format!("{} {clock}+05:30", pick(r, &DATES).0))
                };
                let values = match op {
                    Between => vec![day(r, false), day(r, true)],
                    _ => vec![day(r, false)],
                };
                ("mtime", op, values)
            }
            2 => {
                let op = *pick(r, &[More, AtLeast, Less, AtMost, Between]);
                let n = |r: &Rng| number(pick::<&str>(r, &["1h", "90m", "2d", "30s"]));
                let values = if op == Between {
                    vec![n(r), n(r)]
                } else {
                    vec![n(r)]
                };
                ("cputime", op, values)
            }
            _ => {
                let op = *pick(r, &[Is, IsNot, More, AtLeast, Less, AtMost, Between]);
                let n = |r: &Rng| number(pick::<&str>(r, &["0", "2.5", "50", "-1", "99.9"]));
                let values = if op == Between {
                    vec![n(r), n(r)]
                } else {
                    vec![n(r)]
                };
                ("pcpu", op, values)
            }
        };
        Node::Cond {
            field: field.into(),
            op,
            values,
            any_case: r.below(2) == 0,
            unknown: r.below(2) == 0,
        }
    }

    fn random_group(r: &Rng, depth: u32) -> Node {
        let items = (0..r.below(4))
            .map(|_| {
                if depth > 0 && r.below(3) == 0 {
                    random_group(r, depth - 1)
                } else {
                    random_cond(r)
                }
            })
            .collect();
        Node::Group {
            join: *pick(r, &[Join::All, Join::Any, Join::None]),
            items,
            unknown: r.below(2) == 0,
        }
    }

    /// Yes, no, or not known; `None` outside for a group that asks nothing.
    #[expect(clippy::option_option, reason = "nothing asked, and not known")]
    fn oracle(n: &Node, row: &Row) -> Option<Option<bool>> {
        match n {
            Node::Sql { .. } => unreachable!(),
            Node::Group {
                join,
                items,
                unknown,
            } => {
                let v: Vec<Option<bool>> = items.iter().filter_map(|i| oracle(i, row)).collect();
                if v.is_empty() {
                    return None;
                }
                let any = if v.contains(&Some(true)) {
                    Some(true)
                } else if v.contains(&None) {
                    None
                } else {
                    Some(false)
                };
                Some(match join {
                    Join::Any => any,
                    Join::None if *unknown => Some(any != Some(true)),
                    Join::None => any.map(|b| !b),
                    Join::All if v.contains(&Some(false)) => Some(false),
                    Join::All if v.contains(&None) => None,
                    Join::All => Some(true),
                })
            }
            Node::Cond {
                field,
                op,
                values,
                any_case,
                unknown,
            } => {
                let known = match field.as_str() {
                    "group" => row.0.is_some(),
                    "args" => row.1.is_some(),
                    "size" => row.2.is_some(),
                    "mtime" => row.3.is_some(),
                    "cputime" => row.5.is_some(),
                    "pcpu" => row.6.is_some(),
                    _ => row.4.is_some(),
                };
                match op {
                    Op::HasValue => return Some(Some(known)),
                    Op::HasNone => return Some(Some(!known)),
                    _ if !known => return Some((*unknown && op.negative()).then_some(true)),
                    _ => {}
                }
                let fold = |s: &str| {
                    if *any_case {
                        s.to_lowercase()
                    } else {
                        s.into()
                    }
                };
                let hay = fold(&match field.as_str() {
                    "args" => row.1.clone().unwrap().join(" "),
                    _ => row.0.clone().unwrap_or_default(),
                });
                let needles: Vec<String> = values
                    .iter()
                    .map(|v| match v {
                        Val::Text(t) => fold(t),
                        _ => String::new(),
                    })
                    .collect();
                let nums: Vec<u64> = values
                    .iter()
                    .filter_map(|v| match v {
                        Val::Number(t) => NUMBERS.iter().find(|n| n.0 == t).map(|n| n.1),
                        _ => None,
                    })
                    .collect();
                if matches!(op, Op::Matches | Op::NotMatches) {
                    let Val::Text(p) = &values[0] else { panic!() };
                    let same = PATTERNS.iter().find(|x| x.0 == p).unwrap().1;
                    return Some(Some(same(&hay) == (*op == Op::Matches)));
                }
                if let Val::Time(_) = values.first().unwrap_or(&Val::Text(String::new())) {
                    // the hours from the start of a day in India to the row's time
                    let from = |v: &Val| {
                        let Val::Time(t) = v else { panic!() };
                        let ago = DATES.iter().find(|d| t.starts_with(d.0)).unwrap().1;
                        // NOW is 05:30 on 1 January there; the row is an hour older than its days
                        (ago + 1) * 24 * 60 + 330 - (row.3.unwrap() * 24 + 1) * 60
                    };
                    let a = from(&values[0]);
                    return Some(Some(match op {
                        Op::Since => a >= 0,
                        Op::Before => a < 0,
                        _ => a >= 0 && from(&values[1]) < 24 * 60,
                    }));
                }
                if matches!(field.as_str(), "cputime" | "pcpu") {
                    let of = |v: &Val| {
                        let Val::Number(t) = v else { panic!() };
                        match t.as_str() {
                            "1h" => 60.0,
                            "90m" => 90.0,
                            "2d" => 2880.0,
                            "30s" => 0.5,
                            t => t.parse::<f64>().unwrap(),
                        }
                    };
                    #[expect(clippy::cast_precision_loss, reason = "small numbers")]
                    let x = match field.as_str() {
                        "pcpu" => row.6.unwrap(),
                        _ => row.5.unwrap() as f64,
                    };
                    let a = of(&values[0]);
                    #[expect(clippy::float_cmp, reason = "the same literals")]
                    return Some(Some(match op {
                        Op::Is => x == a,
                        Op::IsNot => x != a,
                        Op::More => x > a,
                        Op::AtLeast => x >= a,
                        Op::Less => x < a,
                        Op::AtMost => x <= a,
                        _ => a <= x && x <= of(&values[1]),
                    }));
                }
                let size = row.2.unwrap_or_default();
                let is_size = field == "size";
                let days = || match &values[0] {
                    Val::Number(t) => t.trim_end_matches('d').parse::<i64>().unwrap(),
                    _ => unreachable!(),
                };
                Some(Some(match op {
                    Op::Contains => hay.contains(&needles[0]),
                    Op::NotContains => !hay.contains(&needles[0]),
                    Op::Starts => hay.starts_with(&needles[0]),
                    Op::NotStarts => !hay.starts_with(&needles[0]),
                    Op::Ends => hay.ends_with(&needles[0]),
                    Op::NotEnds => !hay.ends_with(&needles[0]),
                    Op::Is if is_size => size == nums[0],
                    Op::IsNot if is_size => size != nums[0],
                    Op::OneOf if is_size => nums.contains(&size),
                    Op::Is => hay == needles[0],
                    Op::IsNot => hay != needles[0],
                    Op::OneOf => needles.contains(&hay),
                    Op::NotOneOf => !needles.contains(&hay),
                    Op::More => size > nums[0],
                    Op::AtLeast => size >= nums[0],
                    Op::Less => size < nums[0],
                    Op::AtMost => size <= nums[0],
                    Op::Between => nums[0] <= size && size <= nums[1],
                    // a row's time is an hour older than its days
                    Op::InLast => row.3.unwrap() < days(),
                    Op::NotInLast => row.3.unwrap() >= days(),
                    Op::Yes => row.4 == Some(true),
                    Op::No => row.4 == Some(false),
                    _ => unreachable!(),
                }))
            }
        }
    }

    #[test]
    fn random_filters_mean_what_they_say() {
        let seed = Rng::os_seed();
        let r = Rng::new(seed);
        let f = |n: &str, t| FieldDef::new(n, t, FieldCost::Free, "test");
        let schema = Schema::new(
            SchemaId::new("test.t", "1"),
            vec![
                f("group", T::Str),
                f("args", T::List),
                f("size", T::U64),
                f("mtime", T::Time),
                f("is_total", T::Bool),
                f("cputime", T::Dur),
                f("pcpu", T::F64),
            ],
        );
        let word = |r: &Rng| {
            let mut s = String::new();
            for _ in 0..=r.below(2) {
                s.push_str(pick::<&str>(r, &TEXTS));
            }
            s
        };
        let mut seen = [0u32; 2];
        for i in 0..4000 {
            let root = random_group(&r, 3);
            let filter = Filter {
                root,
                sort: vec![],
                limit: None,
            };
            let params = params();
            let form = (i % 2 == 0).then_some(params.as_slice());
            let base = words("find .");
            let at = |m: &str| format!("seed {seed}, filter {i}: {m}\n{:?}", filter.root);
            let w = write(&base, form, &fields(), &filter)
                .unwrap_or_else(|e| panic!("{}", at(&format!("{e:?}"))));
            // through the command line that a tab keeps
            let argv = words(&line(&w.argv));
            assert_eq!(argv, w.argv, "{}", at("the line"));
            let back = read(&argv, form, &fields()).unwrap();
            assert_eq!(
                normal(&back.filter.root),
                normal(&filter.root),
                "{}",
                at(&w.sql)
            );
            let sql = match argv.get(3) {
                Some(q) => Form(form).take(q).unwrap(),
                None => {
                    assert_eq!(normal(&filter.root), None);
                    continue;
                }
            };
            let q = parse_fragment(&sql).unwrap();
            let p = bind_predicate(&q.filter.unwrap(), &Scope::new(&schema))
                .unwrap_or_else(|e| panic!("{}", at(&e.to_string())));
            for _ in 0..8 {
                let row = Row(
                    some(&r, word(&r)),
                    some(&r, vec![word(&r), word(&r)]),
                    some(&r, pick(&r, &NUMBERS).1),
                    some(&r, *pick(&r, &DAYS)),
                    some(&r, r.below(2) == 0),
                    some(&r, *pick(&r, &[0, 1, 60, 90, 2880, 5000])),
                    some(&r, *pick(&r, &[0.0, 2.5, 50.0, -1.0, 99.9, 100.0])),
                );
                let v = |x: Option<Value>| x.unwrap_or(Value::Null);
                let strs = |l: &Vec<String>| {
                    Value::List(l.iter().map(|s| Value::from(s.as_str())).collect())
                };
                let day = 86_400 * 1_000_000_000;
                let cells = [
                    v(row.0.as_deref().map(Value::from)),
                    v(row.1.as_ref().map(strs)),
                    v(row.2.map(Value::U64)),
                    v(row.3.map(|d| Value::Time(NOW - d * day - day / 24))),
                    v(row.4.map(Value::Bool)),
                    v(row.5.map(|m| Value::Dur(m * HOUR / 60))),
                    v(row.6.map(Value::F64)),
                ];
                let got = p.eval(&cells, &Env::new(NOW)) == Value::Bool(true);
                let want = oracle(&filter.root, &row) == Some(Some(true));
                assert_eq!(got, want, "{} {row:?}", at(&w.sql));
                seen[usize::from(want)] += 1;
            }
        }
        // the comparison would say nothing if all rows were kept, or none
        assert!(seen[0] > 3000 && seen[1] > 3000, "{seen:?}");
    }
}
