//! Binding: names resolved against a schema, types checked (plan-time errors with the
//! field and position, 02 §5), constants folded, patterns compiled. Then evaluation over
//! one row, with three-valued logic (`Absent`/`Null` are unknown).

use crate::SqlError;
use crate::ast::{BinOp, CastTy, Expr, Pos, UnOp};
use crate::func::{Env, FunctionRegistry, ScalarFn};
use crate::like::Like;
use crate::types::Ty;
use crate::value_ops::{self, Tri};
use gvnix_core::{FieldId, PlatformSet, Schema, Value};
use std::sync::Arc;

/// What names resolve against.
#[derive(Clone, Copy, Debug)]
pub struct Scope<'a> {
    pub schema: &'a Schema,
    pub registry: &'a FunctionRegistry,
    /// The platform the query runs on: a field that never exists here is a plan-time error.
    pub platform: PlatformSet,
}

impl<'a> Scope<'a> {
    pub fn new(schema: &'a Schema) -> Scope<'a> {
        Scope {
            schema,
            registry: FunctionRegistry::builtin(),
            platform: PlatformSet::current(),
        }
    }
}

/// A compiled `LIKE` pattern, or one computed per row.
#[derive(Clone, Debug)]
pub enum LikePat {
    Const(Arc<Like>),
    Dynamic {
        pattern: Box<BExpr>,
        escape: Option<char>,
        fold: bool,
    },
}

/// A compiled `REGEXP`, or one computed per row.
#[derive(Clone, Debug)]
pub enum RegexPat {
    Const(Arc<regex::bytes::Regex>),
    Dynamic(Box<BExpr>),
}

/// A bound expression.
#[derive(Clone)]
pub enum BExpr {
    Const(Value),
    Field(FieldId),
    Index(Box<BExpr>, Box<BExpr>),
    Not(Box<BExpr>),
    Neg(Box<BExpr>),
    And(Box<BExpr>, Box<BExpr>),
    Or(Box<BExpr>, Box<BExpr>),
    Cmp(BinOp, Box<BExpr>, Box<BExpr>),
    Arith(BinOp, Box<BExpr>, Box<BExpr>),
    Concat(Box<BExpr>, Box<BExpr>),
    Like {
        expr: Box<BExpr>,
        pat: LikePat,
        negated: bool,
    },
    Regexp {
        expr: Box<BExpr>,
        pat: RegexPat,
        negated: bool,
    },
    InList {
        expr: Box<BExpr>,
        list: Vec<BExpr>,
        negated: bool,
    },
    IsNull {
        expr: Box<BExpr>,
        negated: bool,
    },
    IsAbsent {
        expr: Box<BExpr>,
        negated: bool,
    },
    IsBool {
        expr: Box<BExpr>,
        value: bool,
        negated: bool,
    },
    Call {
        f: Arc<dyn ScalarFn>,
        args: Vec<BExpr>,
    },
    Cast(Box<BExpr>, CastTy),
    Case {
        operand: Option<Box<BExpr>>,
        whens: Vec<(BExpr, BExpr)>,
        otherwise: Option<Box<BExpr>>,
    },
}

impl std::fmt::Debug for BExpr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BExpr::Const(v) => write!(f, "Const({v:?})"),
            BExpr::Field(i) => write!(f, "Field({i})"),
            BExpr::Call { f: func, args } => write!(f, "{}({args:?})", func.name()),
            BExpr::Cmp(op, l, r) | BExpr::Arith(op, l, r) => {
                write!(f, "({l:?} {} {r:?})", op.symbol())
            }
            BExpr::And(l, r) => write!(f, "({l:?} AND {r:?})"),
            BExpr::Or(l, r) => write!(f, "({l:?} OR {r:?})"),
            BExpr::Not(e) => write!(f, "NOT {e:?}"),
            _ => f.write_str("BExpr(..)"),
        }
    }
}

/// A bound expression and its type.
#[derive(Clone, Debug)]
pub struct Bound {
    pub expr: BExpr,
    pub ty: Ty,
}

fn err(message: impl Into<String>, pos: Pos) -> SqlError {
    SqlError {
        message: message.into(),
        pos,
    }
}

fn type_err(what: &str, e: &Expr, ty: Ty, want: &str) -> SqlError {
    err(format!("{what} needs {want}, but {e} is {ty}"), e.pos())
}

/// Binds `e` against `scope`.
pub fn bind(e: &Expr, scope: &Scope<'_>) -> Result<Bound, SqlError> {
    let b = bind_inner(e, scope)?;
    Ok(fold(b))
}

/// Binds a condition (`WHERE`, `HAVING`, a route rule): it must be boolean.
pub fn bind_predicate(e: &Expr, scope: &Scope<'_>) -> Result<BExpr, SqlError> {
    let b = bind(e, scope)?;
    if !matches!(b.ty, Ty::Bool | Ty::Null | Ty::Any) {
        return Err(type_err("a condition", e, b.ty, "a boolean"));
    }
    Ok(b.expr)
}

