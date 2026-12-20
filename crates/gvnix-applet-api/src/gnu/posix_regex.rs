//! GNU regular expressions (glibc `regcomp` syntaxes) on the `regex` engines, with POSIX
//! leftmost-longest matching: `grep` (BRE/ERE), `sed` (BRE/ERE with its escapes and the
//! `I`/`M` flags), `find -regex` (emacs/BRE/ERE), `nl -b p`.
//!
//! Syntax ([`Dialect`]):
//! - **Basic** (BRE): `\(` `\)` `\{m,n\}` `*`, and GNU's `\+` `\?` `\|`; `+ ? { | ( )` are
//!   literal.
//! - **Extended** (ERE): `( ) { } + ? |` are operators; `\` quotes.
//! - **Emacs** (`find`'s default): `\(` `\)` `\|` group and alternate, `* + ?` repeat, no
//!   intervals, no `[:class:]` (a `[` in brackets is literal).
//!
//! In BRE and emacs `^` and `$` are anchors only where an anchor makes sense (the start of
//! the pattern, of a group or of an alternative; the end likewise); elsewhere they are
//! literal, as a `*` with nothing to repeat is. GNU's `\w \W \s \S \b \B \< \> \` \'` work
//! in every dialect.
//!
//! Matching is POSIX's leftmost-longest: of the matches that start leftmost, the longest
//! (`echo abcd | sed -E 's/a|ab/X/'` is `Xcd`; Rust's leftmost-first would say `Xbcd`). The
//! start is the ordinary search's (it is leftmost too); the end comes from an anchored
//! search that keeps every match state (`MatchKind::All`). Groups are filled for that span.
//!
//! Not supported: back-references (`\1` in a pattern; [`PosixRegexError::BackReference`]),
//! collating elements other than one character.

use regex_automata::meta::Regex;
use regex_automata::util::captures::Captures;
use regex_automata::util::syntax;
use regex_automata::{Anchored, Input, MatchKind};

/// The regcomp syntax.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dialect {
    #[default]
    Basic,
    Extended,
    Emacs,
}

/// How to compile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PosixOptions {
    pub dialect: Dialect,
    /// `I`, `grep -i`, `-iregex`.
    pub icase: bool,
    /// sed's `M`: `^`/`$` also at embedded newlines (`` \` `` and `\'` stay the buffer's).
    pub multiline: bool,
    /// A UTF-8 locale: `.` and brackets match characters; otherwise bytes.
    pub utf8: bool,
    /// sed's escapes in a regex: `\n \t \f \v \a \r`, `\dNNN`, `\oNNN`, `\xHH`, `\cX`.
    pub sed_escapes: bool,
}

/// What `regcomp` would refuse, with glibc's message ([`std::fmt::Display`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PosixRegexError {
    /// `Unmatched [, [^, [:, [., or [=`
    Bracket,
    /// `Invalid regular expression`: the pattern ends right after a bracket's `[` or `[^`
    /// (glibc's REG_BADPAT; grep and find say it for `[`, `a[`, `[^`; api-0.95)
    Invalid,
    /// `Unmatched ( or \(`
    OpenParen,
    /// `Unmatched ) or \)`
    CloseParen,
    /// `Unmatched \{`
    OpenBrace,
    /// `Invalid content of \{\}`
    BraceContent,
    /// `Invalid preceding regular expression`
    Preceding,
    /// `Invalid character class name`
    ClassName,
    /// `Invalid range end`
    RangeEnd,
    /// `Trailing backslash`
    TrailingBackslash,
    /// A back-reference (`\1`): no engine here supports them.
    BackReference,
    /// `Regular expression too big` (or the engine refused the translation)
    TooBig,
}

impl std::fmt::Display for PosixRegexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PosixRegexError::Bracket => "Unmatched [, [^, [:, [., or [=",
            PosixRegexError::Invalid => "Invalid regular expression",
            PosixRegexError::OpenParen => "Unmatched ( or \\(",
            PosixRegexError::CloseParen => "Unmatched ) or \\)",
            PosixRegexError::OpenBrace => "Unmatched \\{",
            PosixRegexError::BraceContent => "Invalid content of \\{\\}",
            PosixRegexError::Preceding => "Invalid preceding regular expression",
            PosixRegexError::ClassName => "Invalid character class name",
            PosixRegexError::RangeEnd => "Invalid range end",
            PosixRegexError::TrailingBackslash => "Trailing backslash",
            PosixRegexError::BackReference => "back-references are not supported by gvnix",
            PosixRegexError::TooBig => "Regular expression too big",
        })
    }
}

impl std::error::Error for PosixRegexError {}

/// A pattern unit: a character, or a byte that is not part of valid UTF-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum U {
    C(char),
    B(u8),
}

fn units(p: &[u8]) -> Vec<U> {
    let mut v = Vec::with_capacity(p.len());
    for chunk in p.utf8_chunks() {
        v.extend(chunk.valid().chars().map(U::C));
        v.extend(chunk.invalid().iter().map(|&b| U::B(b)));
    }
    v
}

fn push_char(out: &mut String, c: char) {
    // `<` and `>` cannot be escaped in the target syntax (`\<` is reserved there)
    if c.is_ascii_punctuation() && c != '<' && c != '>' {
        out.push('\\');
        out.push(c);
    } else if c == '\n' {
        out.push_str("\\n");
    } else if c.is_control() {
        out.push_str(&format!("\\x{{{:x}}}", c as u32));
    } else {
        out.push(c);
    }
}

fn push_byte(out: &mut String, b: u8) {
    out.push_str(&format!("(?-u:\\x{b:02X})"));
}

fn push_unit(out: &mut String, u: U) {
    match u {
        U::C(c) => push_char(out, c),
        U::B(b) => push_byte(out, b),
    }
}

/// A char of `p` at `i`, if it is one.
fn ch(p: &[U], i: usize) -> Option<char> {
    match p.get(i) {
        Some(U::C(c)) => Some(*c),
        _ => None,
    }
}

const CLASSES: &[&str] = &[
    "alnum", "alpha", "blank", "cntrl", "digit", "graph", "lower", "print", "punct", "space",
    "upper", "xdigit",
];

