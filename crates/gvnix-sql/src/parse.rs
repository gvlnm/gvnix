//! Fragment parsing (02 §5, C3.3): the `sqlparser` crate parses, after a token-level
//! rewrite that makes a fragment a full query.
//!
//! - The `FROM` is implicit. `WHERE size > 1M`, `ORDER BY size DESC LIMIT 5` and a bare
//!   condition (`size > 1M`: the leading `WHERE` is optional) become `SELECT * FROM
//!   __input …`; `SELECT a, b …` gets ` FROM __input` after its select list.
//! - Size and duration literals (`1M`, `7d`: a number followed directly by a unit) become
//!   one token each, so positions in messages stay those of the fragment.
//! - `IS [NOT] ABSENT` is gvnix's (02 §5).
//!
//! The rewritten tokens keep their spans; inserted tokens have none.

use crate::SqlError;
use crate::ast::{BinOp, CastTy, Expr, OrderItem, Pos, Query, SelectItem, UnOp};
use gvnix_core::Value;
use sqlparser::ast as sp;
use sqlparser::ast::Spanned;
use sqlparser::dialect::GenericDialect;
use sqlparser::keywords::Keyword;
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::{Token, TokenWithSpan, Tokenizer, Whitespace};

/// The name of the implicit input in the rewritten query.
const INPUT: &str = "__input";
/// Placeholder text that carries a duration literal through the parser.
const DUR: &str = "$__gvnix_dur:";
/// Deepest nesting the parser accepts (its own default is 50).
const RECURSION_LIMIT: usize = 64;
/// Operators and keywords in one fragment: more would be a list of values, for `IN (…)`.
const MAX_OPERATORS: usize = 6000;
/// Deepest tree after parsing. `AND` and `OR` hardly count (see [`chain`]); `a + b + c …` does.
const MAX_DEPTH: usize = 128;

fn err(message: impl Into<String>, pos: Pos) -> SqlError {
    SqlError {
        message: message.into(),
        pos,
    }
}

fn pos_of(span: sqlparser::tokenizer::Span) -> Pos {
    Pos::new(span.start.line, span.start.column)
}

pub(crate) fn tokenize(src: &str) -> Result<Vec<TokenWithSpan>, SqlError> {
    Tokenizer::new(&GenericDialect {}, src)
        .tokenize_with_location()
        .map_err(|e| {
            err(
                strip_location(&e.message),
                Pos::new(e.location.line, e.location.column),
            )
        })
}

fn is_ws(t: &Token) -> bool {
    matches!(t, Token::Whitespace(_))
}

pub(crate) fn keyword(t: &Token) -> Option<Keyword> {
    match t {
        Token::Word(w) if w.quote_style.is_none() => Some(w.keyword),
        _ => None,
    }
}

fn kw(word: &str) -> TokenWithSpan {
    TokenWithSpan::wrap(Token::make_keyword(word))
}

fn space() -> TokenWithSpan {
    TokenWithSpan::wrap(Token::Whitespace(Whitespace::Space))
}

/// Folds `<number><unit>` pairs into one token, and `IS [NOT] ABSENT` into `IS [NOT]
/// UNKNOWN` (which the converter reads back as ABSENT; a real `IS UNKNOWN` is refused here).
fn rewrite_literals(toks: Vec<TokenWithSpan>) -> Result<Vec<TokenWithSpan>, SqlError> {
    let mut out: Vec<TokenWithSpan> = Vec::with_capacity(toks.len());
    let mut it = toks.into_iter().peekable();
    while let Some(t) = it.next() {
        if let Token::Number(n, false) = &t.token
            && let Some(TokenWithSpan {
                token: Token::Word(w),
                ..
            }) = it.peek()
            && w.quote_style.is_none()
        {
            let unit = w.value.clone();
            let pos = pos_of(t.span);
            if crate::literal::size_unit(&unit).is_some() {
                let v = crate::literal::size(n, &unit).map_err(|m| err(m, pos))?;
                let mut span = t.span;
                if let Some(next) = it.next() {
                    span.end = next.span.end;
                }
                out.push(TokenWithSpan::new(
                    Token::Number(v.to_string(), false),
                    span,
                ));
                continue;
            }
            if crate::literal::dur_unit(&unit).is_some() {
                let v = crate::literal::dur(n, &unit).map_err(|m| err(m, pos))?;
                let mut span = t.span;
                if let Some(next) = it.next() {
                    span.end = next.span.end;
                }
                out.push(TokenWithSpan::new(
                    Token::Placeholder(format!("{DUR}{v}")),
                    span,
                ));
                continue;
            }
        }
        if let Token::Placeholder(p) = &t.token {
            return Err(err(
                format!("parameters ('{p}') are not supported"),
                pos_of(t.span),
            ));
        }
        // `IS [NOT] ABSENT` / a real `IS [NOT] UNKNOWN`
        if let Token::Word(w) = &t.token
            && w.quote_style.is_none()
        {
            let prev: Vec<Keyword> = out
                .iter()
                .rev()
                .filter(|x| !is_ws(&x.token))
                .take(2)
                .filter_map(|x| keyword(&x.token))
                .collect();
            let after_is = prev.first() == Some(&Keyword::IS)
                || (prev.first() == Some(&Keyword::NOT) && prev.get(1) == Some(&Keyword::IS));
            if after_is && w.value.eq_ignore_ascii_case("absent") {
                out.push(TokenWithSpan::new(Token::make_keyword("UNKNOWN"), t.span));
                continue;
            }
            if after_is && w.keyword == Keyword::UNKNOWN {
                return Err(err(
                    "IS UNKNOWN is not supported (use IS NULL, or IS ABSENT for fields that were not computed)",
                    pos_of(t.span),
                ));
            }
        }
        out.push(t);
    }
    Ok(out)
}