fn field(path: &str, quoted: bool, pos: Pos, scope: &Scope<'_>) -> Result<Bound, SqlError> {
    let s = scope.schema;
    let Some(id) = s.field_id(path) else {
        if quoted {
            // SQLite's rule: a double-quoted name that is no field is a string.
            return Ok(Bound {
                expr: BExpr::Const(Value::Str(path.into())),
                ty: Ty::Text,
            });
        }
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        return Err(err(
            format!("unknown field '{path}' (fields: {})", names.join(", ")),
            pos,
        ));
    };
    let def = &s.fields[id as usize];
    if !def.platforms.contains(scope.platform) {
        let here = scope.platform.names().join(",");
        return Err(err(
            format!("field '{path}' is not available on {here}"),
            pos,
        ));
    }
    if !s.is_present(id) {
        return Err(err(
            format!("field '{path}' is not computed by this stage"),
            pos,
        ));
    }
    Ok(Bound {
        expr: BExpr::Field(id),
        ty: Ty::of(def.ty),
    })
}

/// Turns a text constant compared with a time into a time.
fn coerce_time(other: Ty, b: &mut Bound, src: &Expr) -> Result<(), SqlError> {
    if other != Ty::Time || b.ty != Ty::Text {
        return Ok(());
    }
    if let BExpr::Const(Value::Str(s)) = &b.expr {
        let t = crate::timetext::parse(s).ok_or_else(|| {
            err(
                format!("'{s}' is not a time (write YYYY-MM-DD[ HH:MM[:SS]][Z|±HH:MM])"),
                src.pos(),
            )
        })?;
        b.expr = BExpr::Const(Value::Time(t));
        b.ty = Ty::Time;
    }
    Ok(())
}

fn comparable(l: &Bound, r: &Bound, le: &Expr, re: &Expr) -> Result<(), SqlError> {
    if l.ty.comparable(r.ty) {
        return Ok(());
    }
    let hint = match (l.ty, r.ty) {
        (Ty::Text, t) | (t, Ty::Text) if t.is_numeric() => {
            let text = if l.ty == Ty::Text { le } else { re };
            format!(" (use CAST({text} AS INTEGER))")
        }
        _ => String::new(),
    };
    Err(err(
        format!("cannot compare {le} ({}) with {re} ({}){hint}", l.ty, r.ty),
        le.pos(),
    ))
}

fn bx(b: Bound) -> Box<BExpr> {
    Box::new(b.expr)
}

fn arith_ty(op: BinOp, l: Ty, r: Ty) -> Option<Ty> {
    use Ty::*;
    if l == Null || r == Null {
        return Some(match (l, r) {
            (Null, Null) => Null,
            (Null, t) | (t, Null) => {
                if t == Time && op == BinOp::Sub {
                    Any
                } else {
                    t
                }
            }
            _ => Null,
        });
    }
    if l == Any || r == Any {
        return Some(Any);
    }
    Some(match (op, l, r) {
        (_, Int, Int) => Int,
        (_, Int | Float, Int | Float) => Float,
        (BinOp::Add, Time, Dur) | (BinOp::Add, Dur, Time) | (BinOp::Sub, Time, Dur) => Time,
        (BinOp::Sub, Time, Time) => Dur,
        (BinOp::Add | BinOp::Sub, Dur, Dur) => Dur,
        (BinOp::Mul, Dur, Int | Float) | (BinOp::Mul, Int | Float, Dur) => Dur,
        (BinOp::Div, Dur, Int | Float) => Dur,
        // api-0.145: a ratio of durations, `(now() - mtime) / 1d` = the age in days
        (BinOp::Div, Dur, Dur) => Float,
        _ => return None,
    })
}

