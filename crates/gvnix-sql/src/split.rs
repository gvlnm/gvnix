//! A query cut into its clauses, and a condition into its parts, **as they are written**: a
//! program that changes one part (the page's filter builder) leaves the others letter for
//! letter. The parser decides what is SQL; a cut that would not mean the same is refused.

use crate::parse::{keyword, tokenize};
use crate::{Expr, Pos, SqlError, parse_condition, parse_fragment};
use gvnix_core::Value;
use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Token, Whitespace};

/// The clauses of a fragment, each without its own keyword (but `select`, and `group_by`,
/// which has a `HAVING` too).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clauses {
    pub select: Option<String>,
    pub filter: Option<String>,
    pub group_by: Option<String>,
    pub order_by: Option<String>,
    pub limit: Option<String>,
    pub offset: Option<String>,
}

impl std::fmt::Display for Clauses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut gap = "";
        for (word, part) in [
            ("", &self.select),
            ("WHERE ", &self.filter),
            ("", &self.group_by),
            ("ORDER BY ", &self.order_by),
            ("LIMIT ", &self.limit),
            ("OFFSET ", &self.offset),
        ] {
            if let Some(p) = part {
                write!(f, "{gap}{word}{p}")?;
                gap = " ";
            }
        }
        Ok(())
    }
}

/// A condition as and, or, not, and what they join.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cond {
    All(Vec<Cond>),
    Any(Vec<Cond>),
    Not(Box<Cond>),
    /// `(…) IS NOT TRUE`: false or unknown.
    NotTrue(Box<Cond>),
    Leaf(String),
}

impl std::fmt::Display for Cond {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let join = |f: &mut std::fmt::Formatter<'_>, v: &[Cond], word: &str| {
            for (i, c) in v.iter().enumerate() {
                if i > 0 {
                    f.write_str(word)?;
                }
                match c {
                    Cond::All(_) | Cond::Any(_) => write!(f, "({c})")?,
                    _ => write!(f, "{c}")?,
                }
            }
            Ok(())
        };
        match self {
            Cond::All(v) => join(f, v, " AND "),
            Cond::Any(v) => join(f, v, " OR "),
            Cond::Not(c) => write!(f, "NOT ({c})"),
            Cond::NotTrue(c) => write!(f, "({c}) IS NOT TRUE"),
            Cond::Leaf(s) => f.write_str(s),
        }
    }
}

struct Tok {
    kw: Option<Keyword>,
    /// +1, -1: opens or closes a bracket or a `CASE`.
    step: i32,
    paren: bool,
    from: usize,
    to: usize,
}

fn refuse(message: &str) -> SqlError {
    SqlError {
        message: message.into(),
        pos: Pos::NONE,
    }
}

/// The byte where a line and column (both from 1, in characters) are.
fn offset(src: &str, line: u64, col: u64) -> Option<usize> {
    let mut start = 0;
    for _ in 1..line {
        start += src[start..].find('\n')? + 1;
    }
    let rest = &src[start..];
    let n = usize::try_from(col.checked_sub(1)?).ok()?;
    rest.char_indices()
        .map(|(i, _)| i)
        .chain([rest.len()])
        .nth(n)
        .map(|i| start + i)
}

fn tokens(src: &str) -> Result<Vec<Tok>, SqlError> {
    let mut out: Vec<Tok> = Vec::new();
    for t in tokenize(src)? {
        match &t.token {
            // what follows a comment on its line would be part of it
            Token::Whitespace(
                Whitespace::SingleLineComment { .. } | Whitespace::MultiLineComment(_),
            ) => return Err(refuse("a comment in it")),
            Token::Whitespace(_) | Token::EOF => continue,
            _ => {}
        }
        let at = |l: sqlparser::tokenizer::Location| {
            offset(src, l.line, l.column).ok_or_else(|| refuse("a position outside it"))
        };
        let kw = keyword(&t.token);
        let (step, paren) = match &t.token {
            Token::LParen => (1, true),
            Token::RParen => (-1, true),
            Token::LBracket => (1, false),
            Token::RBracket => (-1, false),
            _ => match kw {
                Some(Keyword::CASE) => (1, false),
                Some(Keyword::END) => (-1, false),
                _ => (0, false),
            },
        };
        out.push(Tok {
            kw,
            step,
            paren,
            from: at(t.span.start)?,
            to: at(t.span.end)?,
        });
    }
    Ok(out)
}

