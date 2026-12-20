//! Pattern expressions (02 §5.1): regex atoms `/…/flags` combined with `not`/`and`/`or`
//! (also `!`, `&`, `|`) and parentheses. Precedence `not` > `and` > `or`.
//!
//! The expression stays a boolean tree whose leaves are separately compiled regexes: never
//! one merged regex (AND and NOT have no single-regex form without lookaround, and
//! lookaround engines backtrack). Each atom runs in linear time and `and`/`or`
//! short-circuit. Inside an atom `\/` is a literal slash; every other backslash is passed to
//! the regex as written. Flags: `i`, `m`, `s`, `x` (as `regexp_like`).
//!
//! [`parse`] is shared: `regexp_expr()` in SQL binds it, and a grep-like `--match` flag can
//! use it later.

/// A parsed pattern expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatExpr {
    /// The regex text with its flags as a `(?flags)` prefix, and the atom's column (1-based).
    Atom {
        re: String,
        col: usize,
    },
    Not(Box<PatExpr>),
    And(Box<PatExpr>, Box<PatExpr>),
    Or(Box<PatExpr>, Box<PatExpr>),
}

/// A parse error and its column (1-based, in characters) in the pattern expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatError {
    pub col: usize,
    pub message: String,
}

#[derive(Debug, PartialEq)]
enum Tok {
    Atom(String),
    Not,
    And,
    Or,
    Open,
    Close,
}

fn lex(s: &str) -> Result<Vec<(Tok, usize)>, PatError> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let e = |col: usize, m: String| PatError { col, message: m };
    while i < cs.len() {
        let c = cs[i];
        let col = i + 1;
        match c {
            c if c.is_whitespace() => i += 1,
            '(' => {
                out.push((Tok::Open, col));
                i += 1;
            }
            ')' => {
                out.push((Tok::Close, col));
                i += 1;
            }
            '!' => {
                out.push((Tok::Not, col));
                i += 1;
            }
            '&' => {
                out.push((Tok::And, col));
                i += if cs.get(i + 1) == Some(&'&') { 2 } else { 1 };
            }
            '|' => {
                out.push((Tok::Or, col));
                i += if cs.get(i + 1) == Some(&'|') { 2 } else { 1 };
            }
            '/' => {
                let mut body = String::new();
                let mut j = i + 1;
                loop {
                    match cs.get(j) {
                        None => return Err(e(col, "unterminated pattern (no closing '/')".into())),
                        Some('/') => break,
                        Some('\\') if cs.get(j + 1) == Some(&'/') => {
                            body.push('/');
                            j += 2;
                        }
                        Some('\\') if cs.get(j + 1).is_some() => {
                            body.push('\\');
                            body.push(cs[j + 1]);
                            j += 2;
                        }
                        Some(&x) => {
                            body.push(x);
                            j += 1;
                        }
                    }
                }
                j += 1;
                let mut flags = String::new();
                while let Some(&f) = cs.get(j) {
                    if !f.is_ascii_alphabetic() {
                        break;
                    }
                    if !"imsx".contains(f) {
                        return Err(e(j + 1, format!("unknown flag '{f}' (use i, m, s or x)")));
                    }
                    flags.push(f);
                    j += 1;
                }
                if body.is_empty() {
                    return Err(e(col, "empty pattern '//'".into()));
                }
                let re = if flags.is_empty() {
                    body
                } else {
                    format!("(?{flags}){body}")
                };
                out.push((Tok::Atom(re), col));
                i = j;
            }
            c if c.is_ascii_alphabetic() => {
                let mut j = i;
                while cs
                    .get(j)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
                {
                    j += 1;
                }
                let w: String = cs[i..j].iter().collect::<String>().to_ascii_lowercase();
                let t = match w.as_str() {
                    "not" => Tok::Not,
                    "and" => Tok::And,
                    "or" => Tok::Or,
                    _ => {
                        return Err(e(
                            col,
                            format!("'{w}': expected /pattern/, not, and, or, '(' or ')'"),
                        ));
                    }
                };
                out.push((t, col));
                i = j;
            }
            other => {
                return Err(e(
                    col,
                    format!("'{other}': expected /pattern/, not, and, or, '(' or ')'"),
                ));
            }
        }
    }
    Ok(out)
}

struct P {
    toks: Vec<(Tok, usize)>,
    i: usize,
    end: usize,
    depth: usize,
}