fn bind_inner(e: &Expr, scope: &Scope<'_>) -> Result<Bound, SqlError> {
    Ok(match e {
        Expr::Lit(v, _) => Bound {
            ty: match v {
                Value::Null | Value::Absent => Ty::Null,
                Value::Bool(_) => Ty::Bool,
                Value::I64(_) | Value::U64(_) => Ty::Int,
                Value::F64(_) => Ty::Float,
                Value::Str(_) | Value::Bytes(_) => Ty::Text,
                Value::Time(_) => Ty::Time,
                Value::Dur(_) => Ty::Dur,
                Value::List(_) => Ty::List,
                Value::Map(_) => Ty::Map,
            },
            expr: BExpr::Const(v.clone()),
        },
        Expr::Field { path, quoted, pos } => field(path, *quoted, *pos, scope)?,
        Expr::Index { base, index, pos } => {
            let b = bind_inner(base, scope)?;
            let i = bind_inner(index, scope)?;
            if !matches!(b.ty, Ty::List | Ty::Any | Ty::Null) {
                return Err(err(format!("{base} is {}, not a list", b.ty), *pos));
            }
            if !matches!(i.ty, Ty::Int | Ty::Any | Ty::Null) {
                return Err(type_err("a list index", index, i.ty, "an integer"));
            }
            Bound {
                expr: BExpr::Index(bx(b), bx(i)),
                ty: Ty::Any,
            }
        }
        Expr::Unary { op, expr, .. } => {
            let b = bind_inner(expr, scope)?;
            match op {
                UnOp::Not => {
                    if !matches!(b.ty, Ty::Bool | Ty::Null | Ty::Any) {
                        return Err(type_err("NOT", expr, b.ty, "a boolean"));
                    }
                    Bound {
                        expr: BExpr::Not(bx(b)),
                        ty: Ty::Bool,
                    }
                }
                UnOp::Neg => {
                    if !matches!(b.ty, Ty::Int | Ty::Float | Ty::Dur | Ty::Null | Ty::Any) {
                        return Err(type_err("'-'", expr, b.ty, "a number or a duration"));
                    }
                    let ty = b.ty;
                    Bound {
                        expr: BExpr::Neg(bx(b)),
                        ty,
                    }
                }
            }
        }
        Expr::Binary { op, l, r, pos } => {
            let mut lb = bind_inner(l, scope)?;
            let mut rb = bind_inner(r, scope)?;
            match op {
                BinOp::And | BinOp::Or => {
                    for (b, x) in [(&lb, l), (&rb, r)] {
                        if !matches!(b.ty, Ty::Bool | Ty::Null | Ty::Any) {
                            return Err(type_err(op.symbol(), x, b.ty, "booleans"));
                        }
                    }
                    let (a, c) = (bx(lb), bx(rb));
                    Bound {
                        expr: if *op == BinOp::And {
                            BExpr::And(a, c)
                        } else {
                            BExpr::Or(a, c)
                        },
                        ty: Ty::Bool,
                    }
                }
                op if op.is_comparison() => {
                    coerce_time(rb.ty, &mut lb, l)?;
                    coerce_time(lb.ty, &mut rb, r)?;
                    comparable(&lb, &rb, l, r)?;
                    Bound {
                        expr: BExpr::Cmp(*op, bx(lb), bx(rb)),
                        ty: Ty::Bool,
                    }
                }
                BinOp::Concat => Bound {
                    expr: BExpr::Concat(bx(lb), bx(rb)),
                    ty: Ty::Text,
                },
                _ => {
                    let ty = arith_ty(*op, lb.ty, rb.ty).ok_or_else(|| {
                        // a time and a bare number: say how a duration is written
                        let hint = match (lb.ty, rb.ty) {
                            (Ty::Time, n) | (n, Ty::Time) if n.is_numeric() => {
                                " (a duration has a unit: 1h, 30m, 7d, or INTERVAL '1 hour')"
                            }
                            _ => "",
                        };
                        err(
                            format!(
                                "cannot apply '{}' to {l} ({}) and {r} ({}){hint}",
                                op.symbol(),
                                lb.ty,
                                rb.ty
                            ),
                            *pos,
                        )
                    })?;
                    Bound {
                        expr: BExpr::Arith(*op, bx(lb), bx(rb)),
                        ty,
                    }
                }
            }
        }
        Expr::Like {
            expr,
            pattern,
            escape,
            negated,
            case_insensitive,
            ..
        } => {
            let b = bind_inner(expr, scope)?;
            let p = fold(bind_inner(pattern, scope)?);
            let name = if *case_insensitive { "ILIKE" } else { "LIKE" };
            if !matches!(b.ty, Ty::Text | Ty::List | Ty::Null | Ty::Any) {
                return Err(type_err(name, expr, b.ty, "text"));
            }
            if !matches!(p.ty, Ty::Text | Ty::Null | Ty::Any) {
                return Err(type_err(
                    &format!("a {name} pattern"),
                    pattern,
                    p.ty,
                    "text",
                ));
            }
            let pat = match &p.expr {
                BExpr::Const(v) if v.as_bytes().is_some() => LikePat::Const(Arc::new(
                    Like::new(v.as_bytes().unwrap_or_default(), *escape, *case_insensitive)
                        .map_err(|m| err(m, pattern.pos()))?,
                )),
                _ => LikePat::Dynamic {
                    pattern: bx(p),
                    escape: *escape,
                    fold: *case_insensitive,
                },
            };
            Bound {
                expr: BExpr::Like {
                    expr: bx(b),
                    pat,
                    negated: *negated,
                },
                ty: Ty::Bool,
            }
        }
        Expr::Regexp {
            expr,
            pattern,
            negated,
            ..
        } => {
            let b = bind_inner(expr, scope)?;
            let p = fold(bind_inner(pattern, scope)?);
            if !matches!(b.ty, Ty::Text | Ty::List | Ty::Null | Ty::Any) {
                return Err(type_err("REGEXP", expr, b.ty, "text"));
            }
            if !matches!(p.ty, Ty::Text | Ty::Null | Ty::Any) {
                return Err(type_err("a REGEXP pattern", pattern, p.ty, "text"));
            }
            let pat = match &p.expr {
                BExpr::Const(Value::Str(s)) => {
                    RegexPat::Const(Arc::new(regex::bytes::Regex::new(s).map_err(|e| {
                        err(
                            format!("invalid regular expression '{s}': {}", regex_message(&e)),
                            pattern.pos(),
                        )
                    })?))
                }
                _ => RegexPat::Dynamic(bx(p)),
            };
            Bound {
                expr: BExpr::Regexp {
                    expr: bx(b),
                    pat,
                    negated: *negated,
                },
                ty: Ty::Bool,
            }
        }
        Expr::Between {
            expr,
            low,
            high,
            negated,
            ..
        } => {
            let b = bind_inner(expr, scope)?;
            let mut lo = bind_inner(low, scope)?;
            let mut hi = bind_inner(high, scope)?;
            coerce_time(b.ty, &mut lo, low)?;
            coerce_time(b.ty, &mut hi, high)?;
            comparable(&b, &lo, expr, low)?;
            comparable(&b, &hi, expr, high)?;
            let x = b.expr;
            let both = BExpr::And(
                Box::new(BExpr::Cmp(BinOp::Ge, Box::new(x.clone()), bx(lo))),
                Box::new(BExpr::Cmp(BinOp::Le, Box::new(x), bx(hi))),
            );
            Bound {
                expr: if *negated {
                    BExpr::Not(Box::new(both))
                } else {
                    both
                },
                ty: Ty::Bool,
            }
        }
        Expr::InList {
            expr,
            list,
            negated,
            ..
        } => {
            let b = bind_inner(expr, scope)?;
            let mut items = Vec::with_capacity(list.len());
            for x in list {
                let mut xb = bind_inner(x, scope)?;
                coerce_time(b.ty, &mut xb, x)?;
                comparable(&b, &xb, expr, x)?;
                items.push(fold(xb).expr);
            }
            Bound {
                expr: BExpr::InList {
                    expr: bx(b),
                    list: items,
                    negated: *negated,
                },
                ty: Ty::Bool,
            }
        }
        Expr::IsNull { expr, negated, .. } => Bound {
            expr: BExpr::IsNull {
                expr: bx(bind_inner(expr, scope)?),
                negated: *negated,
            },
            ty: Ty::Bool,
        },
        Expr::IsAbsent { expr, negated, .. } => {
            // A field this stage does not compute is ABSENT by definition: allow it here.
            let b = match &**expr {
                Expr::Field { path, .. } => match scope.schema.field_id(path) {
                    Some(id) => Bound {
                        expr: BExpr::Field(id),
                        ty: Ty::of(scope.schema.fields[id as usize].ty),
                    },
                    None => bind_inner(expr, scope)?,
                },
                _ => bind_inner(expr, scope)?,
            };
            Bound {
                expr: BExpr::IsAbsent {
                    expr: bx(b),
                    negated: *negated,
                },
                ty: Ty::Bool,
            }
        }
        Expr::IsBool {
            expr,
            value,
            negated,
            ..
        } => {
            let b = bind_inner(expr, scope)?;
            if !matches!(b.ty, Ty::Bool | Ty::Null | Ty::Any) {
                return Err(type_err("IS TRUE/FALSE", expr, b.ty, "a boolean"));
            }
            Bound {
                expr: BExpr::IsBool {
                    expr: bx(b),
                    value: *value,
                    negated: *negated,
                },
                ty: Ty::Bool,
            }
        }
        Expr::Call {
            name,
            args,
            star,
            distinct,
            pos,
        } => {
            if scope.registry.is_aggregate(name) {
                return Err(err(
                    format!("aggregate function {name}() is not allowed here"),
                    *pos,
                ));
            }
            let Some(f) = scope.registry.scalar(name) else {
                let what = if scope.registry.table(name).is_some() {
                    "is a table function, not allowed here"
                } else {
                    "is not a known function (see `gvnix help functions`)"
                };
                return Err(err(format!("{name}() {what}"), *pos));
            };
            if *star || *distinct {
                return Err(err(
                    format!("{name}() is not an aggregate: '*' and DISTINCT are not allowed"),
                    *pos,
                ));
            }
            let bound: Vec<Bound> = args
                .iter()
                .map(|a| bind_inner(a, scope))
                .collect::<Result<_, _>>()?;
            let tys: Vec<Ty> = bound.iter().map(|b| b.ty).collect();
            let ty = f.check(&tys).map_err(|m| err(m, *pos))?;
            if f.name() == "regexp_like" {
                return bind_regexp_like(args, scope, *pos);
            }
            // has_mode()'s bits, when written out, are checked before anything runs
            if f.name() == "has_mode"
                && let Some(a) = args.get(1)
                && let BExpr::Const(Value::Str(bits)) = &fold(bind_inner(a, scope)?).expr
                && crate::func::parse_mode_bits(bits).is_none()
            {
                return Err(err(
                    format!(
                        "has_mode(): invalid mode bits '{bits}' (octal such as '4000', '/6000' for any of them, or 'u+s', 'g+s', 'o+w', '+t')"
                    ),
                    a.pos(),
                ));
            }
            if f.name() == "regexp_expr" {
                return bind_regexp_expr(args, bound);
            }
            Bound {
                expr: BExpr::Call {
                    f: f.clone(),
                    args: bound.into_iter().map(|b| b.expr).collect(),
                },
                ty,
            }
        }
        Expr::Cast { expr, ty, .. } => {
            let b = bind_inner(expr, scope)?;
            Bound {
                expr: BExpr::Cast(bx(b), *ty),
                ty: match ty {
                    CastTy::Int => Ty::Int,
                    CastTy::Float => Ty::Float,
                    CastTy::Text => Ty::Text,
                    CastTy::Bool => Ty::Bool,
                },
            }
        }
        Expr::Case {
            operand,
            whens,
            otherwise,
            pos,
        } => {
            let op = operand.as_ref().map(|o| bind_inner(o, scope)).transpose()?;
            let mut ty = Ty::Null;
            let mut out = Vec::with_capacity(whens.len());
            for (w, t) in whens {
                let mut wb = bind_inner(w, scope)?;
                match &op {
                    Some(o) => {
                        coerce_time(o.ty, &mut wb, w)?;
                        comparable(o, &wb, operand.as_deref().unwrap_or(w), w)?;
                    }
                    None => {
                        if !matches!(wb.ty, Ty::Bool | Ty::Null | Ty::Any) {
                            return Err(type_err("WHEN", w, wb.ty, "a boolean"));
                        }
                    }
                }
                let tb = bind_inner(t, scope)?;
                ty = ty
                    .unify(tb.ty)
                    .ok_or_else(|| err(format!("CASE mixes {ty} and {} ({t})", tb.ty), *pos))?;
                out.push((wb.expr, tb.expr));
            }
            let other = otherwise
                .as_ref()
                .map(|o| bind_inner(o, scope))
                .transpose()?;
            if let Some(o) = &other {
                ty = ty
                    .unify(o.ty)
                    .ok_or_else(|| err(format!("CASE mixes {ty} and {}", o.ty), *pos))?;
            }
            Bound {
                expr: BExpr::Case {
                    operand: op.map(bx),
                    whens: out,
                    otherwise: other.map(bx),
                },
                ty,
            }
        }
    })
}

