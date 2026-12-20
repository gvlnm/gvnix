//! `fnmatch(3)` as GNU find calls it for `-name`, `-path`, `-lname` (flags 0, or
//! `FNM_CASEFOLD` for the `-i` forms): `*` and `?` match `/` and a leading `.`, `\` quotes
//! the next character, `[...]` takes ranges, `!`/`^` negation and `[:class:]`.
//!
//! File names are bytes. In a UTF-8 locale a pattern and a name that are both valid UTF-8
//! are matched by characters (`?` is one character), as glibc converts them to wide
//! strings; otherwise (C locale, or an invalid sequence on either side) by bytes, which is
//! glibc's fallback. A `[` without its `]` is an ordinary character.

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Ch(u32),
    Range(u32, u32),
    Class(Class),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Alnum,
    Alpha,
    Blank,
    Cntrl,
    Digit,
    Graph,
    Lower,
    Print,
    Punct,
    Space,
    Upper,
    Xdigit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Lit(u32),
    Any,
    Star,
    Set { neg: bool, items: Vec<Item> },
}

/// A compiled pattern; two forms, picked per subject (see the module doc).
#[derive(Clone, Debug)]
pub struct Glob {
    pub source: Vec<u8>,
    fold: bool,
    utf8: bool,
    chars: Option<Vec<Tok>>,
    bytes: Vec<Tok>,
}

impl Glob {
    pub fn new(pat: &[u8], fold: bool, utf8: bool) -> Glob {
        let chars = if utf8 {
            std::str::from_utf8(pat)
                .ok()
                .map(|s| compile(&s.chars().map(|c| c as u32).collect::<Vec<_>>()))
        } else {
            None
        };
        Glob {
            source: pat.to_vec(),
            fold,
            utf8,
            chars,
            bytes: compile(&pat.iter().map(|&b| u32::from(b)).collect::<Vec<_>>()),
        }
    }

    /// Whether the pattern has a `/` (GNU warns that `-name` then never matches).
    pub fn has_slash(&self) -> bool {
        self.source.contains(&b'/')
    }

    pub fn matches(&self, s: &[u8]) -> bool {
        if self.utf8
            && let Some(toks) = &self.chars
            && let Ok(t) = std::str::from_utf8(s)
        {
            let units: Vec<u32> = t.chars().map(|c| c as u32).collect();
            return run(toks, &units, self.fold, true);
        }
        let units: Vec<u32> = s.iter().map(|&b| u32::from(b)).collect();
        run(&self.bytes, &units, self.fold, false)
    }
}

fn class_named(name: &[u32]) -> Option<Class> {
    let s: String = name.iter().filter_map(|&c| char::from_u32(c)).collect();
    Some(match s.as_str() {
        "alnum" => Class::Alnum,
        "alpha" => Class::Alpha,
        "blank" => Class::Blank,
        "cntrl" => Class::Cntrl,
        "digit" => Class::Digit,
        "graph" => Class::Graph,
        "lower" => Class::Lower,
        "print" => Class::Print,
        "punct" => Class::Punct,
        "space" => Class::Space,
        "upper" => Class::Upper,
        "xdigit" => Class::Xdigit,
        _ => return None,
    })
}