/// The text of some tokens.
fn text<'a>(src: &'a str, t: &[Tok]) -> &'a str {
    match (t.first(), t.last()) {
        (Some(a), Some(b)) => src.get(a.from..b.to).unwrap_or_default(),
        _ => "",
    }
}

/// Cuts a fragment into its clauses.
pub fn clauses(src: &str) -> Result<Clauses, SqlError> {
    let whole = parse_fragment(src)?;
    let toks = tokens(src)?;
    let mut out = Clauses::default();
    // where each clause starts: its keyword, and how many words that has
    let mut starts: Vec<(Keyword, usize, usize)> = Vec::new();
    let mut depth = 0;
    for (i, t) in toks.iter().enumerate() {
        let by = toks.get(i + 1).and_then(|n| n.kw) == Some(Keyword::BY);
        match t.kw {
            Some(k @ (Keyword::GROUP | Keyword::ORDER)) if depth == 0 && by => {
                starts.push((k, i, 2));
            }
            Some(k @ (Keyword::WHERE | Keyword::LIMIT | Keyword::OFFSET)) if depth == 0 => {
                starts.push((k, i, 1));
            }
            // a HAVING without a GROUP BY
            Some(Keyword::HAVING)
                if depth == 0 && !starts.iter().any(|s| s.0 == Keyword::GROUP) =>
            {
                starts.push((Keyword::GROUP, i, 0));
            }
            _ => {}
        }
        depth += t.step;
    }
    let head = &toks[..starts.first().map_or(toks.len(), |s| s.1)];
    if !head.is_empty() {
        let t = text(src, head).to_string();
        if head[0].kw == Some(Keyword::SELECT) {
            out.select = Some(t);
        } else {
            out.filter = Some(t);
        }
    }
    for (n, (k, i, words)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(toks.len(), |s| s.1);
        let (slot, from) = match k {
            Keyword::WHERE => (&mut out.filter, i + words),
            Keyword::GROUP => (&mut out.group_by, *i),
            Keyword::ORDER => (&mut out.order_by, i + words),
            Keyword::LIMIT => (&mut out.limit, i + words),
            _ => (&mut out.offset, i + words),
        };
        if slot.is_some() {
            return Err(refuse("a clause twice"));
        }
        *slot = Some(text(src, &toks[from..end]).to_string());
    }
    let again = parse_fragment(&out.to_string())?;
    let same =
        |a: &[&Expr], b: &[&Expr]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y));
    let order = |q: &crate::Query| {
        q.order_by
            .iter()
            .map(|o| (o.desc, o.nulls_first))
            .collect::<Vec<_>>()
    };
    if !same(
        &whole.filter.iter().collect::<Vec<_>>(),
        &again.filter.iter().collect::<Vec<_>>(),
    ) || !same(
        &whole.having.iter().collect::<Vec<_>>(),
        &again.having.iter().collect::<Vec<_>>(),
    ) || !same(
        &whole.group_by.iter().collect::<Vec<_>>(),
        &again.group_by.iter().collect::<Vec<_>>(),
    ) || !same(
        &whole.order_by.iter().map(|o| &o.expr).collect::<Vec<_>>(),
        &again.order_by.iter().map(|o| &o.expr).collect::<Vec<_>>(),
    ) || order(&whole) != order(&again)
        || (whole.limit, whole.offset, whole.distinct)
            != (again.limit, again.offset, again.distinct)
        || whole.select.as_ref().map(Vec::len) != again.select.as_ref().map(Vec::len)
    {
        return Err(refuse("clauses that cannot be told apart"));
    }
    Ok(out)
}

/// The items of an `ORDER BY`, as written.
pub fn items(src: &str) -> Result<Vec<String>, SqlError> {
    let toks = tokens(src)?;
    let src_of = |t: &[Tok]| text(src, t).to_string();
    let mut depth = 0;
    let mut out = Vec::new();
    let mut from = 0;
    for (i, t) in toks.iter().enumerate() {
        if depth == 0 && src.get(t.from..t.to) == Some(",") {
            out.push(src_of(&toks[from..i]));
            from = i + 1;
        }
        depth += t.step;
    }
    out.push(src_of(&toks[from..]));
    Ok(out)
}