/// `regex`'s multi-line syntax error, as one line.
/// `regexp_like(s, re [, flags])` is `s REGEXP re`, so a constant pattern is compiled
/// (and checked) at plan time. `flags` must be a constant made of the `regex` inline flags
/// `i` (case-insensitive), `m` (multi-line `^`/`$`), `s` (`.` matches `\n`), `x` (verbose);
/// it becomes a `(?flags)` prefix of the pattern.
fn bind_regexp_like(args: &[Expr], scope: &Scope<'_>, pos: Pos) -> Result<Bound, SqlError> {
    let mut pattern = args[1].clone();
    if let Some(fl) = args.get(2) {
        let flags = match &fold(bind_inner(fl, scope)?).expr {
            BExpr::Const(Value::Str(f)) => f.to_string(),
            BExpr::Const(Value::Null) => {
                return Ok(Bound {
                    expr: BExpr::Const(Value::Null),
                    ty: Ty::Bool,
                });
            }
            _ => {
                return Err(err(
                    "regexp_like(): flags must be a constant text such as 'i'".to_string(),
                    fl.pos(),
                ));
            }
        };
        if let Some(c) = flags.chars().find(|c| !"imsx".contains(*c)) {
            return Err(err(
                format!("regexp_like(): unknown flag '{c}' (use i, m, s or x)"),
                fl.pos(),
            ));
        }
        if !flags.is_empty() {
            pattern = Expr::binary(BinOp::Concat, Expr::lit(format!("(?{flags})")), pattern);
        }
    }
    bind_inner(
        &Expr::Regexp {
            expr: Box::new(args[0].clone()),
            pattern: Box::new(pattern),
            negated: false,
            pos,
        },
        scope,
    )
}