/// Clauses that may follow the select list.
fn starts_clause(k: Keyword) -> bool {
    matches!(
        k,
        Keyword::WHERE
            | Keyword::GROUP
            | Keyword::HAVING
            | Keyword::ORDER
            | Keyword::LIMIT
            | Keyword::OFFSET
    )
}

/// Makes the fragment a full query with the implicit `FROM`.
fn wrap(toks: Vec<TokenWithSpan>, condition_only: bool) -> Result<Vec<TokenWithSpan>, SqlError> {
    let mut depth = 0i32;
    for t in &toks {
        match &t.token {
            Token::LParen | Token::LBracket => depth += 1,
            Token::RParen | Token::RBracket => depth -= 1,
            _ if depth == 0 => match keyword(&t.token) {
                Some(Keyword::FROM) => {
                    return Err(err(
                        "FROM is implicit: a fragment always reads the applet's output",
                        pos_of(t.span),
                    ));
                }
                Some(Keyword::JOIN | Keyword::UNION | Keyword::INTERSECT | Keyword::EXCEPT) => {
                    return Err(err(
                        format!("{} is not supported in a fragment", t.token),
                        pos_of(t.span),
                    ));
                }
                _ => {}
            },
            _ => {}
        }
        if let Token::SemiColon = t.token {
            return Err(err("one fragment per --sql (no ';')", pos_of(t.span)));
        }
    }
    let first = toks.iter().position(|t| !is_ws(&t.token));
    let Some(first) = first else {
        return Err(err("empty fragment", Pos::NONE));
    };
    let lead = keyword(&toks[first].token);
    let prefix = |with_where: bool| {
        let mut v = vec![
            kw("SELECT"),
            space(),
            TokenWithSpan::wrap(Token::Mul),
            space(),
        ];
        v.extend(from_input());
        if with_where {
            v.extend([kw("WHERE"), space()]);
        }
        v
    };
    if condition_only {
        let mut v = prefix(lead != Some(Keyword::WHERE));
        v.extend(toks);
        return Ok(v);
    }
    match lead {
        Some(Keyword::SELECT) => {
            let mut depth = 0i32;
            let mut at = toks.len();
            for (i, t) in toks.iter().enumerate().skip(first + 1) {
                match &t.token {
                    Token::LParen | Token::LBracket => depth += 1,
                    Token::RParen | Token::RBracket => depth -= 1,
                    _ if depth == 0 && keyword(&t.token).is_some_and(starts_clause) => {
                        at = i;
                        break;
                    }
                    _ => {}
                }
            }
            let mut v = toks;
            let tail = v.split_off(at);
            v.push(space());
            v.extend(from_input());
            v.extend(tail);
            Ok(v)
        }
        Some(k) if starts_clause(k) => {
            let mut v = prefix(false);
            v.extend(toks);
            Ok(v)
        }
        _ => {
            let mut v = prefix(true);
            v.extend(toks);
            Ok(v)
        }
    }
}

fn from_input() -> [TokenWithSpan; 4] {
    [
        kw("FROM"),
        space(),
        TokenWithSpan::wrap(Token::make_word(INPUT, None)),
        space(),
    ]
}

/// `"… at Line: 1, Column: 31"` → the message without it.
fn strip_location(m: &str) -> String {
    let m = m.strip_prefix("sql parser error: ").unwrap_or(m);
    match m.find(" at Line: ") {
        Some(i) => m[..i].to_string(),
        None => m.to_string(),
    }
}

fn location_of(m: &str) -> Pos {
    let Some(i) = m.find(" at Line: ") else {
        return Pos::NONE;
    };
    let rest = &m[i + " at Line: ".len()..];
    let mut nums = rest
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<u64>().unwrap_or(0));
    Pos::new(nums.next().unwrap_or(0), nums.next().unwrap_or(0))
}

fn parser_error(e: ParserError) -> SqlError {
    match e {
        ParserError::RecursionLimitExceeded => err("expression nested too deeply", Pos::NONE),
        ParserError::TokenizerError(m) | ParserError::ParserError(m) => {
            let pos = location_of(&m);
            let mut msg = strip_location(&m);
            // "Expected: an expression, found: EOF" reads better as the end of the fragment.
            if let Some(r) = msg.strip_suffix("found: EOF") {
                msg = format!("{r}found the end of the fragment");
            }
            err(msg, pos)
        }
    }
}

/// Parses one `--sql` fragment.
pub fn parse_fragment(src: &str) -> Result<Query, SqlError> {
    let mut out = parse_query(src, false)?;
    out.source = src.to_string();
    Ok(out)
}

/// Parses a condition (a route rule, 02 §6): an expression, optionally after `WHERE`.
pub fn parse_condition(src: &str) -> Result<Expr, SqlError> {
    let out = parse_query(src, true)?;
    if out.select.is_some()
        || !out.group_by.is_empty()
        || !out.order_by.is_empty()
        || out.limit.is_some()
        || out.having.is_some()
    {
        return Err(err(
            "a condition cannot have SELECT, GROUP BY, ORDER BY or LIMIT",
            Pos::NONE,
        ));
    }
    out.filter.ok_or_else(|| err("empty condition", Pos::NONE))
}

