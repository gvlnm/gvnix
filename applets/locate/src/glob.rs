//! The glob matcher for a pattern that holds a wildcard, which plocate hands to
//! `fnmatch(3)` with flags 0 or `FNM_CASEFOLD` (`needle.cpp:14-24`): no `FNM_PATHNAME` and
//! no `FNM_PERIOD`, so `*` and `?` cross `/` and a leading `.` is ordinary, and the whole
//! path (or, with `-b`, the base name) must match the pattern.
//!
//! File names are bytes. In a UTF-8 locale — the reference image's is `C.UTF-8`, and it is
//! what `gvnix` uses — a pattern and a path that are both valid UTF-8 are matched by
//! characters, because glibc converts both to wide strings: `'*n?'` matches `Ünï` (the `?`
//! is the one character `ï`; measured). With an invalid sequence on either side, or in the C
//! locale, it matches by bytes, and so do we. `[...]` takes ranges, `!` and `^` negate,
//! `[:name:]` names a class, `[.c.]` and `[=c=]` stand for one character, `\` quotes the
//! next character, and a `[` without its `]` is an ordinary character.

/// One thing a subject unit must be.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Ch(u32),
    Range(u32, u32),
    Class(Class),
}

/// The twelve POSIX character classes, in the C locale for bytes and by Unicode property
/// for characters, as glibc's `C.UTF-8` answers them (`Ü` is `[:upper:]`; measured).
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

/// A compiled pattern, in both the character and the byte reading of itself.
#[derive(Clone, Debug)]
pub struct Glob {
    fold: bool,
    utf8: bool,
    /// The character reading, when the pattern is valid UTF-8 and the locale is UTF-8.
    chars: Option<Vec<Tok>>,
    bytes: Vec<Tok>,
}

impl Glob {
    /// `fold` is `FNM_CASEFOLD` (`-i`); `utf8` is the locale's codeset.
    pub fn new(pat: &[u8], fold: bool, utf8: bool) -> Glob {
        Glob {
            fold,
            utf8,
            chars: if utf8 {
                std::str::from_utf8(pat)
                    .ok()
                    .map(|s| compile(&s.chars().map(u32::from).collect::<Vec<_>>()))
            } else {
                None
            },
            bytes: compile(&pat.iter().map(|&b| u32::from(b)).collect::<Vec<_>>()),
        }
    }