/// `regexp_expr(s, '/p1/ or (not /p2/i and /p3/)')` (02 §5.1): the pattern expression is
/// parsed at plan time into a tree of `REGEXP` tests on `s`, each atom compiled on its own,
/// joined by the usual three-valued, short-circuiting `AND`/`OR`/`NOT`. A NULL `s` gives NULL.
fn bind_regexp_expr(args: &[Expr], mut bound: Vec<Bound>) -> Result<Bound, SqlError> {
    let pat_pos = args[1].pos();
    let text = match &fold(bound.remove(1)).expr {
        BExpr::Const(Value::Str(t)) => t.to_string(),
        BExpr::Const(Value::Null) => {
            return Ok(Bound {
                expr: BExpr::Const(Value::Null),
                ty: Ty::Bool,
            });
        }
        _ => {
            return Err(err(
                "regexp_expr(): the pattern expression must be a constant text such as '/a/ and not /b/'",
                pat_pos,
            ));
        }
    };
    let subject = bound.remove(0).expr;
    let tree = crate::pattern::parse(&text).map_err(|e| {
        err(
            format!("regexp_expr(): pattern column {}: {}", e.col, e.message),
            pat_pos,
        )
    })?;
    fn build(t: &crate::pattern::PatExpr, subject: &BExpr, pos: Pos) -> Result<BExpr, SqlError> {
        use crate::pattern::PatExpr as P;
        Ok(match t {
            P::Atom { re, col } => {
                let r = regex::bytes::Regex::new(re).map_err(|e| {
                    err(
                        format!(
                            "regexp_expr(): pattern column {col}: invalid regular expression '{re}': {}",
                            regex_message(&e)
                        ),
                        pos,
                    )
                })?;
                BExpr::Regexp {
                    expr: bx(Bound {
                        expr: subject.clone(),
                        ty: Ty::Text,
                    }),
                    pat: RegexPat::Const(Arc::new(r)),
                    negated: false,
                }
            }
            P::Not(x) => BExpr::Not(Box::new(build(x, subject, pos)?)),
            P::And(a, b) => BExpr::And(
                Box::new(build(a, subject, pos)?),
                Box::new(build(b, subject, pos)?),
            ),
            P::Or(a, b) => BExpr::Or(
                Box::new(build(a, subject, pos)?),
                Box::new(build(b, subject, pos)?),
            ),
        })
    }
    Ok(Bound {
        expr: build(&tree, &subject, pat_pos)?,
        ty: Ty::Bool,
    })
}