/// Parses with a stack that fits: `sqlparser` makes `a AND b AND c …` a tree as deep as it is
/// long, and walks it by recursion. What leaves here is at most [`MAX_DEPTH`] deep.
fn parse_query(src: &str, condition_only: bool) -> Result<Query, SqlError> {
    let toks = tokenize(src)?;
    let operators = toks
        .iter()
        .filter(|t| match &t.token {
            Token::Word(w) => w.quote_style.is_none() && w.keyword != Keyword::NoKeyword,
            Token::Comma | Token::Number(..) | Token::SingleQuotedString(_) => false,
            t => !is_ws(t),
        })
        .count();
    if operators > MAX_OPERATORS {
        return Err(err(
            format!(
                "too long: more than {MAX_OPERATORS} operators (a list of values can be \
                 written as name IN ('a', 'b', …))"
            ),
            Pos::NONE,
        ));
    }
    let run = || {
        let out = convert_query(*parse_tokens(toks, condition_only)?)?;
        let items = out.select.iter().flatten().filter_map(|i| match i {
            SelectItem::Expr { expr, .. } => Some(expr),
            SelectItem::Wildcard => None,
        });
        let deep = items
            .chain(&out.filter)
            .chain(&out.group_by)
            .chain(&out.having)
            .chain(out.order_by.iter().map(|o| &o.expr))
            .any(|e| deeper(e, MAX_DEPTH));
        if deep {
            return Err(err("expression nested too deeply", Pos::NONE));
        }
        Ok(out)
    };
    if operators < 40 {
        return run();
    }
    std::thread::scope(|s| {
        // only what is used becomes memory
        let t = std::thread::Builder::new()
            .stack_size(1024 * 1024 + operators * 32 * 1024)
            .spawn_scoped(s, run)
            .map_err(|e| {
                err(
                    format!("cannot start a thread to parse this: {e}"),
                    Pos::NONE,
                )
            })?;
        t.join()
            .unwrap_or_else(|_| Err(err("this cannot be parsed", Pos::NONE)))
    })
}

fn deeper(e: &Expr, than: usize) -> bool {
    than == 0 || e.children().into_iter().any(|c| deeper(c, than - 1))
}

/// `a AND b AND c …` (or `OR`), in order, as a tree that is as low as it can be: the same
/// answer, and no recursion as deep as a filter is long.
fn chain(op: BinOp, mut parts: Vec<Expr>) -> Expr {
    let right = parts.split_off(parts.len() / 2);
    let half = |mut v: Vec<Expr>| match (v.len(), v.pop()) {
        (1, Some(one)) => one,
        (_, last) => {
            v.extend(last);
            chain(op, v)
        }
    };
    let pos = parts.first().map_or(Pos::NONE, Expr::pos);
    Expr::Binary {
        op,
        l: Box::new(half(parts)),
        r: Box::new(half(right)),
        pos,
    }
}

fn parse_tokens(
    toks: Vec<TokenWithSpan>,
    condition_only: bool,
) -> Result<Box<sp::Query>, SqlError> {
    let toks = rewrite_literals(toks)?;
    let toks = wrap(toks, condition_only)?;
    let dialect = GenericDialect {};
    let mut p = Parser::new(&dialect)
        .with_recursion_limit(RECURSION_LIMIT)
        .with_tokens_with_locations(toks);
    let q = p.parse_query().map_err(parser_error)?;
    let next = p.peek_token();
    if next.token != Token::EOF {
        return Err(err(
            format!("unexpected '{}'", next.token),
            pos_of(next.span),
        ));
    }
    Ok(q)
}

fn unsupported(what: &str, pos: Pos) -> SqlError {
    err(format!("{what} is not supported"), pos)
}

fn convert_query(q: sp::Query) -> Result<Query, SqlError> {
    let pos = pos_of(q.span());
    if q.with.is_some() {
        return Err(unsupported("WITH", pos));
    }
    if q.fetch.is_some() || !q.locks.is_empty() || q.for_clause.is_some() {
        return Err(unsupported("FETCH/FOR", pos));
    }
    if q.settings.is_some() || q.format_clause.is_some() || !q.pipe_operators.is_empty() {
        return Err(unsupported("this clause", pos));
    }
    let sel = match *q.body {
        sp::SetExpr::Select(s) => *s,
        other => return Err(unsupported("this query form", pos_of(other.span()))),
    };
    let mut out = Query::default();
    // FROM: exactly the implicit input (`wrap` refused a written one).
    if sel.from.len() != 1 || !sel.from[0].joins.is_empty() {
        return Err(unsupported("FROM", pos));
    }
    if sel.top.is_some()
        || sel.into.is_some()
        || !sel.lateral_views.is_empty()
        || sel.prewhere.is_some()
        || !sel.connect_by.is_empty()
        || !sel.cluster_by.is_empty()
        || !sel.distribute_by.is_empty()
        || !sel.sort_by.is_empty()
        || !sel.named_window.is_empty()
        || sel.qualify.is_some()
        || sel.exclude.is_some()
    {
        return Err(unsupported("this SELECT clause", pos_of(sel.span())));
    }
    match sel.distinct {
        None | Some(sp::Distinct::All) => {}
        Some(sp::Distinct::Distinct) => out.distinct = true,
        Some(sp::Distinct::On(_)) => return Err(unsupported("DISTINCT ON", pos)),
    }
    // A written `SELECT` is recognised by its token having a span; the inserted one has none.
    let written_select = sel.select_token.0.span.start.line != 0;
    if written_select {
        let mut items = Vec::with_capacity(sel.projection.len());
        for it in sel.projection {
            items.push(match it {
                sp::SelectItem::Wildcard(opts) => {
                    if opts.opt_exclude.is_some()
                        || opts.opt_except.is_some()
                        || opts.opt_replace.is_some()
                        || opts.opt_rename.is_some()
                        || opts.opt_ilike.is_some()
                        || opts.opt_alias.is_some()
                    {
                        return Err(unsupported("SELECT * options", pos));
                    }
                    SelectItem::Wildcard
                }
                sp::SelectItem::UnnamedExpr(e) => SelectItem::Expr {
                    expr: expr(e)?,
                    alias: None,
                },
                sp::SelectItem::ExprWithAlias { expr: e, alias } => SelectItem::Expr {
                    expr: expr(e)?,
                    alias: Some(alias.value),
                },
                other => return Err(unsupported("this select item", pos_of(other.span()))),
            });
        }
        out.select = Some(items);
    }
    out.filter = sel.selection.map(expr).transpose()?;
    match sel.group_by {
        sp::GroupByExpr::Expressions(v, mods) => {
            if !mods.is_empty() {
                return Err(unsupported("GROUP BY modifiers", pos));
            }
            out.group_by = v.into_iter().map(expr).collect::<Result<_, _>>()?;
        }
        sp::GroupByExpr::All(_) => return Err(unsupported("GROUP BY ALL", pos)),
    }
    out.having = sel.having.map(expr).transpose()?;
    if let Some(ob) = q.order_by {
        if ob.interpolate.is_some() {
            return Err(unsupported("INTERPOLATE", pos));
        }
        match ob.kind {
            sp::OrderByKind::Expressions(v) => {
                for o in v {
                    if o.with_fill.is_some() {
                        return Err(unsupported("WITH FILL", pos));
                    }
                    let desc = match o.options.sort {
                        None | Some(sp::OrderBySort::Asc) => false,
                        Some(sp::OrderBySort::Desc) => true,
                        Some(sp::OrderBySort::Using(_)) => {
                            return Err(unsupported("ORDER BY … USING", pos_of(o.expr.span())));
                        }
                    };
                    out.order_by.push(OrderItem {
                        expr: expr(o.expr)?,
                        desc,
                        nulls_first: o.options.nulls_first,
                    });
                }
            }
            sp::OrderByKind::All(_) => return Err(unsupported("ORDER BY ALL", pos)),
        }
    }
    if let Some(lc) = q.limit_clause {
        let (limit, offset) = match lc {
            sp::LimitClause::LimitOffset {
                limit,
                offset,
                limit_by,
            } => {
                if !limit_by.is_empty() {
                    return Err(unsupported("LIMIT BY", pos));
                }
                (limit, offset.map(|o| o.value))
            }
            sp::LimitClause::OffsetCommaLimit { offset, limit } => (Some(limit), Some(offset)),
        };
        out.limit = limit.map(|e| count("LIMIT", e)).transpose()?;
        out.offset = offset.map(|e| count("OFFSET", e)).transpose()?.unwrap_or(0);
    }
    Ok(out)
}