/// A bracket expression starting after `[`: its translation and the index after `]`.
fn bracket(
    p: &[U],
    mut i: usize,
    classes: bool,
    sed: bool,
) -> Result<(String, usize), PosixRegexError> {
    let mut out = String::from("[");
    if ch(p, i) == Some('^') {
        out.push('^');
        i += 1;
    }
    let mut first = true;
    // the last item was a single character (a range may follow)
    loop {
        let Some(&u) = p.get(i) else {
            // nothing after `[` / `[^` at all is glibc's BADPAT, anything more its EBRACK
            return Err(if first {
                PosixRegexError::Invalid
            } else {
                PosixRegexError::Bracket
            });
        };
        if u == U::C(']') && !first {
            out.push(']');
            return Ok((out, i + 1));
        }
        first = false;
        if u == U::C('[')
            && let Some(d) = ch(p, i + 1)
            && matches!(d, ':' | '=' | '.')
            && (classes || d != ':')
        {
            let start = i + 2;
            let mut j = start;
            while j + 1 < p.len() && !(p[j] == U::C(d) && p[j + 1] == U::C(']')) {
                j += 1;
            }
            if j + 1 >= p.len() {
                return Err(PosixRegexError::Bracket);
            }
            let inner = &p[start..j];
            i = j + 2;
            if d == ':' {
                let name: String = inner
                    .iter()
                    .map(|u| match u {
                        U::C(c) => *c,
                        U::B(_) => '\u{fffd}',
                    })
                    .collect();
                if !CLASSES.contains(&name.as_str()) {
                    return Err(PosixRegexError::ClassName);
                }
                out.push_str(&format!("[:{name}:]"));
            } else {
                // [=c=] and [.c.]: one character, as itself
                if inner.len() != 1 {
                    return Err(PosixRegexError::Bracket);
                }
                push_unit(&mut out, inner[0]);
            }
            continue;
        }
        // a range `a-z` (a `-` first, last, or after a range is literal)
        if ch(p, i + 1) == Some('-') && p.get(i + 2).is_some_and(|&x| x != U::C(']')) {
            let (U::C(lo), Some(U::C(hi))) = (u, p.get(i + 2).copied()) else {
                // a range over invalid bytes: each end as itself
                push_unit(&mut out, u);
                out.push_str("\\-");
                i += 2;
                continue;
            };
            if hi < lo {
                return Err(PosixRegexError::RangeEnd);
            }
            push_char(&mut out, lo);
            out.push('-');
            push_char(&mut out, hi);
            i += 3;
            continue;
        }
        // sed turns `\n` (and `\t`…) into the character before regcomp, brackets too
        if sed && u == U::C('\\') {
            let e = match ch(p, i + 1) {
                Some('n') => Some('\n'),
                Some('t') => Some('\t'),
                Some('r') => Some('\r'),
                Some('f') => Some('\x0C'),
                Some('v') => Some('\x0B'),
                Some('a') => Some('\x07'),
                _ => None,
            };
            if let Some(e) = e {
                push_char(&mut out, e);
                i += 2;
                continue;
            }
        }
        match u {
            // inside brackets the target treats these specially; here they are literal
            U::C(c) => push_char(&mut out, c),
            U::B(b) => out.push_str(&format!("\\x{b:02X}")),
        }
        i += 1;
    }
}

/// The value of sed's numeric escapes (`\d065`, `\o101`, `\x41`).
fn numeric_escape(p: &[U], i: usize, radix: u32, max: usize) -> Option<(u32, usize)> {
    let mut v: u32 = 0;
    let mut n = 0;
    while n < max
        && let Some(c) = ch(p, i + n)
        && let Some(d) = c.to_digit(radix)
    {
        v = v * radix + d;
        n += 1;
    }
    (n > 0).then_some((v, n))
}

/// Translates a GNU pattern to the target syntax (without flags or anchoring).
pub fn translate(pat: &[u8], o: &PosixOptions) -> Result<String, PosixRegexError> {
    translate_rules(pat, o, false).map(|(t, _)| t)
}