/// Cuts a condition at its `AND`, `OR` and `NOT`.
pub fn condition(src: &str) -> Result<Cond, SqlError> {
    let whole = parse_condition(src)?;
    let toks = tokens(src)?;
    let c = any_of(src, &toks);
    // a cut that means something else would show a person a wrong filter
    if parse_condition(&c.to_string()).is_ok_and(|e| e.same(&whole)) {
        Ok(c)
    } else {
        Ok(Cond::Leaf(src.trim().to_string()))
    }
}

/// Cuts at a word that is in no bracket. The `AND` of a `BETWEEN` belongs to it.
fn cut(toks: &[Tok], at: Keyword) -> Vec<&[Tok]> {
    let mut out = Vec::new();
    let (mut depth, mut between, mut from) = (0, 0, 0);
    for (i, t) in toks.iter().enumerate() {
        if depth == 0 {
            match t.kw {
                Some(Keyword::BETWEEN) => between += 1,
                Some(Keyword::AND) if between > 0 => between -= 1,
                Some(k) if k == at => {
                    out.push(&toks[from..i]);
                    from = i + 1;
                }
                _ => {}
            }
        }
        depth += t.step;
    }
    out.push(&toks[from..]);
    out
}

fn any_of(src: &str, toks: &[Tok]) -> Cond {
    let v = cut(toks, Keyword::OR);
    if v.len() > 1 {
        return Cond::Any(v.into_iter().map(|t| all_of(src, t)).collect());
    }
    all_of(src, toks)
}

fn all_of(src: &str, toks: &[Tok]) -> Cond {
    let v = cut(toks, Keyword::AND);
    if v.len() > 1 {
        return Cond::All(v.into_iter().map(|t| one(src, t)).collect());
    }
    one(src, toks)
}

/// What is inside the brackets, when they are around all of it.
fn inside(toks: &[Tok]) -> Option<&[Tok]> {
    let first = toks.first().filter(|t| t.paren && t.step == 1)?;
    let mut depth = first.step;
    for (i, t) in toks.iter().enumerate().skip(1) {
        depth += t.step;
        if depth == 0 {
            return (i + 1 == toks.len() && i > 1).then(|| &toks[1..i]);
        }
    }
    None
}

fn one(src: &str, toks: &[Tok]) -> Cond {
    if let [not, rest @ ..] = toks
        && not.kw == Some(Keyword::NOT)
        && !rest.is_empty()
    {
        return Cond::Not(Box::new(one(src, rest)));
    }
    if let Some(t) = inside(toks) {
        return any_of(src, t);
    }
    if let [rest @ .., a, b, c] = toks
        && (a.kw, b.kw, c.kw) == (Some(Keyword::IS), Some(Keyword::NOT), Some(Keyword::TRUE))
        && let Some(t) = inside(rest)
    {
        return Cond::NotTrue(Box::new(any_of(src, t)));
    }
    Cond::Leaf(text(src, toks).to_string())
}