/// A `LIMIT`/`OFFSET` count: a non-negative integer literal.
fn count(what: &str, e: sp::Expr) -> Result<u64, SqlError> {
    let pos = pos_of(e.span());
    match expr(e)? {
        Expr::Lit(Value::I64(n), _) if n >= 0 => Ok(n as u64),
        Expr::Lit(Value::U64(n), _) => Ok(n),
        _ => Err(err(
            format!("{what} needs a non-negative whole number"),
            pos,
        )),
    }
}

fn number(s: &str, pos: Pos) -> Result<Value, SqlError> {
    if let Ok(n) = s.parse::<i64>() {
        return Ok(Value::I64(n));
    }
    if let Ok(n) = s.parse::<u64>() {
        return Ok(Value::U64(n));
    }
    s.parse::<f64>()
        .map(Value::F64)
        .map_err(|_| err(format!("invalid number '{s}'"), pos))
}

fn value(v: sp::ValueWithSpan) -> Result<Expr, SqlError> {
    let pos = pos_of(v.span);
    let val = match v.value {
        sp::Value::Number(n, _) => number(&n, pos)?,
        sp::Value::SingleQuotedString(s)
        | sp::Value::EscapedStringLiteral(s)
        | sp::Value::TripleSingleQuotedString(s) => Value::Str(s.into()),
        sp::Value::DoubleQuotedString(s) => {
            // GenericDialect reads "x" as an identifier; keep the SQLite fallback anyway.
            return Ok(Expr::Field {
                path: s,
                quoted: true,
                pos,
            });
        }
        sp::Value::Boolean(b) => Value::Bool(b),
        sp::Value::Null => Value::Null,
        sp::Value::Placeholder(p) => match p.strip_prefix(DUR) {
            Some(ns) => Value::Dur(ns.parse().map_err(|_| err("invalid duration", pos))?),
            None => return Err(err(format!("parameters ('{p}') are not supported"), pos)),
        },
        other => return Err(unsupported(&format!("the literal {other}"), pos)),
    };
    Ok(Expr::Lit(val, pos))
}

fn binop(op: &sp::BinaryOperator, pos: Pos) -> Result<BinOp, SqlError> {
    use sp::BinaryOperator as B;
    Ok(match op {
        B::And => BinOp::And,
        B::Or => BinOp::Or,
        B::Eq => BinOp::Eq,
        B::NotEq => BinOp::Ne,
        B::Lt => BinOp::Lt,
        B::LtEq => BinOp::Le,
        B::Gt => BinOp::Gt,
        B::GtEq => BinOp::Ge,
        B::Plus => BinOp::Add,
        B::Minus => BinOp::Sub,
        B::Multiply => BinOp::Mul,
        B::Divide => BinOp::Div,
        B::Modulo => BinOp::Mod,
        B::StringConcat => BinOp::Concat,
        other => return Err(unsupported(&format!("the operator {other}"), pos)),
    })
}

fn bx(e: sp::Expr) -> Result<Box<Expr>, SqlError> {
    expr(e).map(Box::new)
}

fn cast_ty(t: &sp::DataType, pos: Pos) -> Result<CastTy, SqlError> {
    let name = t.to_string().to_ascii_uppercase();
    let base = name.split('(').next().unwrap_or("").trim();
    Ok(match base {
        "INT" | "INTEGER" | "BIGINT" | "SMALLINT" | "TINYINT" | "INT8" | "INT64" => CastTy::Int,
        "REAL" | "FLOAT" | "DOUBLE" | "DOUBLE PRECISION" | "FLOAT8" | "FLOAT64" => CastTy::Float,
        "TEXT" | "VARCHAR" | "STRING" | "CHAR" | "CHARACTER VARYING" => CastTy::Text,
        "BOOL" | "BOOLEAN" => CastTy::Bool,
        _ => return Err(unsupported(&format!("CAST to {name}"), pos)),
    })
}