/// [`translate`] under glibc `regcomp`'s rules (`dfa == false`: sed, find, nl) or GNU
/// grep's dfa's (`dfa == true`), which differ for a repetition with nothing to repeat
/// (measured with grep 3.11 and sed 4.9, api-0.94):
/// - ERE `*`, `+`, `?` or an interval at the start of an expression (of the pattern, after
///   `|`, `(` or `^`): regcomp says `Invalid preceding regular expression`; dfa drops the
///   operator and warns `* at start of expression` (`{...}` for an interval).
/// - ERE `{` that starts no valid interval: regcomp's error at a start, its own error after
///   an atom (`a{1`); dfa takes the `{` literally.
/// - BRE `\{m\}` at the start: dfa takes it literally (`{m}`).
///
/// The warnings come back with the translation, in order, one per dropped operator.
fn translate_rules(
    pat: &[u8],
    o: &PosixOptions,
    dfa: bool,
) -> Result<(String, Vec<String>), PosixRegexError> {
    let p = units(pat);
    let d = o.dialect;
    let (group_esc, alt_esc, plain_repeat, interval) = match d {
        // (`\(` groups, `\|` alternates, `+ ?` are plain operators, intervals and how)
        Dialect::Emacs => (true, true, true, None),
        Dialect::Basic => (true, true, false, Some(true)),
        Dialect::Extended => (false, false, true, Some(false)),
    };
    let mut t = Tr {
        start: true,
        lead: true,
        ere: d == Dialect::Extended,
        dfa,
        ..Default::default()
    };
    let mut i = 0;
    while i < p.len() {
        let u = p[i];
        let c = match u {
            U::B(b) => {
                t.atom();
                push_byte(&mut t.out, b);
                i += 1;
                continue;
            }
            U::C(c) => c,
        };
        if c == '\\' {
            let Some(nu) = p.get(i + 1).copied() else {
                return Err(PosixRegexError::TrailingBackslash);
            };
            i += 2;
            let U::C(n) = nu else {
                t.atom();
                push_unit(&mut t.out, nu);
                continue;
            };
            match n {
                '(' if group_esc => t.open(),
                ')' if group_esc => t.close()?,
                '|' if alt_esc => t.alt(),
                '{' if interval == Some(true)
                    && dfa
                    && t.last.is_none()
                    && t.anchor_at.is_some()
                    && !t.anchor_lead =>
                {
                    // grep: an interval after an anchor repeats the anchor
                    match interval_body(&p, &mut i, true)? {
                        Some(b) => t.repeat_anchor(interval_min(&b)),
                        None => return Err(PosixRegexError::Preceding),
                    }
                }
                '{' if interval == Some(true) && dfa && t.last.is_none() => {
                    // grep: a BRE interval with nothing to repeat is literal text
                    t.atom();
                    t.out.push_str("\\{");
                }
                '{' if interval == Some(true) => {
                    match interval_body(&p, &mut i, d == Dialect::Basic)? {
                        Some(b) if t.last.is_some() => t.quantify(&b),
                        _ => return Err(PosixRegexError::Preceding),
                    }
                }
                '+' | '?' if !plain_repeat => t.repeat(n)?,
                '1'..='9' => return Err(PosixRegexError::BackReference),
                'w' | 'W' | 's' | 'S' => {
                    t.atom();
                    t.out.push('\\');
                    t.out.push(n);
                }
                '<' => t.anchor(r"\b{start}"),
                '>' => t.anchor(r"\b{end}"),
                'b' => t.anchor(r"\b"),
                'B' => t.anchor(r"\B"),
                '`' => t.anchor(r"\A"),
                '\'' => t.anchor(r"\z"),
                _ => {
                    t.atom();
                    if !(o.sed_escapes && sed_escape(&p, n, &mut i, &mut t.out)) {
                        push_char(&mut t.out, n);
                    }
                }
            }
            continue;
        }
        i += 1;
        match c {
            '(' if !group_esc => t.open(),
            ')' if !group_esc && !t.groups.is_empty() => t.close()?,
            '|' if !alt_esc => t.alt(),
            '{' if interval == Some(false) && t.last.is_some() => {
                // after an atom an ERE `{` is an interval, and must be a valid one (regcomp);
                // grep's dfa takes a `{` that starts no valid interval literally (`a{1`)
                let at = i;
                match interval_body(&p, &mut i, false) {
                    Ok(Some(b)) => t.quantify(&b),
                    Ok(None) | Err(_) if dfa => {
                        i = at;
                        t.atom();
                        t.out.push_str("\\{");
                    }
                    Ok(None) => return Err(PosixRegexError::BraceContent),
                    Err(e) => return Err(e),
                }
            }
            '{' if interval == Some(false) => {
                // nothing to repeat. regcomp: an error; dfa: after an anchor the anchor is
                // repeated, else an interval is dropped with a warning, any other `{` literal
                if !dfa {
                    return Err(PosixRegexError::Preceding);
                }
                let at = i;
                if t.anchor_at.is_some() {
                    if let Ok(Some(b)) = interval_body(&p, &mut i, false) {
                        if t.anchor_lead {
                            t.warnings.push("{...} at start of expression".into());
                        }
                        t.repeat_anchor(interval_min(&b));
                        continue;
                    }
                    i = at;
                }
                if let Ok(Some(_)) = interval_body(&p, &mut i, false) {
                    t.warnings.push("{...} at start of expression".into());
                } else {
                    i = at;
                    t.atom();
                    t.out.push_str("\\{");
                }
            }
            '*' => t.repeat('*')?,
            '+' | '?' if plain_repeat => t.repeat(c)?,
            '[' => {
                let (b, next) = bracket(&p, i, d != Dialect::Emacs, o.sed_escapes)?;
                t.atom();
                t.out.push_str(&b);
                i = next;
            }
            '.' => {
                t.atom();
                t.out.push('.');
            }
            '^' if t.start || d == Dialect::Extended => t.anchor("^"),
            '$' if {
                let rest = &p[i..];
                rest.is_empty()
                    || d == Dialect::Extended
                    || (group_esc
                        && (rest.starts_with(&[U::C('\\'), U::C(')')])
                            || rest.starts_with(&[U::C('\\'), U::C('|')])))
            } =>
            {
                t.anchor("$")
            }
            other => {
                t.atom();
                push_char(&mut t.out, other);
            }
        }
    }
    if !t.groups.is_empty() {
        return Err(PosixRegexError::OpenParen);
    }
    Ok((t.out, t.warnings))
}

/// The translation so far, and where its last atom starts (for repeats).
#[derive(Default)]
struct Tr {
    out: String,
    /// The start of the last atom in `out` (`None` after an anchor or at a start).
    last: Option<usize>,
    /// The last atom is already repeated (`a*` then `*`: wrap it as a group).
    repeated: bool,
    /// At the start of an expression (a `*` here is literal, `^` an anchor).
    start: bool,
    /// The `(` of each open group.
    groups: Vec<usize>,
    /// ERE: an operator with nothing to repeat is not literal (regcomp: an error; dfa: dropped).
    ere: bool,
    /// GNU grep's dfa rules ([`translate_rules`]).
    dfa: bool,
    /// dfa's warnings, in order.
    warnings: Vec<String>,
    /// Only anchors since the start of the expression (dfa: anchors do not end the start).
    lead: bool,
    /// dfa: where the last anchor's text starts in `out` (a repeat that follows repeats it).
    anchor_at: Option<usize>,
    /// dfa: that anchor came while only anchors stood in the expression.
    anchor_lead: bool,
}

