//! `LIKE`/`ILIKE` matching (`%` any run, `_` one character, optional `ESCAPE`).
//!
//! Matching is by character: a `Str` value by its chars, a `Bytes` value by the chars of
//! its valid UTF-8 runs with every invalid byte its own unit (which no pattern character
//! equals), so a non-UTF-8 file name can still match `%.log`. There is no default escape
//! character (SQLite and DuckDB; PostgreSQL's is `\`). `LIKE` is case-sensitive; `ILIKE`
//! compares simple lowercase forms.

/// One unit of a value or a pattern: a char, or `0x110000 + b` for an invalid byte.
fn units(b: &[u8], fold: bool) -> Vec<u32> {
    let mut out = Vec::with_capacity(b.len());
    for chunk in b.utf8_chunks() {
        for c in chunk.valid().chars() {
            out.push(if fold { lower(c) } else { c as u32 });
        }
        for &x in chunk.invalid() {
            out.push(0x11_0000 + u32::from(x));
        }
    }
    out
}

fn lower(c: char) -> u32 {
    c.to_lowercase().next().unwrap_or(c) as u32
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Unit(u32),
    One,
    Many,
}

/// A compiled pattern.
#[derive(Clone, Debug)]
pub struct Like {
    toks: Vec<Tok>,
    fold: bool,
}

impl Like {
    /// Compiles `pattern`. An escape character at the end of the pattern is an error, as in
    /// SQLite's `ESCAPE expression must be a single character` family.
    pub fn new(pattern: &[u8], escape: Option<char>, fold: bool) -> Result<Like, String> {
        let mut toks = Vec::new();
        let mut it = units(pattern, false).into_iter();
        let esc = escape.map(|c| c as u32);
        let case = |u: u32| {
            if fold {
                char::from_u32(u).map_or(u, lower)
            } else {
                u
            }
        };
        while let Some(u) = it.next() {
            if Some(u) == esc {
                match it.next() {
                    Some(n) => toks.push(Tok::Unit(case(n))),
                    None => return Err("LIKE pattern ends with the escape character".into()),
                }
            } else if u == '%' as u32 {
                if toks.last() != Some(&Tok::Many) {
                    toks.push(Tok::Many);
                }
            } else if u == '_' as u32 {
                toks.push(Tok::One);
            } else {
                toks.push(Tok::Unit(case(u)));
            }
        }
        Ok(Like { toks, fold })
    }

    pub fn matches(&self, value: &[u8]) -> bool {
        let s = units(value, self.fold);
        // Greedy match with backtracking to the last `%` (linear in practice).
        let (mut si, mut pi) = (0usize, 0usize);
        let mut star: Option<(usize, usize)> = None;
        while si < s.len() {
            match self.toks.get(pi) {
                Some(Tok::Unit(u)) if *u == s[si] => {
                    si += 1;
                    pi += 1;
                }
                Some(Tok::One) => {
                    si += 1;
                    pi += 1;
                }
                Some(Tok::Many) => {
                    star = Some((pi, si));
                    pi += 1;
                }
                _ => match star {
                    Some((sp, ss)) => {
                        pi = sp + 1;
                        si = ss + 1;
                        star = Some((sp, ss + 1));
                    }
                    None => return false,
                },
            }
        }
        self.toks[pi..].iter().all(|t| *t == Tok::Many)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(p: &str, v: &str) -> bool {
        Like::new(p.as_bytes(), None, false)
            .unwrap()
            .matches(v.as_bytes())
    }

    #[test]
    fn wildcards() {
        assert!(m("%.log", "a.log"));
        assert!(m("%.log", ".log"));
        assert!(!m("%.log", "a.logs"));
        assert!(m("a_c", "abc"));
        assert!(!m("a_c", "ac"));
        assert!(m("%", ""));
        assert!(!m("_", ""));
        assert!(m("", ""));
        assert!(!m("", "a"));
        assert!(m("%a%b%", "xxaxxbxx"));
        assert!(!m("%a%b%", "xxbxxaxx"));
        assert!(m("a%%%b", "ab"));
    }

    #[test]
    fn by_character_not_byte() {
        assert!(m("_", "é"));
        assert!(m("caf_", "café"));
        assert!(!m("caf__", "café"));
    }

    #[test]
    fn case() {
        assert!(!m("A%", "abc"), "LIKE is case-sensitive");
        let i = Like::new(b"A%", None, true).unwrap();
        assert!(i.matches(b"abc"));
        assert!(
            Like::new("É%".as_bytes(), None, true)
                .unwrap()
                .matches("été".as_bytes())
        );
    }

    #[test]
    fn escape() {
        let l = Like::new(b"%\\%%", Some('\\'), false).unwrap();
        assert!(l.matches(b"50%"));
        assert!(!l.matches(b"50"));
        let l = Like::new(b"a!_b", Some('!'), false).unwrap();
        assert!(l.matches(b"a_b") && !l.matches(b"axb"));
        assert!(Like::new(b"ab!", Some('!'), false).is_err());
        // without ESCAPE a backslash is an ordinary character
        assert!(m("a\\b", "a\\b"));
    }

    #[test]
    fn invalid_utf8_values() {
        let l = Like::new(b"%.log", None, false).unwrap();
        assert!(l.matches(b"\xff\xfe.log"));
        assert!(
            Like::new(b"_.log", None, false)
                .unwrap()
                .matches(b"\xff.log")
        );
        assert!(
            !Like::new("ÿ.log".as_bytes(), None, false)
                .unwrap()
                .matches(b"\xff.log")
        );
    }

    #[test]
    fn backtracking_is_not_exponential() {
        let p = "%a%a%a%a%a%a%a%a%a%a%b";
        let v = "a".repeat(5000);
        assert!(!m(p, &v));
    }
}