fn escape_char(e: sp::Expr) -> Result<char, SqlError> {
    let pos = pos_of(e.span());
    match expr(e)? {
        Expr::Lit(Value::Str(s), _) if s.chars().count() == 1 => {
            Ok(s.chars().next().unwrap_or('\\'))
        }
        _ => Err(err("ESCAPE needs a single character", pos)),
    }
}

fn call(f: sp::Function, pos: Pos) -> Result<Expr, SqlError> {
    if f.over.is_some() {
        return Err(unsupported("window functions (OVER)", pos));
    }
    if f.filter.is_some() || !f.within_group.is_empty() || f.null_treatment.is_some() {
        return Err(unsupported("FILTER/WITHIN GROUP", pos));
    }
    if !matches!(f.parameters, sp::FunctionArguments::None) {
        return Err(unsupported("parametric functions", pos));
    }
    // `user`, `current_user`, `current_date`… with no parentheses are SQL's niladic
    // functions to sqlparser. gvnix has none of them, and `user` is a field (`id`'s
    // `coreutils.id@1`, api-0.58): a bare name is a field reference, as any other.
    if matches!(f.args, sp::FunctionArguments::None)
        && let [sp::ObjectNamePart::Identifier(i)] = f.name.0.as_slice()
    {
        return Ok(Expr::Field {
            path: i.value.clone(),
            quoted: i.quote_style.is_some(),
            pos,
        });
    }
    let parts: Vec<String> = f
        .name
        .0
        .iter()
        .map(|p| match p {
            sp::ObjectNamePart::Identifier(i) => Ok(i.value.to_ascii_lowercase()),
            _ => Err(unsupported("this function name", pos)),
        })
        .collect::<Result<_, _>>()?;
    let name = parts.join(".");
    let mut args = Vec::new();
    let mut star = false;
    let mut distinct = false;
    match f.args {
        sp::FunctionArguments::None => {}
        sp::FunctionArguments::Subquery(_) => return Err(unsupported("subqueries", pos)),
        sp::FunctionArguments::List(l) => {
            if !l.clauses.is_empty() {
                return Err(unsupported("clauses in a function's arguments", pos));
            }
            distinct = matches!(
                l.duplicate_treatment,
                Some(sp::DuplicateTreatment::Distinct)
            );
            for a in l.args {
                match a {
                    sp::FunctionArg::Unnamed(sp::FunctionArgExpr::Expr(e)) => args.push(expr(e)?),
                    sp::FunctionArg::Unnamed(sp::FunctionArgExpr::Wildcard) => star = true,
                    _ => return Err(unsupported("named or qualified arguments", pos)),
                }
            }
        }
    }
    if star && !args.is_empty() {
        return Err(err(format!("{name}(*) takes no other argument"), pos));
    }
    Ok(Expr::Call {
        name,
        args,
        star,
        distinct,
        pos,
    })
}

/// sqlparser's expression → ours.
/// `INTERVAL '1 hour'`, `INTERVAL '1 hour 30 minutes'`, `INTERVAL '90' MINUTE`,
/// `INTERVAL '2h'` (api-0.121): a duration, the same as the literal `1h`. Units: ns, us,
/// ms, s/sec/second, m/min/minute, h/hour, d/day, w/week (and plurals). Months and years
/// have no fixed length and are refused; `… TO …` ranges too.
fn interval(iv: sp::Interval, pos: Pos) -> Result<i64, SqlError> {
    if iv.last_field.is_some() {
        return Err(unsupported("INTERVAL … TO …", pos));
    }
    let text = match *iv.value {
        sp::Expr::Value(v) => match v.value {
            sp::Value::SingleQuotedString(s) | sp::Value::Number(s, _) => s,
            // `INTERVAL 90m`: the literal pass already made it a duration
            sp::Value::Placeholder(p) if p.starts_with(DUR) && iv.leading_field.is_none() => {
                return p[DUR.len()..]
                    .parse()
                    .map_err(|_| err("invalid duration", pos));
            }
            other => {
                return Err(err(
                    format!("INTERVAL {other}: write INTERVAL '1 hour'"),
                    pos,
                ));
            }
        },
        other => {
            return Err(err(
                format!("INTERVAL {other}: write INTERVAL '1 hour'"),
                pos,
            ));
        }
    };
    let text = match &iv.leading_field {
        Some(f) => format!("{text} {f}"),
        None => text,
    };
    interval_text(&text).map_err(|m| err(format!("INTERVAL '{text}': {m}"), pos))
}

/// The nanoseconds of `1 hour 30 minutes`, `90m`, `1.5 days`, `-2 h`.
pub(crate) fn interval_text(text: &str) -> Result<i64, String> {
    let (neg, body) = match text.trim().strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.trim()),
    };
    let b = body.as_bytes();
    let (mut i, mut total, mut parts) = (0usize, 0i64, 0);
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i == b.len() {
            break;
        }
        let n0 = i;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
            i += 1;
        }
        let num = &body[n0..i];
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let u0 = i;
        while i < b.len() && b[i].is_ascii_alphabetic() {
            i += 1;
        }
        let unit = body[u0..i].to_ascii_lowercase();
        if num.is_empty() || unit.is_empty() {
            return Err("write a number and a unit, e.g. '1 hour 30 minutes' or '90m'".into());
        }
        let short = match unit.as_str() {
            "ns" | "nanosecond" | "nanoseconds" => "ns",
            "us" | "microsecond" | "microseconds" => "us",
            "ms" | "millisecond" | "milliseconds" => "ms",
            "s" | "sec" | "secs" | "second" | "seconds" => "s",
            "m" | "min" | "mins" | "minute" | "minutes" => "m",
            "h" | "hr" | "hrs" | "hour" | "hours" => "h",
            "d" | "day" | "days" => "d",
            "w" | "week" | "weeks" => "w",
            "mon" | "month" | "months" | "y" | "year" | "years" => {
                return Err(
                    "months and years have no fixed length; use days (e.g. '30 days')".into(),
                );
            }
            other => return Err(format!("unknown unit '{other}'")),
        };
        let v = crate::literal::dur(num, short)?;
        total = total
            .checked_add(v)
            .ok_or_else(|| "the duration is out of range".to_string())?;
        parts += 1;
    }
    if parts == 0 {
        return Err("empty interval".into());
    }
    Ok(if neg { -total } else { total })
}