impl Tr {
    fn atom(&mut self) {
        self.last = Some(self.out.len());
        self.repeated = false;
        self.start = false;
        self.lead = false;
        self.anchor_at = None;
    }
    fn anchor(&mut self, a: &str) {
        // dfa: an anchor after an atom may be repeated; an anchor at the start leaves the
        // expression at its start (`\<*a`, `^*a`: the start rules)
        self.anchor_at = if self.dfa { Some(self.out.len()) } else { None };
        self.anchor_lead = self.lead;
        if self.dfa && self.lead {
            self.start = true;
        }
        self.out.push_str(a);
        self.last = None;
        self.repeated = false;
        if !self.dfa {
            self.start = false;
        }
    }
    /// dfa: a repeat of an anchor after an atom. A repeat that allows zero makes the anchor
    /// optional, i.e. gone (`b\<*a` matches `ba`); one that needs it once or more keeps it
    /// once (a zero-width test repeated is the same test).
    fn repeat_anchor(&mut self, min: u32) {
        if let Some(at) = self.anchor_at.take()
            && min == 0
        {
            self.out.truncate(at);
        }
    }
    fn open(&mut self) {
        self.groups.push(self.out.len());
        self.out.push('(');
        self.last = None;
        self.start = true;
        self.lead = true;
        self.anchor_at = None;
    }
    fn close(&mut self) -> Result<(), PosixRegexError> {
        let at = self.groups.pop().ok_or(PosixRegexError::CloseParen)?;
        self.out.push(')');
        self.last = Some(at);
        self.repeated = false;
        self.start = false;
        Ok(())
    }
    fn alt(&mut self) {
        self.out.push('|');
        self.last = None;
        self.start = true;
        self.lead = true;
        self.anchor_at = None;
    }
    /// `*`, `+`, `?`. With nothing to repeat: literal in BRE and emacs; in ERE regcomp's
    /// error, or dropped with a warning under dfa's rules.
    fn repeat(&mut self, op: char) -> Result<(), PosixRegexError> {
        // dfa: a repeat after an anchor repeats it; in ERE also at a start, with the start's
        // warning (`\<*a`, `^*a` match every `a`); in BRE at a start the `*` stays literal
        if self.dfa
            && self.last.is_none()
            && self.anchor_at.is_some()
            && (self.ere || !self.anchor_lead)
        {
            if self.anchor_lead {
                self.warnings.push(format!("{op} at start of expression"));
            }
            self.repeat_anchor(if op == '+' { 1 } else { 0 });
            return Ok(());
        }
        if self.start || self.last.is_none() {
            if self.ere {
                if !self.dfa {
                    return Err(PosixRegexError::Preceding);
                }
                self.warnings.push(format!("{op} at start of expression"));
                return Ok(());
            }
            self.atom();
            self.out.push('\\');
            self.out.push(op);
            return Ok(());
        }
        self.quantify(&op.to_string());
        Ok(())
    }
    fn quantify(&mut self, q: &str) {
        if self.repeated
            && let Some(at) = self.last
        {
            // `a**`, `a\{2\}*`: the repeated atom repeated again, as one group
            let inner = self.out.split_off(at);
            self.out.push_str("(?:");
            self.out.push_str(&inner);
            self.out.push(')');
        }
        self.out.push_str(q);
        self.repeated = true;
    }
}

/// The least count of an interval body (`{2,5}` → 2, `{0,3}` → 0).
fn interval_min(b: &str) -> u32 {
    b.trim_start_matches('{')
        .split([',', '}'])
        .next()
        .and_then(|m| m.parse().ok())
        .unwrap_or(0)
}

/// An interval `{m,n}` after its opening brace: `Some("{m,n}")` (`{,n}` as `{0,n}`), or
/// `None` for an ERE brace that is no interval (a literal there).
fn interval_body(p: &[U], i: &mut usize, bre: bool) -> Result<Option<String>, PosixRegexError> {
    let mut j = *i;
    let mut body = String::new();
    loop {
        match p.get(j) {
            None => {
                // runs out. glibc reads the lower bound first: a non-digit there followed by a
                // comma is "Invalid content of \{\}" (`l{m,n`, `l{m,`); anything else
                // `Unmatched \{` (`l{m`, `l{x`, `l{1,x`, `l{,n`, `l{1,2`), BRE and ERE alike
                // (sed 4.9, measured 2026-11-28). grep's dfa takes it literally instead.
                return Err(match body.split_once(',') {
                    Some((min, _)) if min.chars().any(|c| !c.is_ascii_digit()) => {
                        PosixRegexError::BraceContent
                    }
                    _ => PosixRegexError::OpenBrace,
                });
            }
            Some(U::C('\\')) if bre && ch(p, j + 1) == Some('}') => {
                j += 2;
                break;
            }
            Some(U::C('}')) if !bre => {
                j += 1;
                break;
            }
            Some(U::C(c)) => body.push(*c),
            Some(U::B(_)) => return Err(PosixRegexError::BraceContent),
        }
        j += 1;
    }
    let ok = !body.is_empty()
        && body.chars().all(|c| c.is_ascii_digit() || c == ',')
        && body.matches(',').count() <= 1;
    if !ok {
        return Err(PosixRegexError::BraceContent);
    }
    let body = match body.strip_prefix(',') {
        Some(rest) => format!("0,{rest}"),
        None => body,
    };
    if let Some((a, b)) = body.split_once(',')
        && !b.is_empty()
        && a.parse::<u32>().ok() > b.parse::<u32>().ok()
    {
        return Err(PosixRegexError::BraceContent);
    }
    if body
        .split(',')
        .any(|n| n.parse::<u32>().is_ok_and(|v| v > 32767))
    {
        return Err(PosixRegexError::TooBig);
    }
    *i = j;
    Ok(Some(format!("{{{body}}}")))
}
/// sed's escapes in a pattern; `true` when `n` was one (and `i` moved past its digits).
fn sed_escape(p: &[U], n: char, i: &mut usize, out: &mut String) -> bool {
    let lit = |out: &mut String, v: u32| match char::from_u32(v) {
        Some(c) if v < 0x80 => push_char(out, c),
        _ => push_byte(out, (v & 0xff) as u8),
    };
    match n {
        'n' => out.push_str("\\n"),
        't' => out.push_str("\\t"),
        'f' => out.push_str("\\x0C"),
        'v' => out.push_str("\\x0B"),
        'a' => out.push_str("\\x07"),
        'r' => out.push_str("\\r"),
        'd' | 'o' | 'x' => {
            let (radix, max) = match n {
                'd' => (10, 3),
                'o' => (8, 3),
                _ => (16, 2),
            };
            match numeric_escape(p, *i, radix, max) {
                Some((v, k)) => {
                    *i += k;
                    lit(out, v);
                }
                None => push_char(out, n),
            }
        }
        'c' => match ch(p, *i) {
            Some(x) => {
                *i += 1;
                lit(out, (x.to_ascii_uppercase() as u32) ^ 0x40);
            }
            None => return false,
        },
        _ => return false,
    }
    true
}