/// Nesting limit (the SQL parser's limit is similar): deep input cannot overflow the stack.
const MAX_DEPTH: usize = 200;

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|(t, _)| t)
    }
    fn col(&self) -> usize {
        self.toks.get(self.i).map_or(self.end, |(_, c)| *c)
    }
    fn fail<T>(&self, m: impl Into<String>) -> Result<T, PatError> {
        Err(PatError {
            col: self.col(),
            message: m.into(),
        })
    }
    fn or(&mut self) -> Result<PatExpr, PatError> {
        let mut l = self.and()?;
        while self.peek() == Some(&Tok::Or) {
            self.i += 1;
            let r = self.and()?;
            l = PatExpr::Or(Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn and(&mut self) -> Result<PatExpr, PatError> {
        let mut l = self.not()?;
        while self.peek() == Some(&Tok::And) {
            self.i += 1;
            let r = self.not()?;
            l = PatExpr::And(Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn not(&mut self) -> Result<PatExpr, PatError> {
        if self.peek() == Some(&Tok::Not) {
            self.i += 1;
            self.enter()?;
            let x = self.not()?;
            self.depth -= 1;
            return Ok(PatExpr::Not(Box::new(x)));
        }
        self.primary()
    }
    fn enter(&mut self) -> Result<(), PatError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.fail(format!("nested more than {MAX_DEPTH} deep"));
        }
        Ok(())
    }
    fn primary(&mut self) -> Result<PatExpr, PatError> {
        match self.toks.get(self.i) {
            Some((Tok::Atom(re), col)) => {
                let a = PatExpr::Atom {
                    re: re.clone(),
                    col: *col,
                };
                self.i += 1;
                Ok(a)
            }
            Some((Tok::Open, col)) => {
                let open = *col;
                self.i += 1;
                self.enter()?;
                let x = self.or()?;
                self.depth -= 1;
                if self.peek() != Some(&Tok::Close) {
                    return Err(PatError {
                        col: open,
                        message: "unbalanced '(': no matching ')'".into(),
                    });
                }
                self.i += 1;
                Ok(x)
            }
            Some(_) => self.fail("missing operand: expected /pattern/ or '('"),
            None => self.fail("missing operand at the end"),
        }
    }
}

/// Parses a pattern expression.
pub fn parse(s: &str) -> Result<PatExpr, PatError> {
    let toks = lex(s)?;
    if toks.is_empty() {
        return Err(PatError {
            col: 1,
            message: "empty pattern expression".into(),
        });
    }
    let mut p = P {
        toks,
        i: 0,
        end: s.chars().count() + 1,
        depth: 0,
    };
    let x = p.or()?;
    if p.i < p.toks.len() {
        return p.fail(match p.peek() {
            Some(Tok::Close) => "unbalanced ')'",
            _ => "expected 'and' or 'or' between patterns",
        });
    }
    Ok(x)
}

impl PatExpr {
    /// Every atom, left to right.
    pub fn atoms(&self) -> Vec<(&str, usize)> {
        let mut v = Vec::new();
        fn go<'a>(e: &'a PatExpr, v: &mut Vec<(&'a str, usize)>) {
            match e {
                PatExpr::Atom { re, col } => v.push((re, *col)),
                PatExpr::Not(x) => go(x, v),
                PatExpr::And(a, b) | PatExpr::Or(a, b) => {
                    go(a, v);
                    go(b, v);
                }
            }
        }
        go(self, &mut v);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(re: &str, col: usize) -> PatExpr {
        PatExpr::Atom { re: re.into(), col }
    }
    fn not(x: PatExpr) -> PatExpr {
        PatExpr::Not(Box::new(x))
    }
    fn and(x: PatExpr, y: PatExpr) -> PatExpr {
        PatExpr::And(Box::new(x), Box::new(y))
    }
    fn or(x: PatExpr, y: PatExpr) -> PatExpr {
        PatExpr::Or(Box::new(x), Box::new(y))
    }

    #[test]
    fn precedence_and_spellings() {
        // p1 or not p2 and p3 = p1 or ((not p2) and p3)
        let want = or(a("p1", 1), and(not(a("p2", 13)), a("p3", 22)));
        assert_eq!(parse("/p1/ or not /p2/ and /p3/").unwrap(), want);
        let want = or(a("p1", 1), and(not(a("p2", 9)), a("p3", 16)));
        assert_eq!(parse("/p1/ | !/p2/ & /p3/").unwrap(), want);
        assert_eq!(
            parse("(/a/ OR /b/) And Not /c/").unwrap(),
            and(or(a("a", 2), a("b", 9)), not(a("c", 22)))
        );
        assert_eq!(
            parse("/a/ || /b/ && /c/").unwrap(),
            or(a("a", 1), and(a("b", 8), a("c", 15)))
        );
        assert_eq!(parse("not not /a/").unwrap(), not(not(a("a", 9))));
    }

    #[test]
    fn atoms_slashes_and_flags() {
        assert_eq!(parse(r"/a\/b/").unwrap(), a("a/b", 1));
        assert_eq!(parse(r"/\.log$/").unwrap(), a(r"\.log$", 1));
        assert_eq!(parse("/^tmp/i").unwrap(), a("(?i)^tmp", 1));
        assert_eq!(parse("/x/imsx").unwrap(), a("(?imsx)x", 1));
        // `|` and parentheses inside an atom belong to the regex
        assert_eq!(parse("/(a|b)/").unwrap(), a("(a|b)", 1));
        assert_eq!(
            parse("/\\.log$/ or (not /^tmp/i and /2026/)")
                .unwrap()
                .atoms(),
            vec![(r"\.log$", 1), ("(?i)^tmp", 18), ("2026", 30)]
        );
    }

    #[test]
    fn errors_have_columns() {
        for (s, col, msg) in [
            ("", 1, "empty pattern expression"),
            ("/a", 1, "unterminated"),
            ("/a/q", 4, "unknown flag 'q'"),
            ("//", 1, "empty pattern"),
            ("(/a/ or /b/", 1, "unbalanced '('"),
            ("/a/)", 4, "unbalanced ')'"),
            ("/a/ and", 8, "missing operand at the end"),
            ("/a/ or or /b/", 8, "missing operand"),
            ("/a/ /b/", 5, "expected 'and' or 'or'"),
            ("/a/ xor /b/", 5, "'xor'"),
            ("a", 1, "'a'"),
            ("/a/ ~ /b/", 5, "'~'"),
            ("()", 2, "missing operand"),
        ] {
            let e = parse(s).unwrap_err();
            assert_eq!(e.col, col, "{s:?}: {e:?}");
            assert!(e.message.contains(msg), "{s:?}: {e:?}");
        }
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let s = format!("{}/a/{}", "(".repeat(100_000), ")".repeat(100_000));
        assert!(parse(&s).unwrap_err().message.contains("nested"));
        let s = format!("{}/a/", "not ".repeat(100_000));
        assert!(parse(&s).unwrap_err().message.contains("nested"));
    }
}