fn regex_message(e: &regex::Error) -> String {
    match e {
        regex::Error::Syntax(s) => s
            .lines()
            .rev()
            .find(|l| l.trim_start().starts_with("error:"))
            .map(|l| {
                l.trim_start()
                    .trim_start_matches("error:")
                    .trim()
                    .to_string()
            })
            .unwrap_or_else(|| s.lines().last().unwrap_or("").trim().to_string()),
        other => other.to_string(),
    }
}

impl BExpr {
    /// Whether a volatile function (`random()`) is called anywhere in the expression: such a
    /// term is never pushed into an upstream applet (02 §5.2).
    pub fn is_volatile(&self) -> bool {
        let sub = |x: &BExpr| x.is_volatile();
        match self {
            BExpr::Const(_) | BExpr::Field(_) => false,
            BExpr::Call { f, args } => f.volatile() || args.iter().any(sub),
            BExpr::Index(a, b)
            | BExpr::And(a, b)
            | BExpr::Or(a, b)
            | BExpr::Cmp(_, a, b)
            | BExpr::Arith(_, a, b)
            | BExpr::Concat(a, b) => a.is_volatile() || b.is_volatile(),
            BExpr::Not(a) | BExpr::Neg(a) | BExpr::Cast(a, _) => a.is_volatile(),
            BExpr::IsNull { expr, .. }
            | BExpr::IsBool { expr, .. }
            | BExpr::IsAbsent { expr, .. } => expr.is_volatile(),
            BExpr::Like { expr, pat, .. } => {
                expr.is_volatile()
                    || matches!(pat, LikePat::Dynamic { pattern, .. } if pattern.is_volatile())
            }
            BExpr::Regexp { expr, pat, .. } => {
                expr.is_volatile() || matches!(pat, RegexPat::Dynamic(p) if p.is_volatile())
            }
            BExpr::InList { expr, list, .. } => expr.is_volatile() || list.iter().any(sub),
            BExpr::Case {
                operand,
                whens,
                otherwise,
            } => {
                operand.as_ref().is_some_and(|o| o.is_volatile())
                    || whens
                        .iter()
                        .any(|(w, t)| w.is_volatile() || t.is_volatile())
                    || otherwise.as_ref().is_some_and(|o| o.is_volatile())
            }
        }
    }

    /// Whether the expression has no field reference and nothing impure.
    pub fn is_constant(&self) -> bool {
        self.is_const()
    }