/// A compiled GNU regular expression.
#[derive(Clone, Debug)]
pub struct PosixRegex {
    /// Leftmost-first, unanchored: where the leftmost match starts, and its groups.
    first: Regex,
    /// Every match state, used anchored: where the longest match from a start ends.
    all: Regex,
    /// `(?:re)\z`, leftmost-first: the groups of a match that must end at a given place.
    to_end: Regex,
    /// The pattern as the engine sees it (for messages and `explain`).
    translated: String,
    /// grep's dfa warnings ([`PosixRegex::new_dfa`]).
    warnings: Vec<String>,
}

/// One match: the whole span and the groups (`None` when a group took no part).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PosixMatch {
    pub start: usize,
    pub end: usize,
    pub groups: Vec<Option<(usize, usize)>>,
}

impl PosixRegex {
    /// glibc `regcomp`'s syntax rules (sed, find, nl).
    pub fn new(pat: &[u8], o: &PosixOptions) -> Result<PosixRegex, PosixRegexError> {
        Self::build(pat, o, false)
    }

    /// GNU grep's rules (its dfa): an ERE repetition with nothing to repeat is dropped with a
    /// warning ([`PosixRegex::warnings`]) and an incomplete ERE interval is literal
    /// (api-0.94; `translate_rules` has the table).
    pub fn new_dfa(pat: &[u8], o: &PosixOptions) -> Result<PosixRegex, PosixRegexError> {
        Self::build(pat, o, true)
    }