    /// `fnmatch(pattern, subject, flags) == 0`. `buf` is the caller's scratch: the subject's
    /// units go into it instead of a `Vec` allocated per row, because a scan tests every
    /// row of the database against every glob needle and G10 times the whole scan (the
    /// buffer is reused across rows and patterns; the units themselves are rebuilt each
    /// call — the decode is per haystack, the allocation is not).
    pub fn matches(&self, subject: &[u8], buf: &mut Vec<u32>) -> bool {
        if self.utf8
            && let Some(toks) = &self.chars
            && let Ok(t) = std::str::from_utf8(subject)
        {
            buf.clear();
            buf.extend(t.chars().map(u32::from));
            return run(toks, buf, self.fold, true);
        }
        buf.clear();
        buf.extend(subject.iter().map(|&b| u32::from(b)));
        run(&self.bytes, buf, self.fold, false)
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

const C_LO: u32 = b'[' as u32;
const C_HI: u32 = b']' as u32;
const C_NOT: u32 = b'!' as u32;
const C_CAR: u32 = b'^' as u32;
const C_DASH: u32 = b'-' as u32;
const C_BSL: u32 = b'\\' as u32;
const C_COL: u32 = b':' as u32;
const C_DOT: u32 = b'.' as u32;
const C_EQU: u32 = b'=' as u32;

/// A bracket expression starting at `i` (the position after its `[`): the set and the index
/// after its `]`, or `None` when it never closes, which makes the `[` an ordinary character.
fn bracket(p: &[u32], mut i: usize) -> Option<(Tok, usize)> {
    let mut neg = false;
    if p.get(i) == Some(&C_NOT) || p.get(i) == Some(&C_CAR) {
        neg = true;
        i += 1;
    }
    let mut items = Vec::new();
    let mut first = true;
    loop {
        let c = *p.get(i)?;
        if c == C_HI && !first {
            return Some((Tok::Set { neg, items }, i + 1));
        }
        first = false;
        // A collating `[.c.]` or equivalence `[=c=]` is the one character inside it, which
        // is all the core's regex engine supports of them either.
        let lo = if c == C_LO
            && matches!(p.get(i + 1), Some(&d) if d == C_COL || d == C_DOT || d == C_EQU)
        {
            let d = p[i + 1];
            let start = i + 2;
            let mut j = start;
            loop {
                if j + 1 >= p.len() {
                    return None;
                }
                if p[j] == d && p[j + 1] == C_HI {
                    break;
                }
                j += 1;
            }
            let inner = &p[start..j];
            i = j + 2;
            if d == C_COL {
                items.push(Item::Class(class_named(inner)?));
                continue;
            }
            if inner.len() != 1 {
                return None;
            }
            inner[0]
        } else if c == C_BSL {
            i += 1;
            let e = *p.get(i)?;
            i += 1;
            e
        } else {
            i += 1;
            c
        };
        // A range, whose `-` before the `]` is an ordinary member.
        if p.get(i) == Some(&C_DASH) && p.get(i + 1).is_some_and(|&hi| hi != C_HI) {
            let (hi, next) = match p.get(i + 1).copied() {
                Some(C_BSL) => (*p.get(i + 2)?, i + 3),
                Some(C_LO) if matches!(p.get(i + 2), Some(&d) if d == C_DOT || d == C_EQU) => {
                    let d = p[i + 2];
                    if p.get(i + 4) == Some(&d) && p.get(i + 5) == Some(&C_HI) {
                        (p[i + 3], i + 6)
                    } else {
                        return None;
                    }
                }
                Some(h) => (h, i + 2),
                None => return None,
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
        match char::from_u32(p[i]) {
            Some('*') => {
                // glibc collapses nothing, but consecutive stars cost nothing either.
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
                    // A pattern that ends in `\` matches nothing (glibc's `fnmatch` of a
                    // trailing backslash runs out of pattern).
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
                    v.push(Tok::Lit(p[i]));
                    i += 1;
                }
            },
            _ => {
                v.push(Tok::Lit(p[i]));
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
        Class::Digit => ch.is_numeric(),
        Class::Graph => !ch.is_control() && !ch.is_whitespace(),
        Class::Lower => ch.is_lowercase(),
        Class::Print => !ch.is_control(),
        Class::Punct => !ch.is_alphanumeric() && !ch.is_control() && !ch.is_whitespace(),
        Class::Space => ch.is_whitespace(),
        Class::Upper => ch.is_uppercase(),
        Class::Xdigit => false,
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
        // `run` asks a star nothing: it absorbs subject units on its own.
        Tok::Star => false,
    }
}

/// The greedy scan with the one backtrack point: a star absorbs units until the rest of the
/// pattern mismatches, and then gives one back at a time.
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
        let mut buf = Vec::new();
        Glob::new(p.as_bytes(), false, true).matches(s.as_bytes(), &mut buf)
    }

    /// §2: the glob is anchored to the whole path (`Docs/*` does not match
    /// `/work/t/Docs/Readme.md`, `*.rs` does); `*` crosses `/` (card §1.1, measured).
    #[test]
    fn anchored_and_crossing() {
        assert!(m("*.rs", "/work/t/src/main.rs"));
        assert!(!m("Docs/*", "/work/t/Docs/Readme.md"));
        assert!(m("/work/t/Docs/*", "/work/t/Docs/Readme.md"));
        assert!(m("*s*", "/work/t/src"));
        assert!(!m("s*", "/work/t/src"));
        assert!(m("*/[A-Z]*", "/work/t/Docs"));
        assert!(!m("*/[A-Z]*", "/work/t/src"));
        assert!(m("*star*name*", "/work/t/star*name"));
    }

    /// The card's §7.5: `\*` quotes the star, so the pattern is the literal text.
    #[test]
    fn escapes() {
        assert!(m("\\*name", "*name"));
        assert!(!m("\\*name", "xname"));
        assert!(m("*a\\*b", "a*b"));
        assert!(!m("a\\", "a"));
        assert!(!m("a\\", "a\\"));
    }

    /// Measured: in a UTF-8 locale `?` is one character, not one byte — `locate
    /// '/work/g3/?'` printed `/work/g3/Ü`, a two-byte name.
    #[test]
    fn characters_and_bytes() {
        assert!(m("*/t/Ün?", "/work/t/Ünï"));
        assert!(m("?", "é"), "é is one character");
        assert!(!m("??", "é"), "and not two");
        assert!(m("*é*", "/work/t/é.txt"));
        // The card's other é row: a name whose bytes are not a character does not answer to
        // `*é*`, because the pattern's é is two bytes and the name's is not a sequence at all.
        let mut buf = Vec::new();
        assert!(
            !Glob::new("*é*".as_bytes(), false, true).matches(b"/work/t/caf\xe9/inner", &mut buf)
        );
        let bytes = Glob::new("?".as_bytes(), false, false);
        assert!(
            !bytes.matches("é".as_bytes(), &mut buf),
            "the C locale sees two bytes"
        );
        assert!(bytes.matches("é".as_bytes().get(..1).unwrap(), &mut buf));
    }

    #[test]
    fn brackets() {
        assert!(m("[abc]", "b"));
        assert!(!m("[!abc]", "b"));
        assert!(m("[^abc]", "d"));
        assert!(m("[]]", "]"));
        assert!(m("[!]]", "a"));
        assert!(m("[a-]", "-"));
        // The class is one member of the bracket: `[[[:upper:]]]` is the class followed by a
        // literal `]`, and the reference prints nothing for `[[[:upper:]]]*` (measured).
        assert!(m("[[:upper:]]*", "Docs"));
        assert!(!m("[[[:upper:]]]*", "Docs"));
        assert!(m("[[:upper:]]", "Ü"), "C.UTF-8: Ü is upper");
        assert!(m("[[.a.]]", "a"));
        assert!(m("[\\]]", "]"));
        // The reference never matches these two: `/work/g3/[ab` answers
        // "Pattern '/work/g3/[ab' ended prematurely" and exit 1 (measured), which is
        // `Needle::build`'s doing and is tested in `run.rs`. `compile` keeps a total
        // fnmatch-shaped fallback for a `Glob` handed an unterminated bracket directly.
        assert!(m("[", "["));
        assert!(m("[ab", "[ab"));
        assert!(!m("[a-c]", "d"));
        assert!(m("[a-c][0-9]", "b7"));
    }

    /// §2's `-i`: `FNM_CASEFOLD` folds both ways, for ASCII and for characters.
    #[test]
    fn fold() {
        let mut buf = Vec::new();
        let mut f =
            |p: &str, s: &str| Glob::new(p.as_bytes(), true, true).matches(s.as_bytes(), &mut buf);
        // The glob is anchored to the whole name, so these fold both ways on the whole path.
        assert!(f("*.RS", "/work/t/src/Main.RS"));
        assert!(f("*/src/MAIN.RS", "/work/t/src/main.rs"));
        assert!(f("main.rs", "MAIN.RS"));
        assert!(f("*Ï", "/work/t/Ünï"));
        assert!(f("*/[A-Z]*", "/work/t/docs"));
        assert!(!f("*xyz", "/work/t/a"));
    }
}