/// A bracket expression starting after `[`: the set and the index after its `]`, or `None`
/// when it does not close (then `[` is literal).
fn bracket(p: &[u32], mut i: usize) -> Option<(Tok, usize)> {
    let mut neg = false;
    if i < p.len() && (p[i] == u32::from(b'!') || p[i] == u32::from(b'^')) {
        neg = true;
        i += 1;
    }
    let mut items = Vec::new();
    let mut first = true;
    loop {
        let c = *p.get(i)?;
        if c == u32::from(b']') && !first {
            return Some((Tok::Set { neg, items }, i + 1));
        }
        first = false;
        let lo = if c == u32::from(b'[')
            && let Some(&d) = p.get(i + 1)
            && (d == u32::from(b':') || d == u32::from(b'=') || d == u32::from(b'.'))
        {
            // [:name:], [=c=], [.c.]
            let start = i + 2;
            let mut j = start;
            loop {
                if j + 1 >= p.len() {
                    return None;
                }
                if p[j] == d && p[j + 1] == u32::from(b']') {
                    break;
                }
                j += 1;
            }
            let inner = &p[start..j];
            i = j + 2;
            if d == u32::from(b':') {
                items.push(Item::Class(class_named(inner)?));
                continue;
            }
            if inner.len() != 1 {
                return None;
            }
            inner[0]
        } else if c == u32::from(b'\\') {
            i += 1;
            let e = *p.get(i)?;
            i += 1;
            e
        } else {
            i += 1;
            c
        };
        // a range `lo-hi` (a `-` before `]` is literal)
        if p.get(i) == Some(&u32::from(b'-'))
            && let Some(&hi0) = p.get(i + 1)
            && hi0 != u32::from(b']')
        {
            let (hi, next) = if hi0 == u32::from(b'\\') {
                (*p.get(i + 2)?, i + 3)
            } else if hi0 == u32::from(b'[')
                && p.get(i + 2)
                    .is_some_and(|&d| d == u32::from(b'.') || d == u32::from(b'='))
            {
                // [.c.] as the end of a range
                let d = p[i + 2];
                if p.get(i + 4) == Some(&d) && p.get(i + 5) == Some(&u32::from(b']')) {
                    (p[i + 3], i + 6)
                } else {
                    return None;
                }
            } else {
                (hi0, i + 2)
            };
            items.push(Item::Range(lo, hi));
            i = next;
        } else {
            items.push(Item::Ch(lo));
        }
    }
}

fn compile(p: &[u32]) -> Vec<Tok> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < p.len() {
        let c = p[i];
        match char::from_u32(c) {
            Some('*') => {
                if v.last() != Some(&Tok::Star) {
                    v.push(Tok::Star);
                }
                i += 1;
            }
            Some('?') => {
                v.push(Tok::Any);
                i += 1;
            }
            Some('\\') => {
                match p.get(i + 1) {
                    Some(&e) => v.push(Tok::Lit(e)),
                    // a trailing backslash: glibc returns FNM_NOMATCH for every string
                    None => v.push(Tok::Set {
                        neg: false,
                        items: Vec::new(),
                    }),
                }
                i += 2;
            }
            Some('[') => match bracket(p, i + 1) {
                Some((t, next)) => {
                    v.push(t);
                    i = next;
                }
                None => {
                    v.push(Tok::Lit(c));
                    i += 1;
                }
            },
            _ => {
                v.push(Tok::Lit(c));
                i += 1;
            }
        }
    }
    v
}

fn lower(c: u32, chars: bool) -> u32 {
    if c < 128 {
        return u32::from((c as u8).to_ascii_lowercase());
    }
    if chars && let Some(ch) = char::from_u32(c) {
        let mut l = ch.to_lowercase();
        if let (Some(x), None) = (l.next(), l.next()) {
            return x as u32;
        }
    }
    c
}

fn upper(c: u32, chars: bool) -> u32 {
    if c < 128 {
        return u32::from((c as u8).to_ascii_uppercase());
    }
    if chars && let Some(ch) = char::from_u32(c) {
        let mut u = ch.to_uppercase();
        if let (Some(x), None) = (u.next(), u.next()) {
            return x as u32;
        }
    }
    c
}

fn in_class(k: Class, c: u32, chars: bool) -> bool {
    if c < 128 {
        let b = c as u8;
        return match k {
            Class::Alnum => b.is_ascii_alphanumeric(),
            Class::Alpha => b.is_ascii_alphabetic(),
            Class::Blank => b == b' ' || b == b'\t',
            Class::Cntrl => b.is_ascii_control(),
            Class::Digit => b.is_ascii_digit(),
            Class::Graph => b.is_ascii_graphic(),
            Class::Lower => b.is_ascii_lowercase(),
            Class::Print => b.is_ascii_graphic() || b == b' ',
            Class::Punct => b.is_ascii_punctuation(),
            Class::Space => b.is_ascii_whitespace() || b == 0x0b,
            Class::Upper => b.is_ascii_uppercase(),
            Class::Xdigit => b.is_ascii_hexdigit(),
        };
    }
    if !chars {
        return false;
    }
    let Some(ch) = char::from_u32(c) else {
        return false;
    };
    match k {
        Class::Alnum => ch.is_alphanumeric(),
        Class::Alpha => ch.is_alphabetic(),
        Class::Blank => ch.is_whitespace() && ch != '\n',
        Class::Cntrl => ch.is_control(),
        Class::Digit | Class::Xdigit => false,
        Class::Graph => !ch.is_control() && !ch.is_whitespace(),
        Class::Lower => ch.is_lowercase(),
        Class::Print => !ch.is_control(),
        Class::Punct => !ch.is_alphanumeric() && !ch.is_control() && !ch.is_whitespace(),
        Class::Space => ch.is_whitespace(),
        Class::Upper => ch.is_uppercase(),
    }
}