/// A number of `src` as it is written there, with its sign and unit: `100M`, `-5`, `7d`.
pub fn number_text(src: &str, e: &Expr) -> Option<String> {
    let p = e.pos();
    let rest = src.get(offset(src, p.line.into(), p.col.into())?..)?;
    // the parser makes one literal of -5, and its place is that of the 5
    let minus = match e {
        Expr::Lit(Value::I64(n) | Value::Dur(n), _) => *n < 0,
        Expr::Lit(Value::F64(n), _) => n.is_sign_negative(),
        _ => false,
    };
    let b = rest.as_bytes();
    let mut end = 0;
    while let Some(c) = b.get(end) {
        // 1e-5: a sign belongs to the number only after the e of an exponent
        let sign = matches!(c, b'+' | b'-')
            && end > 1
            && matches!(b[end - 1], b'e' | b'E')
            && b[..end - 1]
                .iter()
                .all(|c| c.is_ascii_digit() || *c == b'.')
            && b.get(end + 1).is_some_and(u8::is_ascii_digit);
        if !(c.is_ascii_alphanumeric() || *c == b'.' || sign) {
            break;
        }
        end += 1;
    }
    rest.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        .then(|| format!("{}{}", if minus { "-" } else { "" }, &rest[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(s: &str) -> Cond {
        Cond::Leaf(s.into())
    }

    #[test]
    fn clauses_as_written() {
        let c = clauses(
            "SELECT ext(name) AS type, count(*) AS \"limit\" WHERE  size > 1.5M\n AND name <> 'a ORDER BY b' \
             GROUP BY ext(name) HAVING count(*) > 1 ORDER BY 2 DESC, type LIMIT 10 OFFSET 5",
        )
        .unwrap();
        assert_eq!(
            c.select.as_deref(),
            Some("SELECT ext(name) AS type, count(*) AS \"limit\"")
        );
        assert_eq!(
            c.filter.as_deref(),
            Some("size > 1.5M\n AND name <> 'a ORDER BY b'")
        );
        assert_eq!(
            c.group_by.as_deref(),
            Some("GROUP BY ext(name) HAVING count(*) > 1")
        );
        assert_eq!(c.order_by.as_deref(), Some("2 DESC, type"));
        assert_eq!(
            (c.limit.as_deref(), c.offset.as_deref()),
            (Some("10"), Some("5"))
        );
        assert_eq!(
            items("2 DESC, f(a, b), c").unwrap(),
            ["2 DESC", "f(a, b)", "c"]
        );
        // a bare condition is a WHERE
        assert_eq!(
            clauses("size > 1M").unwrap().filter.as_deref(),
            Some("size > 1M")
        );
        assert_eq!(
            clauses("size > 1M LIMIT 3").unwrap().to_string(),
            "WHERE size > 1M LIMIT 3"
        );
        assert!(clauses("WHERE a > 1 -- why").is_err());
        assert!(clauses("WHERE").is_err());
    }

    #[test]
    fn a_condition_as_and_or_not() {
        let c = condition(
            "size > 100M AND (é = 'x AND y' OR NOT b BETWEEN 1 AND 2) AND NOT (a OR b) AND (c OR d) IS NOT TRUE",
        )
        .unwrap();
        assert_eq!(
            c,
            Cond::All(vec![
                leaf("size > 100M"),
                Cond::Any(vec![
                    leaf("é = 'x AND y'"),
                    Cond::Not(Box::new(leaf("b BETWEEN 1 AND 2")))
                ]),
                Cond::Not(Box::new(Cond::Any(vec![leaf("a"), leaf("b")]))),
                Cond::NotTrue(Box::new(Cond::Any(vec![leaf("c"), leaf("d")]))),
            ])
        );
        // without brackets, AND binds tighter
        assert_eq!(
            condition("a OR b AND c").unwrap(),
            Cond::Any(vec![leaf("a"), Cond::All(vec![leaf("b"), leaf("c")])])
        );
        for l in [
            "CASE WHEN a AND b THEN c OR d ELSE e END",
            "a NOT BETWEEN 1 AND 2",
            "(a + 1) * 2 > 3",
            "(a OR b) = (c OR d)",
            "x NOT IN (1, 2)",
        ] {
            assert_eq!(condition(l).unwrap(), leaf(l), "{l}");
        }
        assert!(condition("a AND").is_err());
    }

    #[test]
    fn numbers_keep_their_unit() {
        let s = "é > 100M";
        let Expr::Binary { r, .. } = parse_condition(s).unwrap() else {
            panic!()
        };
        assert_eq!(number_text(s, &r).as_deref(), Some("100M"));
        for (s, n) in [
            ("x > -5", "-5"),
            ("x > - 5K", "-5K"),
            ("x > .5", ".5"),
            ("x > 1e-5", "1e-5"),
            ("x > -2.5e+3", "-2.5e+3"),
            ("x > -90m", "-90m"),
        ] {
            let Expr::Binary { r, .. } = parse_condition(s).unwrap() else {
                panic!()
            };
            assert_eq!(number_text(s, &r).as_deref(), Some(n), "{s}");
        }
    }
}