    /// What grep warns about while compiling (`* at start of expression`), in order; empty
    /// for [`PosixRegex::new`]. grep prints each as `grep: warning: <text>`.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    fn build(pat: &[u8], o: &PosixOptions, dfa: bool) -> Result<PosixRegex, PosixRegexError> {
        let (body, warnings) = translate_rules(pat, o, dfa)?;
        let flags = format!(
            "(?{}{}{}{})",
            // with sed's `M`, `.` stops at a newline (REG_NEWLINE)
            if o.multiline { "" } else { "s" },
            if o.icase { "i" } else { "" },
            if o.multiline { "m" } else { "" },
            if o.utf8 { "" } else { "-u" },
        );
        let translated = format!("{flags}(?:{body})");
        let syn = syntax::Config::new().utf8(false);
        let build = |kind: MatchKind, pat: &str| {
            Regex::builder()
                .syntax(syn)
                .configure(
                    Regex::config()
                        .match_kind(kind)
                        .utf8_empty(false)
                        // scripts like mandelbrot.sed build large automata
                        .nfa_size_limit(Some(256 << 20))
                        .onepass_size_limit(Some(64 << 20))
                        .hybrid_cache_capacity(16 << 20)
                        // 64 KB, not 64 MB (2026-12-04, locate job 171): a run of `.` grew the dense
                        // DFA to the budget at compile time (0.9 s per engine at 64 MB, 2 ms at
                        // 64 KB, same 40 KB automaton kept, scan no slower); mandelbrot.sed
                        // compiles and runs identically
                        .dfa_size_limit(Some(64 << 10))
                        .dfa_state_limit(Some(100_000)),
                )
                .build(pat)
                .map_err(|_| PosixRegexError::TooBig)
        };
        Ok(PosixRegex {
            first: build(MatchKind::LeftmostFirst, &translated)?,
            all: build(MatchKind::All, &translated)?,
            to_end: build(MatchKind::LeftmostFirst, &format!("{flags}(?:{body})\\z"))?,
            translated,
            warnings,
        })
    }

    pub fn translated(&self) -> &str {
        &self.translated
    }

    /// The number of groups (`\(…\)`), without the whole match.
    pub fn groups(&self) -> usize {
        self.first
            .group_info()
            .group_len(regex_automata::PatternID::ZERO)
            .saturating_sub(1)
    }

    pub fn is_match(&self, hay: &[u8]) -> bool {
        self.first.is_match(hay)
    }

    /// Whether the whole of `hay` matches (`find -regex`, `expr`): one anchored search for
    /// the longest match from the start.
    pub fn full_match(&self, hay: &[u8]) -> bool {
        self.all
            .find(Input::new(hay).anchored(Anchored::Yes))
            .is_some_and(|m| m.end() == hay.len())
    }

    /// The leftmost-longest match starting at or after `at` (the text before `at` still
    /// counts for `^`, `\b` and friends).
    pub fn find_at(&self, hay: &[u8], at: usize) -> Option<(usize, usize)> {
        let m = self.first.find(Input::new(hay).range(at..))?;
        let end = self
            .all
            .find(Input::new(hay).range(m.start()..).anchored(Anchored::Yes))
            .map_or(m.end(), |l| l.end().max(m.end()));
        Some((m.start(), end))
    }

    /// Where a match may start, for a caller that only needs to know whether one lies in a
    /// range (api-0.93, grep's CONTRACT_REQUEST §2): the leftmost start at or after `at`,
    /// which is [`PosixRegex::find_at`]'s, and the end of the first alternative that matches
    /// there, without the second search for the longest. That end is never later than
    /// `find_at`'s, so a match ending inside a range is a match of that range. grep's buffer
    /// search asks this once per candidate line; on a dense file the longest-match step was
    /// most of its time.
    pub fn cand_at(&self, hay: &[u8], at: usize) -> Option<(usize, usize)> {
        self.first
            .find(Input::new(hay).range(at..))
            .map(|m| (m.start(), m.end()))
    }

    /// [`PosixRegex::find_at`] with the groups of that span.
    pub fn captures_at(&self, hay: &[u8], at: usize) -> Option<PosixMatch> {
        let mut caps: Captures = self.first.create_captures();
        self.first
            .search_captures(&Input::new(hay).range(at..), &mut caps);
        let m = caps.get_match()?;
        let start = m.start();
        let end = self
            .all
            .find(Input::new(hay).range(start..).anchored(Anchored::Yes))
            .map_or(m.end(), |l| l.end().max(m.end()));
        if end != m.end() {
            // the longest match is another path through the pattern: its groups, from a
            // search that must end exactly there (else the groups of the first path)
            let mut c2 = self.to_end.create_captures();
            self.to_end.search_captures(
                &Input::new(&hay[..end])
                    .range(start..)
                    .anchored(Anchored::Yes),
                &mut c2,
            );
            if c2.get_match().is_some_and(|x| x.end() == end) {
                caps = c2;
            }
        }
        let n = caps.group_len();
        let groups = (1..n)
            .map(|g| caps.get_group(g).map(|s| (s.start, s.end)))
            .collect();
        Some(PosixMatch { start, end, groups })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cand_at` starts where `find_at` starts, and ends no later.
    #[test]
    fn cand_at_is_find_at_without_the_longest_step() {
        let hays = ["", "a", "ab", "abcabc", "xaby", "aaa\nbbb", "ba ab", "zzz"];
        let pats: &[(&str, Dialect)] = &[
            ("a|ab", Dialect::Extended),
            ("ab|a", Dialect::Extended),
            ("a*", Dialect::Extended),
            ("(a|ab)(c|bcd)?", Dialect::Extended),
            ("b+$", Dialect::Extended),
            ("^a", Dialect::Basic),
            ("a\\{1,2\\}", Dialect::Basic),
            ("\\(a\\)\\{2\\}", Dialect::Basic),
            ("x", Dialect::Basic),
        ];
        for &(p, d) in pats {
            let r = PosixRegex::new(p.as_bytes(), &o(d)).unwrap();
            for h in hays {
                for at in 0..=h.len() {
                    let f = r.find_at(h.as_bytes(), at);
                    let c = r.cand_at(h.as_bytes(), at);
                    match (f, c) {
                        (None, None) => {}
                        (Some((fs, fe)), Some((cs, ce))) => {
                            assert_eq!(cs, fs, "{p} on {h:?} at {at}");
                            assert!(cs <= ce && ce <= fe, "{p} on {h:?} at {at}: {c:?} {f:?}");
                        }
                        _ => panic!("{p} on {h:?} at {at}: find {f:?}, cand {c:?}"),
                    }
                }
            }
        }
        // the first alternative's end, where the longest is later
        let r = PosixRegex::new(b"a|ab", &o(Dialect::Extended)).unwrap();
        assert_eq!(
            (r.cand_at(b"ab", 0), r.find_at(b"ab", 0)),
            (Some((0, 1)), Some((0, 2)))
        );
    }

    fn o(d: Dialect) -> PosixOptions {
        PosixOptions {
            dialect: d,
            utf8: true,
            ..Default::default()
        }
    }

    fn anchored(p: &str, d: Dialect, s: &str) -> bool {
        let r = PosixRegex::new(p.as_bytes(), &o(d)).unwrap();
        let full = r.full_match(s.as_bytes());
        assert_eq!(
            full,
            r.find_at(s.as_bytes(), 0) == Some((0, s.len())),
            "{p} on {s}"
        );
        full
    }

    #[test]
    fn emacs() {
        let e = Dialect::Emacs;
        assert!(anchored(".*\\.txt", e, "./a.txt"));
        assert!(anchored("\\./\\(a\\|b\\)", e, "./b"));
        assert!(anchored("\\./a+", e, "./aaa"));
        assert!(anchored("\\./a(b)", e, "./a(b)"), "( is literal in emacs");
        assert!(anchored("\\./a{2}", e, "./a{2}"), "no intervals in emacs");
        assert!(anchored("*a", e, "*a"), "a leading * is literal");
        assert!(anchored("[\\]", e, "\\"), "backslash literal in brackets");
        assert!(
            anchored("[[:x]", e, "[") || anchored("[[:x]", e, ":"),
            "no classes in emacs"
        );
        assert!(anchored("a^b", e, "a^b"));
        assert!(anchored("a$b", e, "a$b"));
    }

    #[test]
    fn basic_and_extended() {
        let b = Dialect::Basic;
        assert!(anchored("a\\{2\\}", b, "aa"));
        assert!(anchored("a+", b, "a+"));
        assert!(anchored("a\\+", b, "aaa"));
        assert!(anchored("\\(a\\|b\\)c", b, "bc"));
        assert!(anchored("a\\{,2\\}x", b, "aax"));
        let x = Dialect::Extended;
        assert!(anchored("(a|b){2}c", x, "abc"));
        assert!(anchored("a\\(", x, "a("));
        assert!(anchored("[[:digit:]]+", x, "123"));
        assert!(
            anchored("[a-c&&]", x, "&"),
            "set operators of the target are escaped"
        );
        assert!(anchored("a\\sb\\Sc", x, "a b-c"));
        assert!(anchored("[]a]", x, "]"));
        assert!(anchored("[^]a]", x, "b"));
        assert!(anchored("a**", x, "aaa"));
        assert!(anchored("a{2}*", x, "aaaa"));
        assert!(!anchored("a{2}*", x, "aaa"));
        assert!(anchored("a\\{2\\}*", b, "aaaa"));
    }

    #[test]
    fn leftmost_longest() {
        let x = PosixRegex::new(b"a|ab", &o(Dialect::Extended)).unwrap();
        assert_eq!(x.find_at(b"abcd", 0), Some((0, 2)));
        let x = PosixRegex::new(b"a*(ab)?", &o(Dialect::Extended)).unwrap();
        assert_eq!(x.find_at(b"aab", 0), Some((0, 3)));
        let m = x.captures_at(b"aab", 0).unwrap();
        assert_eq!((m.start, m.end, m.groups[0]), (0, 3, Some((1, 3))));
        let x = PosixRegex::new(b"x*", &o(Dialect::Basic)).unwrap();
        assert_eq!(
            x.find_at(b"abc", 1),
            Some((1, 1)),
            "an empty match where it starts"
        );
        let x = PosixRegex::new(b"^b", &o(Dialect::Basic)).unwrap();
        assert_eq!(
            x.find_at(b"ab", 1),
            None,
            "^ is the buffer's start, not `at`"
        );
    }

    #[test]
    fn sed_escapes_flags_and_bytes() {
        let s = PosixOptions {
            sed_escapes: true,
            ..o(Dialect::Basic)
        };
        let r = PosixRegex::new(b"a\\nb\\tc\\x41\\o102\\d067\\cA", &s).unwrap();
        assert!(r.is_match(b"a\nb\tcABC\x01"));
        let i = PosixOptions {
            icase: true,
            ..o(Dialect::Basic)
        };
        assert!(PosixRegex::new(b"ABC", &i).unwrap().is_match(b"xabcx"));
        let m = PosixOptions {
            multiline: true,
            ..o(Dialect::Basic)
        };
        assert!(PosixRegex::new(b"^b", &m).unwrap().is_match(b"a\nb"));
        assert!(
            !PosixRegex::new(b"^b", &o(Dialect::Basic))
                .unwrap()
                .is_match(b"a\nb")
        );
        assert!(
            PosixRegex::new(b"a.b", &o(Dialect::Basic))
                .unwrap()
                .is_match(b"a\nb"),
            "dot takes newline"
        );
        let r = PosixRegex::new(b"\xff+", &o(Dialect::Extended)).unwrap();
        assert_eq!(r.find_at(b"a\xff\xffb", 0), Some((1, 3)));
        let c = PosixOptions {
            utf8: false,
            ..o(Dialect::Basic)
        };
        assert!(
            !PosixRegex::new(b"^.$", &c)
                .unwrap()
                .is_match("é".as_bytes())
        );
        assert!(
            PosixRegex::new(b"^.$", &o(Dialect::Basic))
                .unwrap()
                .is_match("é".as_bytes())
        );
        assert_eq!(
            PosixRegex::new(b"\\(a\\)\\(b\\)", &o(Dialect::Basic))
                .unwrap()
                .groups(),
            2
        );
    }

    #[test]
    fn errors() {
        let e = |p: &[u8], d| PosixRegex::new(p, &o(d)).unwrap_err();
        // nothing after `[` / `[^`: "Invalid regular expression"; more: unmatched (glibc,
        // measured with find -regextype posix-basic/-extended and grep 3.11; api-0.95)
        for d in [Dialect::Basic, Dialect::Extended] {
            for p in ["[", "a[", "[^", "x\\|["] {
                if d == Dialect::Extended && p.contains('|') {
                    continue;
                }
                assert_eq!(e(p.as_bytes(), d), PosixRegexError::Invalid, "{p} {d:?}");
            }
            for p in ["[a", "[[:alpha:", "[[:alpha:]", "[[.", "[[=", "[^a"] {
                assert_eq!(e(p.as_bytes(), d), PosixRegexError::Bracket, "{p} {d:?}");
            }
        }
        assert_eq!(
            PosixRegexError::Invalid.to_string(),
            "Invalid regular expression"
        );
        assert_eq!(e(b"\\(", Dialect::Basic), PosixRegexError::OpenParen);
        assert_eq!(e(b"\\)", Dialect::Basic), PosixRegexError::CloseParen);
        assert_eq!(e(b"(", Dialect::Extended), PosixRegexError::OpenParen);
        assert_eq!(e(b"a\\{1", Dialect::Basic), PosixRegexError::OpenBrace);
        assert_eq!(
            e(b"a\\{x\\}", Dialect::Basic),
            PosixRegexError::BraceContent
        );
        assert_eq!(
            e(b"a\\{3,1\\}", Dialect::Basic),
            PosixRegexError::BraceContent
        );
        assert_eq!(
            e(b"\\(a\\)\\1", Dialect::Basic),
            PosixRegexError::BackReference
        );
        assert_eq!(
            e(b"a\\", Dialect::Basic),
            PosixRegexError::TrailingBackslash
        );
        assert_eq!(
            e(b"[[:nope:]]", Dialect::Extended),
            PosixRegexError::ClassName
        );
        assert_eq!(e(b"[z-a]", Dialect::Extended), PosixRegexError::RangeEnd);
        assert_eq!(e(b"\\{1\\}", Dialect::Basic), PosixRegexError::Preceding);
        assert_eq!(
            PosixRegexError::Bracket.to_string(),
            "Unmatched [, [^, [:, [., or [="
        );
        // ERE: a `)` alone is literal; `{1}` at the start is regcomp's error (sed -E '/{1}/p'
        // and find -regextype posix-extended -regex '{1}': "Invalid preceding regular
        // expression"; the assertion here used to say it compiled)
        assert!(PosixRegex::new(b")", &o(Dialect::Extended)).is_ok());
        assert_eq!(e(b"{1}", Dialect::Extended), PosixRegexError::Preceding);
    }

    fn dfa(p: &str, d: Dialect) -> PosixRegex {
        PosixRegex::new_dfa(p.as_bytes(), &o(d)).unwrap()
    }

    /// An ERE repetition with nothing to repeat (api-0.94), measured with GNU sed 4.9 / find
    /// 4.9 (regcomp: `new`) and GNU grep 3.11 (its dfa: `new_dfa`), grep review 2026-11-28.
    #[test]
    fn a_repetition_with_nothing_to_repeat() {
        let x = Dialect::Extended;
        let e = |p: &[u8], d| PosixRegex::new(p, &o(d)).unwrap_err();
        // regcomp: the error, at every start of an expression
        for p in [
            "*a", "+a", "?a", "{2}a", "{,2}a", "b|*a", "(*a)", "^*a", "a|+b", "{a",
        ] {
            assert_eq!(e(p.as_bytes(), x), PosixRegexError::Preceding, "{p}");
        }
        // dfa: dropped, one warning per operator, the rest of the pattern as it is
        for (p, w, hits, misses) in [
            (
                "*a",
                vec!["* at start of expression"],
                vec!["a", "*a", "ba"],
                vec!["b"],
            ),
            (
                "+a",
                vec!["+ at start of expression"],
                vec!["a", "+a"],
                vec!["b"],
            ),
            ("?a", vec!["? at start of expression"], vec!["a"], vec!["b"]),
            (
                "{2}a",
                vec!["{...} at start of expression"],
                vec!["a", "{2}a"],
                vec!["b"],
            ),
            (
                "{,2}a",
                vec!["{...} at start of expression"],
                vec!["a"],
                vec!["b"],
            ),
            (
                "b|*a",
                vec!["* at start of expression"],
                vec!["a", "b"],
                vec!["c"],
            ),
            (
                "(*a)",
                vec!["* at start of expression"],
                vec!["a"],
                vec!["b"],
            ),
            (
                // the `*` repeats the `^`: optional, so gone (grep -E '^*a' matched `*a`, `+a`)
                "^*a",
                vec!["* at start of expression"],
                vec!["a", "ba"],
                vec!["b"],
            ),
            (
                "**a",
                vec!["* at start of expression", "* at start of expression"],
                vec!["a"],
                vec!["b"],
            ),
        ] {
            let r = dfa(p, x);
            assert_eq!(
                r.warnings(),
                w.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                "{p}"
            );
            for h in hits {
                assert!(r.is_match(h.as_bytes()), "{p} on {h}");
            }
            for m in misses {
                assert!(!r.is_match(m.as_bytes()), "{p} on {m}");
            }
        }
        // regcomp: an interval that runs out is unmatched, whatever it holds; a closed one
        // with bad content is invalid content (sed -E 4.9)
        for p in [
            "a{1", "a{1,", "a{x", "a{1,x", "a{,2", "l{m", "l{,n", "l{1,2",
        ] {
            assert_eq!(e(p.as_bytes(), x), PosixRegexError::OpenBrace, "{p}");
        }
        for p in ["l{m,n", "l{m,"] {
            assert_eq!(e(p.as_bytes(), x), PosixRegexError::BraceContent, "{p}");
        }
        for p in ["l\\{m", "l\\{1,x"] {
            assert_eq!(
                e(p.as_bytes(), Dialect::Basic),
                PosixRegexError::OpenBrace,
                "{p}"
            );
        }
        for p in ["l\\{m,n", "l\\{m,"] {
            assert_eq!(
                e(p.as_bytes(), Dialect::Basic),
                PosixRegexError::BraceContent,
                "{p}"
            );
        }
        assert_eq!(e(b"a{1,x}", x), PosixRegexError::BraceContent);
        assert_eq!(e(b"a{2,1}", x), PosixRegexError::BraceContent);
        // dfa: a `{` that starts no valid interval is literal, at a start and after an atom
        for p in ["a{1,2", "a{x"] {
            assert!(dfa(p, x).is_match(p.as_bytes()), "{p} is literal for grep");
        }
        assert!(dfa("{a", x).is_match(b"{a") && !dfa("{a", x).is_match(b"a"));
        assert!(dfa("{a", x).warnings().is_empty());
        let r = dfa("a{1", x);
        assert!(
            r.is_match(b"a{1") && !r.is_match(b"a"),
            "grep -E 'a{{1' is literal"
        );
        // dfa: a BRE interval with nothing to repeat is literal text (grep '\{2\}a')
        let r = dfa("\\{2\\}a", Dialect::Basic);
        assert!(r.is_match(b"{2}a") && !r.is_match(b"aa"));
        // after an atom nothing changes: `a**` is (a*)*, and BRE's leading `*` stays literal
        assert!(dfa("a**", x).warnings().is_empty() && dfa("a**", x).is_match(b"b"));
        assert!(
            dfa("*a", Dialect::Basic).is_match(b"*a") && !dfa("*a", Dialect::Basic).is_match(b"a")
        );
        assert!(
            PosixRegex::new(b"*a", &o(Dialect::Basic))
                .unwrap()
                .warnings()
                .is_empty()
        );
    }

    /// A repeat after an anchor (api-0.95), measured with GNU grep 3.11 (dfa) and sed 4.9
    /// (regcomp) under LC_ALL=C on the lines `a`, `ba`, `b a`, `xa` (grep review 2026-11-28).
    /// grep: after an atom the repeat repeats the anchor (zero allowed: the anchor is gone;
    /// one or more: once); anchors alone at a start leave the start rules in force.
    #[test]
    fn a_repeated_anchor() {
        let lines = ["a", "ba", "b a", "xa"];
        let hits = |r: &PosixRegex| -> Vec<&str> {
            lines
                .iter()
                .copied()
                .filter(|l| r.is_match(l.as_bytes()))
                .collect()
        };
        let all = vec!["a", "ba", "b a", "xa"];
        let none: Vec<&str> = vec![];
        for (d, rows) in [
            (
                Dialect::Basic,
                vec![
                    ("b\\<*a", vec!["ba"], 0),
                    ("a\\>*$", all.clone(), 0),
                    ("x\\B*a", vec!["xa"], 0),
                    ("b\\<\\+a", none.clone(), 0),
                    ("b\\<\\{1\\}a", none.clone(), 0),
                    ("b\\<\\{2\\}a", none.clone(), 0),
                    ("b\\<\\?a", vec!["ba"], 0),
                    ("ba\\b*$", vec!["ba"], 0),
                    ("\\<*a", none.clone(), 0), // at the start: `*` is literal
                    ("\\<\\{,2\\}a", none.clone(), 0), // at the start: literal text
                    ("$*", all.clone(), 0),
                ],
            ),
            (
                Dialect::Extended,
                vec![
                    ("b\\<*a", vec!["ba"], 0),
                    ("a\\>*$", all.clone(), 0),
                    ("x\\B*a", vec!["xa"], 0),
                    ("b\\<+a", none.clone(), 0),
                    ("b\\<{1}a", none.clone(), 0),
                    ("b\\<{2}a", none.clone(), 0),
                    ("b\\<?a", vec!["ba"], 0),
                    ("ba\\b*$", vec!["ba"], 0),
                    ("\\<*a", all.clone(), 1), // at the start: dropped, warned
                    ("\\<{,2}a", all.clone(), 1),
                    ("\\b*a", all.clone(), 1),
                    ("^*a", all.clone(), 1),
                    ("$*", all.clone(), 1),
                ],
            ),
        ] {
            for (p, want, warns) in rows {
                let r = dfa(p, d);
                assert_eq!(hits(&r), want, "grep {d:?} {p}");
                assert_eq!(
                    r.warnings().len(),
                    warns,
                    "grep {d:?} {p}: {:?}",
                    r.warnings()
                );
            }
        }
        // regcomp (sed): BRE `*` after an anchor is literal, an interval there an error; ERE
        // every repeat after an anchor an error
        let e = |p: &[u8], d| PosixRegex::new(p, &o(d)).unwrap_err();
        let r = PosixRegex::new(b"b\\<*a", &o(Dialect::Basic)).unwrap();
        assert!(!r.is_match(b"ba"));
        assert_eq!(
            e(b"b\\<\\{1\\}a", Dialect::Basic),
            PosixRegexError::Preceding
        );
        for p in ["b\\<*a", "a\\>*$", "b\\<?a", "b\\<{1}a"] {
            assert_eq!(
                e(p.as_bytes(), Dialect::Extended),
                PosixRegexError::Preceding,
                "{p}"
            );
        }
    }
}