fn set_has(items: &[Item], c: u32, fold: bool, chars: bool) -> bool {
    let one = |c: u32| {
        items.iter().any(|it| match *it {
            Item::Ch(x) => x == c,
            Item::Range(a, b) => a <= c && c <= b,
            Item::Class(k) => in_class(k, c, chars),
        })
    };
    one(c) || (fold && (one(lower(c, chars)) || one(upper(c, chars))))
}

fn tok_matches(t: &Tok, c: u32, fold: bool, chars: bool) -> bool {
    match t {
        Tok::Any => true,
        Tok::Lit(x) => *x == c || (fold && lower(*x, chars) == lower(c, chars)),
        Tok::Set { neg, items } => set_has(items, c, fold, chars) != *neg,
        // `run` handles stars before asking: a star never matches one character here
        Tok::Star => false,
    }
}

/// The classic one-backtrack-point match: without `FNM_PATHNAME` a later `*` can always
/// absorb what an earlier one would, so only the last star needs to be retried.
fn run(p: &[Tok], s: &[u32], fold: bool, chars: bool) -> bool {
    let (mut pi, mut si) = (0, 0);
    let mut back: Option<(usize, usize)> = None;
    while si < s.len() {
        if pi < p.len() {
            if p[pi] == Tok::Star {
                back = Some((pi + 1, si));
                pi += 1;
                continue;
            }
            if tok_matches(&p[pi], s[si], fold, chars) {
                pi += 1;
                si += 1;
                continue;
            }
        }
        match back {
            Some((bp, bs)) => {
                pi = bp;
                si = bs + 1;
                back = Some((bp, bs + 1));
            }
            None => return false,
        }
    }
    p[pi..].iter().all(|t| *t == Tok::Star)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(p: &str, s: &str) -> bool {
        Glob::new(p.as_bytes(), false, true).matches(s.as_bytes())
    }

    #[test]
    fn stars_questions_and_escapes() {
        assert!(m("*.txt", "a.txt"));
        assert!(m("*.txt", ".txt"));
        assert!(!m("*.txt", "a.txt~"));
        assert!(m("a*b*c", "aXbYbZc"));
        assert!(!m("a*b*c", "aXbYbZ"));
        assert!(m("?", "é"));
        assert!(!m("??", "é"));
        assert!(m("*", "a/b"));
        assert!(m("\\*", "*"));
        assert!(!m("\\*", "a"));
        assert!(!m("a\\", "a"));
        assert!(!m("a\\", "a\\"));
        assert!(m("", ""));
        assert!(!m("", "a"));
    }

    #[test]
    fn brackets() {
        assert!(m("[abc]", "b"));
        assert!(!m("[!abc]", "b"));
        assert!(m("[^abc]", "d"));
        assert!(m("[a-c]x", "bx"));
        assert!(m("[]]", "]"));
        assert!(m("[!]]", "a"));
        assert!(m("[a-]", "-"));
        assert!(m("[[:digit:]]*", "1abc"));
        assert!(!m("[[:digit:]]*", "abc"));
        assert!(m("[", "["));
        assert!(m("[ab", "[ab"));
        assert!(m("[[.a.]]", "a"));
        assert!(m("[\\]]", "]"));
    }

    #[test]
    fn casefold_and_bytes() {
        let g = Glob::new(b"*.TXT", true, true);
        assert!(g.matches(b"a.txt"));
        let g = Glob::new(b"?", false, true);
        assert!(g.matches(b"\xff"));
        assert!(!g.matches(b"\xff\xfe"));
        let c = Glob::new("?".as_bytes(), false, false);
        assert!(!c.matches("é".as_bytes()), "C locale: two bytes");
        let g = Glob::new("[é]".as_bytes(), true, true);
        assert!(g.matches("É".as_bytes()));
    }
}