    fn is_const(&self) -> bool {
        match self {
            BExpr::Const(_) => true,
            BExpr::Field(_) => false,
            BExpr::Call { f, args } => f.pure() && args.iter().all(BExpr::is_const),
            BExpr::Index(a, b)
            | BExpr::And(a, b)
            | BExpr::Or(a, b)
            | BExpr::Cmp(_, a, b)
            | BExpr::Arith(_, a, b)
            | BExpr::Concat(a, b) => a.is_const() && b.is_const(),
            BExpr::Not(a) | BExpr::Neg(a) | BExpr::Cast(a, _) => a.is_const(),
            BExpr::IsNull { expr, .. } | BExpr::IsBool { expr, .. } => expr.is_const(),
            // ABSENT depends on the row by definition
            BExpr::IsAbsent { .. } => false,
            BExpr::Like { expr, pat, .. } => {
                expr.is_const()
                    && match pat {
                        LikePat::Const(_) => true,
                        LikePat::Dynamic { pattern, .. } => pattern.is_const(),
                    }
            }
            BExpr::Regexp { expr, pat, .. } => {
                expr.is_const()
                    && match pat {
                        RegexPat::Const(_) => true,
                        RegexPat::Dynamic(p) => p.is_const(),
                    }
            }
            BExpr::InList { expr, list, .. } => expr.is_const() && list.iter().all(BExpr::is_const),
            BExpr::Case {
                operand,
                whens,
                otherwise,
            } => {
                operand.as_ref().is_none_or(|o| o.is_const())
                    && whens.iter().all(|(w, t)| w.is_const() && t.is_const())
                    && otherwise.as_ref().is_none_or(|o| o.is_const())
            }
        }
    }

    /// The value for `row` (field ids index into it).
    pub fn eval(&self, row: &[Value], env: &Env) -> Value {
        static ABSENT: Value = Value::Absent;
        match self {
            BExpr::Const(v) => v.clone(),
            BExpr::Field(i) => row.get(*i as usize).unwrap_or(&ABSENT).clone(),
            BExpr::Index(b, i) => {
                let (b, i) = (b.eval(row, env), i.eval(row, env));
                match (b, i.as_i64()) {
                    (Value::List(l), Some(n)) if n >= 0 => {
                        l.get(n as usize).cloned().unwrap_or(Value::Null)
                    }
                    _ => Value::Null,
                }
            }
            BExpr::Not(e) => Tri::of(&e.eval(row, env)).negate().value(),
            BExpr::Neg(e) => value_ops::neg(&e.eval(row, env)),
            BExpr::And(l, r) => {
                let a = Tri::of(&l.eval(row, env));
                if a == Tri::False {
                    return Value::Bool(false);
                }
                match (a, Tri::of(&r.eval(row, env))) {
                    (_, Tri::False) => Value::Bool(false),
                    (Tri::True, Tri::True) => Value::Bool(true),
                    _ => Value::Null,
                }
            }
            BExpr::Or(l, r) => {
                let a = Tri::of(&l.eval(row, env));
                if a == Tri::True {
                    return Value::Bool(true);
                }
                match (a, Tri::of(&r.eval(row, env))) {
                    (_, Tri::True) => Value::Bool(true),
                    (Tri::False, Tri::False) => Value::Bool(false),
                    _ => Value::Null,
                }
            }
            BExpr::Cmp(op, l, r) => {
                value_ops::cmp_op(*op, &l.eval(row, env), &r.eval(row, env)).value()
            }
            BExpr::Arith(op, l, r) => value_ops::arith(*op, &l.eval(row, env), &r.eval(row, env)),
            BExpr::Concat(l, r) => value_ops::concat(&l.eval(row, env), &r.eval(row, env)),
            BExpr::Like { expr, pat, negated } => {
                let v = searched(expr.eval(row, env));
                let Some(text) = v.as_bytes() else {
                    return Value::Null;
                };
                let m = match pat {
                    LikePat::Const(l) => l.matches(text),
                    LikePat::Dynamic {
                        pattern,
                        escape,
                        fold,
                    } => {
                        let p = pattern.eval(row, env);
                        let Some(pb) = p.as_bytes() else {
                            return Value::Null;
                        };
                        match Like::new(pb, *escape, *fold) {
                            Ok(l) => l.matches(text),
                            Err(_) => return Value::Null,
                        }
                    }
                };
                Value::Bool(m != *negated)
            }
            BExpr::Regexp { expr, pat, negated } => {
                let v = searched(expr.eval(row, env));
                let Some(text) = v.as_bytes() else {
                    return Value::Null;
                };
                let m = match pat {
                    RegexPat::Const(re) => re.is_match(text),
                    RegexPat::Dynamic(p) => {
                        let p = p.eval(row, env);
                        let Some(pb) = p.as_bytes() else {
                            return Value::Null;
                        };
                        match crate::func::cached_regex(pb, |re| re.map(|r| r.is_match(text))) {
                            Some(m) => m,
                            None => return Value::Null,
                        }
                    }
                };
                Value::Bool(m != *negated)
            }
            BExpr::InList {
                expr,
                list,
                negated,
            } => {
                let v = expr.eval(row, env);
                let mut unknown = v.is_unknown();
                let mut found = false;
                if !unknown {
                    for x in list {
                        match value_ops::cmp_op(BinOp::Eq, &v, &x.eval(row, env)) {
                            Tri::True => {
                                found = true;
                                break;
                            }
                            Tri::Unknown => unknown = true,
                            Tri::False => {}
                        }
                    }
                }
                let t = if found {
                    Tri::True
                } else if unknown {
                    Tri::Unknown
                } else {
                    Tri::False
                };
                if *negated { t.negate() } else { t }.value()
            }
            BExpr::IsNull { expr, negated } => {
                Value::Bool(expr.eval(row, env).is_unknown() != *negated)
            }
            BExpr::IsAbsent { expr, negated } => {
                Value::Bool(expr.eval(row, env).is_absent() != *negated)
            }
            BExpr::IsBool {
                expr,
                value,
                negated,
            } => {
                let is = Tri::of(&expr.eval(row, env)) == Tri::from_bool(*value);
                Value::Bool(is != *negated)
            }
            BExpr::Call { f, args } => {
                let vals: Vec<Value> = args.iter().map(|a| a.eval(row, env)).collect();
                f.call(&vals, env)
            }
            BExpr::Cast(e, ty) => value_ops::cast(&e.eval(row, env), *ty),
            BExpr::Case {
                operand,
                whens,
                otherwise,
            } => {
                let op = operand.as_ref().map(|o| o.eval(row, env));
                for (w, t) in whens {
                    let hit = match &op {
                        Some(o) => value_ops::cmp_op(BinOp::Eq, o, &w.eval(row, env)).is_true(),
                        None => Tri::of(&w.eval(row, env)).is_true(),
                    };
                    if hit {
                        return t.eval(row, env);
                    }
                }
                otherwise.as_ref().map_or(Value::Null, |o| o.eval(row, env))
            }
        }
    }