pub(crate) fn expr(e: sp::Expr) -> Result<Expr, SqlError> {
    let pos = pos_of(e.span());
    Ok(match e {
        sp::Expr::Identifier(i) => Expr::Field {
            path: i.value,
            quoted: i.quote_style.is_some(),
            pos,
        },
        sp::Expr::CompoundIdentifier(parts) => Expr::Field {
            quoted: parts.iter().any(|p| p.quote_style.is_some()),
            path: parts
                .into_iter()
                .map(|p| p.value)
                .collect::<Vec<_>>()
                .join("."),
            pos,
        },
        sp::Expr::CompoundFieldAccess { root, access_chain } => {
            let mut cur = expr(*root)?;
            for a in access_chain {
                cur = match a {
                    sp::AccessExpr::Dot(sp::Expr::Identifier(i)) => match cur {
                        Expr::Field { path, quoted, pos } => Expr::Field {
                            path: format!("{path}.{}", i.value),
                            quoted: quoted || i.quote_style.is_some(),
                            pos,
                        },
                        _ => return Err(unsupported("'.' after an expression", pos)),
                    },
                    sp::AccessExpr::Subscript(sp::Subscript::Index { index }) => Expr::Index {
                        base: Box::new(cur),
                        index: bx(index)?,
                        pos,
                    },
                    _ => return Err(unsupported("this field access", pos)),
                };
            }
            cur
        }
        sp::Expr::Value(v) => value(v)?,
        sp::Expr::Interval(iv) => Expr::Lit(Value::Dur(interval(iv, pos)?), pos),
        sp::Expr::Nested(e) => expr(*e)?,
        sp::Expr::UnaryOp { op, expr: inner } => match op {
            sp::UnaryOperator::Not => Expr::Unary {
                op: UnOp::Not,
                expr: bx(*inner)?,
                pos,
            },
            sp::UnaryOperator::Plus => expr(*inner)?,
            sp::UnaryOperator::Minus => match expr(*inner)? {
                // Fold a negative literal, so i64::MIN and `-7d` are literals.
                Expr::Lit(Value::I64(n), p) => Expr::Lit(
                    n.checked_neg().map_or(Value::F64(-(n as f64)), Value::I64),
                    p,
                ),
                Expr::Lit(Value::U64(n), p) if n == 1u64 << 63 => {
                    Expr::Lit(Value::I64(i64::MIN), p)
                }
                Expr::Lit(Value::U64(n), p) => Expr::Lit(Value::F64(-(n as f64)), p),
                Expr::Lit(Value::F64(x), p) => Expr::Lit(Value::F64(-x), p),
                Expr::Lit(Value::Dur(d), p) => Expr::Lit(Value::Dur(d.saturating_neg()), p),
                other => Expr::Unary {
                    op: UnOp::Neg,
                    expr: Box::new(other),
                    pos,
                },
            },
            other => return Err(unsupported(&format!("the operator {other}"), pos)),
        },
        sp::Expr::BinaryOp {
            left,
            op: op @ (sp::BinaryOperator::And | sp::BinaryOperator::Or),
            right,
        } => {
            let (mut parts, mut rest) = (vec![expr(*right)?], *left);
            loop {
                match rest {
                    sp::Expr::BinaryOp { left, op: o, right } if o == op => {
                        parts.push(expr(*right)?);
                        rest = *left;
                    }
                    first => {
                        parts.push(expr(first)?);
                        break;
                    }
                }
            }
            parts.reverse();
            chain(binop(&op, pos)?, parts)
        }
        sp::Expr::BinaryOp { left, op, right } => Expr::Binary {
            op: binop(&op, pos)?,
            l: bx(*left)?,
            r: bx(*right)?,
            pos,
        },
        sp::Expr::Like {
            negated,
            any: false,
            expr: e,
            pattern,
            escape_char: esc,
        } => return like(negated, e, pattern, esc, pos, false),
        sp::Expr::ILike {
            negated,
            any: false,
            expr: e,
            pattern,
            escape_char: esc,
        } => return like(negated, e, pattern, esc, pos, true),
        sp::Expr::RLike {
            negated,
            expr: e,
            pattern,
            ..
        } => Expr::Regexp {
            expr: bx(*e)?,
            pattern: bx(*pattern)?,
            negated,
            pos,
        },
        sp::Expr::Between {
            expr: e,
            negated,
            low,
            high,
        } => Expr::Between {
            expr: bx(*e)?,
            low: bx(*low)?,
            high: bx(*high)?,
            negated,
            pos,
        },
        sp::Expr::In {
            expr: e,
            target: sp::InTarget::List(list),
            negated,
            ..
        } => Expr::InList {
            expr: bx(*e)?,
            list: list.into_iter().map(expr).collect::<Result<_, _>>()?,
            negated,
            pos,
        },
        sp::Expr::IsNull(e) => Expr::IsNull {
            expr: bx(*e)?,
            negated: false,
            pos,
        },
        sp::Expr::IsNotNull(e) => Expr::IsNull {
            expr: bx(*e)?,
            negated: true,
            pos,
        },
        sp::Expr::IsUnknown(e) => Expr::IsAbsent {
            expr: bx(*e)?,
            negated: false,
            pos,
        },
        sp::Expr::IsNotUnknown(e) => Expr::IsAbsent {
            expr: bx(*e)?,
            negated: true,
            pos,
        },
        sp::Expr::IsTrue(e) => is_bool(*e, true, false, pos)?,
        sp::Expr::IsNotTrue(e) => is_bool(*e, true, true, pos)?,
        sp::Expr::IsFalse(e) => is_bool(*e, false, false, pos)?,
        sp::Expr::IsNotFalse(e) => is_bool(*e, false, true, pos)?,
        sp::Expr::Function(f) => call(f, pos)?,
        sp::Expr::Cast {
            expr: e,
            data_type,
            format,
            ..
        } => {
            if format.is_some() {
                return Err(unsupported("CAST … FORMAT", pos));
            }
            Expr::Cast {
                ty: cast_ty(&data_type, pos)?,
                expr: bx(*e)?,
                pos,
            }
        }
        sp::Expr::Case {
            operand,
            conditions,
            else_result,
            ..
        } => Expr::Case {
            operand: operand.map(|o| bx(*o)).transpose()?,
            whens: conditions
                .into_iter()
                .map(|w| Ok((expr(w.condition)?, expr(w.result)?)))
                .collect::<Result<_, SqlError>>()?,
            otherwise: else_result.map(|o| bx(*o)).transpose()?,
            pos,
        },
        sp::Expr::Substring {
            expr: e,
            substring_from,
            substring_for,
            ..
        } => {
            let mut args = vec![expr(*e)?];
            match substring_from {
                Some(f) => args.push(expr(*f)?),
                None => {
                    return Err(err("substr() takes 2 to 3 arguments, got 1", pos));
                }
            }
            if let Some(n) = substring_for {
                args.push(expr(*n)?);
            }
            Expr::Call {
                name: "substr".into(),
                args,
                star: false,
                distinct: false,
                pos,
            }
        }
        sp::Expr::Trim {
            trim_where: None,
            trim_what: None,
            expr: e,
            trim_characters: None,
        } => Expr::Call {
            name: "trim".into(),
            args: vec![expr(*e)?],
            star: false,
            distinct: false,
            pos,
        },
        sp::Expr::Subquery(_) | sp::Expr::Exists { .. } | sp::Expr::In { .. } => {
            return Err(unsupported("subqueries", pos));
        }
        sp::Expr::Wildcard(_) => {
            return Err(err("'*' is only allowed as SELECT * or count(*)", pos));
        }
        other => {
            let text = other.to_string();
            return Err(unsupported(&format!("the expression '{text}'"), pos));
        }
    })
}

fn is_bool(e: sp::Expr, value: bool, negated: bool, pos: Pos) -> Result<Expr, SqlError> {
    Ok(Expr::IsBool {
        expr: bx(e)?,
        value,
        negated,
        pos,
    })
}

fn like(
    negated: bool,
    e: Box<sp::Expr>,
    pattern: Box<sp::Expr>,
    esc: Option<Box<sp::Expr>>,
    pos: Pos,
    case_insensitive: bool,
) -> Result<Expr, SqlError> {
    Ok(Expr::Like {
        expr: bx(*e)?,
        pattern: bx(*pattern)?,
        escape: esc.map(|c| escape_char(*c)).transpose()?,
        negated,
        case_insensitive,
        pos,
    })
}

/// The `FROM <table function>(…)` of a full query (`gvnix sql`, 02 §5.2), taken out by
/// [`split_table_source`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableSource {
    /// Lower-cased.
    pub name: String,
    /// Each argument's text as written.
    pub args: Vec<String>,
    pub pos: Pos,
}

/// Byte offset of a 1-based (line, column-in-characters) position.
fn offset(src: &str, p: sqlparser::tokenizer::Location) -> usize {
    let mut line = 1u64;
    let mut col = 1u64;
    for (i, c) in src.char_indices() {
        if line == p.line && col == p.column {
            return i;
        }
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    src.len()
}

/// Splits `SELECT … FROM f(args) [WHERE …]` into the query without its `FROM` (a fragment:
/// the removed text becomes blanks, so positions in later messages stay those of `src`) and
/// the table function call. Only a table function call is accepted after `FROM` (no table
/// names, aliases, `JOIN` or a second source: the full `sql` applet, M6).
pub fn split_table_source(src: &str) -> Result<(String, TableSource), SqlError> {
    const M6: &str = "needs the full sql applet (M6); M4 reads one table function: FROM range(…) or FROM generate_series(…)";
    let toks = tokenize(src)?;
    let mut depth = 0i32;
    let mut from = None;
    for (i, t) in toks.iter().enumerate() {
        match &t.token {
            Token::LParen | Token::LBracket => depth += 1,
            Token::RParen | Token::RBracket => depth -= 1,
            _ if depth == 0 && keyword(&t.token) == Some(Keyword::FROM) => {
                if from.is_some() {
                    return Err(err(format!("a second FROM {M6}"), pos_of(t.span)));
                }
                from = Some(i);
            }
            _ => {}
        }
    }
    let Some(f) = from else {
        return Err(err(
            "gvnix sql needs FROM <table function>, e.g. SELECT value FROM range(0, 10)",
            Pos::NONE,
        ));
    };
    let next = |i: usize| (i..toks.len()).find(|&j| !is_ws(&toks[j].token));
    let name_i =
        next(f + 1).ok_or_else(|| err("FROM needs a table function", pos_of(toks[f].span)))?;
    let name = match &toks[name_i].token {
        Token::Word(w) => w.value.to_ascii_lowercase(),
        _ => {
            return Err(err(
                "FROM needs a table function",
                pos_of(toks[name_i].span),
            ));
        }
    };
    let open = next(name_i + 1);
    if open.is_none_or(|o| toks[o].token != Token::LParen) {
        return Err(err(
            format!("FROM {name}: reading a table {M6}"),
            pos_of(toks[name_i].span),
        ));
    }
    let open = open.unwrap_or_default();
    // the arguments: split at commas of depth 1, up to the matching ')'
    let mut args = Vec::new();
    let mut d = 0i32;
    let mut start: Option<usize> = None;
    let mut last: Option<usize> = None;
    let mut close = None;
    for (j, t) in toks.iter().enumerate().skip(open) {
        match &t.token {
            Token::LParen | Token::LBracket => {
                d += 1;
                if d == 1 {
                    continue;
                }
            }
            Token::RParen | Token::RBracket => {
                d -= 1;
                if d == 0 {
                    close = Some(j);
                    break;
                }
            }
            Token::Comma if d == 1 => {
                let (Some(a), Some(b)) = (start.take(), last.take()) else {
                    return Err(err(format!("{name}(): empty argument"), pos_of(t.span)));
                };
                args.push(
                    src[offset(src, toks[a].span.start)..offset(src, toks[b].span.end)].to_string(),
                );
                continue;
            }
            _ => {}
        }
        if !is_ws(&t.token) {
            start.get_or_insert(j);
            last = Some(j);
        }
    }
    let Some(close) = close else {
        return Err(err(
            format!("{name}(: no closing ')'"),
            pos_of(toks[open].span),
        ));
    };
    if let (Some(a), Some(b)) = (start, last) {
        args.push(src[offset(src, toks[a].span.start)..offset(src, toks[b].span.end)].to_string());
    } else if !args.is_empty() {
        return Err(err(
            format!("{name}(): empty argument"),
            pos_of(toks[close].span),
        ));
    }
    if let Some(k) = next(close + 1) {
        let ok = matches!(keyword(&toks[k].token), Some(kw) if starts_clause(kw));
        if !ok {
            let what = match keyword(&toks[k].token) {
                Some(
                    Keyword::JOIN
                    | Keyword::LEFT
                    | Keyword::RIGHT
                    | Keyword::INNER
                    | Keyword::CROSS
                    | Keyword::FULL,
                ) => "JOIN".to_string(),
                _ if toks[k].token == Token::Comma => "a second source".to_string(),
                _ => format!("'{}' after the table function (an alias?)", toks[k].token),
            };
            return Err(err(format!("{what} {M6}"), pos_of(toks[k].span)));
        }
    }
    let a = offset(src, toks[f].span.start);
    let b = offset(src, toks[close].span.end);
    let blank: String = src[a..b]
        .chars()
        .map(|c| if c == '\n' { '\n' } else { ' ' })
        .collect();
    let mut rest = format!("{}{blank}{}", &src[..a], &src[b..]);
    if rest.trim().is_empty() {
        rest = "SELECT *".into();
    }
    Ok((
        rest,
        TableSource {
            name,
            args,
            pos: pos_of(toks[name_i].span),
        },
    ))
}

#[cfg(test)]
mod table_source_tests {
    use super::*;

    #[test]
    fn splits_the_from_and_keeps_columns() {
        let (rest, t) =
            split_table_source("SELECT value * 2 FROM range(0, 10, 2) WHERE value > 3").unwrap();
        assert_eq!(
            rest,
            "SELECT value * 2                      WHERE value > 3"
        );
        assert_eq!(t.name, "range");
        assert_eq!(t.args, vec!["0", "10", "2"]);
        let (rest, t) = split_table_source(
            "select random_int(1, 16000) as r from GENERATE_SERIES(1, 1e2) limit 5",
        )
        .unwrap();
        assert!(
            rest.starts_with("select random_int(1, 16000) as r "),
            "{rest}"
        );
        assert!(rest.trim_end().ends_with("limit 5"), "{rest}");
        assert_eq!(t.name, "generate_series");
        assert_eq!(t.args, vec!["1", "1e2"]);
        // nested parentheses and expressions in arguments
        let (_, t) = split_table_source("SELECT * FROM range((1 + 2) * 3, abs(-20))").unwrap();
        assert_eq!(t.args, vec!["(1 + 2) * 3", "abs(-20)"]);
        let (rest, _) = split_table_source("FROM range(3)").unwrap();
        assert_eq!(rest, "SELECT *");
        let (_, t) = split_table_source("SELECT * FROM range()").unwrap();
        assert!(t.args.is_empty());
    }

    #[test]
    fn refuses_what_needs_m6() {
        for (q, want) in [
            ("SELECT 1", "needs FROM <table function>"),
            (
                "SELECT * FROM files",
                "FROM files: reading a table needs the full sql applet (M6)",
            ),
            ("SELECT * FROM range(3) r", "an alias?"),
            (
                "SELECT * FROM range(3) JOIN range(2)",
                "JOIN needs the full sql applet",
            ),
            ("SELECT * FROM range(3), range(2)", "a second source"),
            ("SELECT * FROM range(3", "no closing ')'"),
            ("SELECT * FROM range(1,,2)", "empty argument"),
            ("SELECT * FROM", "FROM needs a table function"),
        ] {
            let e = split_table_source(q).unwrap_err().to_string();
            assert!(e.contains(want), "{q}: {e}");
        }
    }
}

#[cfg(test)]
mod niladic_tests {
    use super::*;

    /// api-0.59 (id's review): sqlparser reads a bare `user` as SQL's niladic USER
    /// function, so `--sql "SELECT uid, user"` said `user() is not a known function`. A
    /// name without parentheses is a field.
    #[test]
    fn a_bare_keyword_function_name_is_a_field() {
        for (src, want) in [
            ("user = 'root'", "user"),
            ("USER = 'root'", "USER"),
            ("current_user = 'x'", "current_user"),
        ] {
            let Expr::Binary { l, .. } = parse_condition(src).unwrap() else {
                panic!("{src}: not a comparison")
            };
            assert!(
                matches!(*l, Expr::Field { ref path, quoted: false, .. } if path == want),
                "{src}: {l:?}"
            );
        }
        // a call with parentheses is still a call, and takes the field as an argument
        let Expr::Binary { l, .. } = parse_condition("upper(user) = 'X'").unwrap() else {
            panic!("not a comparison")
        };
        let Expr::Call { name, args, .. } = *l else {
            panic!("not a call")
        };
        assert_eq!(name, "upper");
        assert!(matches!(&args[..], [Expr::Field { path, .. }] if path == "user"));
    }
}