    /// Whether a condition holds for `row` (only TRUE does: unknown falls through).
    pub fn test(&self, row: &[Value], env: &Env) -> bool {
        Tri::of(&self.eval(row, env)).is_true()
    }

    /// Field ids this expression reads.
    pub fn field_ids(&self) -> Vec<FieldId> {
        let mut v = Vec::new();
        self.visit_fields(&mut |i| {
            if !v.contains(&i) {
                v.push(i);
            }
        });
        v
    }

    fn visit_fields(&self, f: &mut dyn FnMut(FieldId)) {
        match self {
            BExpr::Const(_) => {}
            BExpr::Field(i) => f(*i),
            BExpr::Index(a, b)
            | BExpr::And(a, b)
            | BExpr::Or(a, b)
            | BExpr::Cmp(_, a, b)
            | BExpr::Arith(_, a, b)
            | BExpr::Concat(a, b) => {
                a.visit_fields(f);
                b.visit_fields(f);
            }
            BExpr::Not(a) | BExpr::Neg(a) | BExpr::Cast(a, _) => a.visit_fields(f),
            BExpr::IsNull { expr, .. }
            | BExpr::IsAbsent { expr, .. }
            | BExpr::IsBool { expr, .. } => expr.visit_fields(f),
            BExpr::Like { expr, pat, .. } => {
                expr.visit_fields(f);
                if let LikePat::Dynamic { pattern, .. } = pat {
                    pattern.visit_fields(f);
                }
            }
            BExpr::Regexp { expr, pat, .. } => {
                expr.visit_fields(f);
                if let RegexPat::Dynamic(p) = pat {
                    p.visit_fields(f);
                }
            }
            BExpr::InList { expr, list, .. } => {
                expr.visit_fields(f);
                for x in list {
                    x.visit_fields(f);
                }
            }
            BExpr::Call { args, .. } => {
                for a in args {
                    a.visit_fields(f);
                }
            }
            BExpr::Case {
                operand,
                whens,
                otherwise,
            } => {
                if let Some(o) = operand {
                    o.visit_fields(f);
                }
                for (w, t) in whens {
                    w.visit_fields(f);
                    t.visit_fields(f);
                }
                if let Some(o) = otherwise {
                    o.visit_fields(f);
                }
            }
        }
    }
}

/// Evaluates a constant expression once.
fn fold(b: Bound) -> Bound {
    if matches!(b.expr, BExpr::Const(_)) || !b.expr.is_const() {
        return b;
    }
    let v = b.expr.eval(&[], &Env::default());
    Bound {
        expr: BExpr::Const(v),
        ty: b.ty,
    }
}

/// What a text test looks at: of a list (`ps`'s args), its parts joined by spaces.
fn searched(v: Value) -> Value {
    let Value::List(l) = &v else { return v };
    let mut out = Vec::new();
    for (i, x) in l.iter().enumerate() {
        if i > 0 {
            out.push(b' ');
        }
        match x.as_bytes() {
            Some(b) => out.extend_from_slice(b),
            None => out.extend(value_ops::to_text(x).unwrap_or_default()),
        }
    }
    Value::Bytes(out.into())
}
