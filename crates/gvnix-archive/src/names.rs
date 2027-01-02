//! Names: how they are shown, what is cut off them, and the patterns they are compared with
//! (`names.c`, `paxnames.c`, gnulib's `exclude.c` and `fnmatch.c`).

use gvnix_applet_api::gnu::quotearg::{QuotingStyle, quotearg};
use gvnix_applet_api::locale::Codeset;
use std::collections::BTreeSet;

/// A name in a listing: control characters and backslashes are escaped.
pub fn shown(name: &[u8]) -> Vec<u8> {
    quotearg(name, QuotingStyle::Escape, b"", Codeset::current())
}

fn string(b: Vec<u8>) -> String {
    String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()) // lint: allow(lossy) escaped, display only
}

/// A name at the start of a message: a colon is escaped, too.
pub fn colon(name: &[u8]) -> String {
    string(quotearg(
        name,
        QuotingStyle::Escape,
        b":",
        Codeset::current(),
    ))
}

/// The name of an owner or group in a listing. GNU tar prints it raw, so that an archive can send
/// control characters to the terminal; here they are escaped as in names of files. A name without
/// any stays as it is, with its backslash, too (`DOMAIN\user`).
pub fn owner(name: &[u8]) -> String {
    let safe = shown(name);
    let backslashes = name.iter().filter(|b| **b == b'\\').count();
    string(if safe.len() == name.len() + backslashes {
        name.to_vec()
    } else {
        safe
    })
}

/// A name in quotes.
pub fn quoted(name: &[u8]) -> String {
    string(quotearg(
        name,
        QuotingStyle::Locale,
        b"",
        Codeset::current(),
    ))
}

/// `a/b//` is `a/b`; `/` stays.
pub fn no_slashes(name: &[u8]) -> &[u8] {
    let mut n = name.len();
    while n > 1 && name[n - 1] == b'/' {
        n -= 1;
    }
    &name[..n]
}

/// The parts of a name. `.` is none.
pub fn parts(name: &[u8]) -> Vec<&[u8]> {
    name.split(|b| *b == b'/')
        .filter(|p| !p.is_empty() && *p != b".")
        .collect()
}

/// Whether one of the parts is `..`.
pub fn has_dotdot(name: &[u8]) -> bool {
    name.split(|b| *b == b'/').any(|p| p == b"..")
}

/// How much of `name` leads out of the folder: everything up to its last `..`, and slashes.
pub fn unsafe_prefix(name: &[u8]) -> usize {
    let mut cut = 0;
    let mut at = 0;
    for part in name.split(|b| *b == b'/') {
        let end = at + part.len();
        if part == b".." {
            cut = end;
        }
        at = end + 1;
    }
    while name.get(cut) == Some(&b'/') {
        cut += 1;
    }
    cut
}

/// The prefixes that were cut off, each told once.
#[derive(Debug, Default)]
pub struct Cuts {
    told: [BTreeSet<Vec<u8>>; 2],
}

impl Cuts {
    /// How many different prefixes are remembered as told.
    const LIMIT: usize = 1000;

    /// The rest of `name` after [`unsafe_prefix`], or `.`; and what there is to say.
    pub fn safe<'n>(&mut self, name: &'n [u8], link: bool) -> (&'n [u8], Option<String>) {
        let cut = unsafe_prefix(name);
        let mut say = None;
        if cut > 0 {
            let told = &mut self.told[usize::from(link)];
            if told.len() < Self::LIMIT && told.insert(name[..cut].to_vec()) {
                let what = if link {
                    "hard link targets"
                } else {
                    "member names"
                };
                // GNU prints the prefix as it is; a control character in it is escaped here
                say = Some(format!(
                    "Removing leading `{}' from {what}",
                    string(shown(&name[..cut]))
                ));
            }
        } else if name.is_empty() {
            say = Some(
                if link {
                    "Substituting `.' for empty hard link target"
                } else {
                    "Substituting `.' for empty member name"
                }
                .into(),
            );
        }
        let rest = &name[cut..];
        (if rest.is_empty() { b"." } else { rest }, say)
    }
}

/// `--strip-components`: `name` without its first `n` parts; empty when it has no more.
pub fn strip(name: &[u8], n: usize) -> &[u8] {
    if n == 0 {
        return name;
    }
    let mut left = n;
    let mut i = name.iter().take_while(|b| **b == b'/').count();
    while i < name.len() {
        if name[i] == b'/' {
            while name.get(i) == Some(&b'/') {
                i += 1;
            }
            left -= 1;
            if left == 0 {
                return &name[i..];
            }
        } else {
            i += 1;
        }
    }
    &[]
}

/// A name from the command line or a list, with its escapes resolved (`unquote_string`).
pub fn unquote(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] != b'\\' || i + 1 == s.len() {
            out.push(s[i]);
            i += 1;
            continue;
        }
        i += 2;
        let c = match s[i - 1] {
            b'\\' => b'\\',
            b'a' => 7,
            b'b' => 8,
            b'f' => 12,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'v' => 11,
            b'?' => 0x7f,
            d @ b'0'..=b'7' => {
                let mut v = u32::from(d - b'0');
                for _ in 0..2 {
                    match s.get(i) {
                        Some(d @ b'0'..=b'7') => {
                            v = v * 8 + u32::from(d - b'0');
                            i += 1;
                        }
                        _ => break,
                    }
                }
                v as u8
            }
            other => {
                out.push(b'\\');
                other
            }
        };
        out.push(c);
    }
    out
}

/// How a pattern is compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub wildcards: bool,
    /// From the start of the name, not after any of its slashes.
    pub anchored: bool,
    pub ignore_case: bool,
    /// `*`, `?` and `[` match a slash.
    pub match_slash: bool,
    /// What is below a matching folder matches.
    pub below: bool,
}

/// A name or a pattern, and how it is compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub text: Vec<u8>,
    pub rule: Rule,
}

impl Pattern {
    pub fn matches(&self, name: &[u8]) -> bool {
        if self.one(name) {
            return true;
        }
        !self.rule.anchored
            && memchr::memchr_iter(b'/', name)
                .any(|i| name.get(i + 1).is_some_and(|b| *b != b'/') && self.one(&name[i + 1..]))
    }

    fn one(&self, name: &[u8]) -> bool {
        if self.rule.wildcards {
            return glob(&self.text, name, self.rule);
        }
        let (p, n) = (self.text.len(), name.len());
        let same = |a: &[u8], b: &[u8]| {
            if self.rule.ignore_case {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            }
        };
        n >= p && same(&self.text, &name[..p]) && (n == p || (self.rule.below && name[p] == b'/'))
    }
}

/// Whether `p` has characters with a meaning. One after a backslash has none.
pub fn has_wildcards(p: &[u8]) -> bool {
    let mut it = p.iter();
    while let Some(b) = it.next() {
        match b {
            b'\\' => drop(it.next()),
            b'*' | b'?' | b'[' => return true,
            _ => {}
        }
    }
    false
}

/// The name of a member as `--show-transformed-names` prints it and as it is unpacked.
pub fn transformed(
    name: &[u8],
    absolute: bool,
    n: usize,
    cuts: &mut Cuts,
) -> (Vec<u8>, Option<String>) {
    let plain = no_slashes(name);
    let (rest, say) = if absolute {
        (plain, None)
    } else {
        cuts.safe(plain, false)
    };
    let mut v = strip(rest, n).to_vec();
    if plain.len() < name.len() {
        v.push(b'/');
    }
    (v, say)
}

/// The first character of `b` and its length: a byte alone when it is no UTF-8.
fn char_at(b: &[u8]) -> (u32, usize) {
    let n = match b[0] {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 1,
    };
    match b
        .get(..n)
        .and_then(|c| std::str::from_utf8(c).ok())
        .and_then(|s| s.chars().next())
    {
        Some(c) if Codeset::current().is_utf8() || n == 1 => (c as u32, n),
        // not a character: no range of them has it
        _ => (0x0011_0000 + u32::from(b[0]), 1),
    }
}

fn fold(c: u32, ignore_case: bool) -> u32 {
    match char::from_u32(c) {
        Some(c) if ignore_case => c.to_lowercase().next().unwrap_or(c) as u32,
        _ => c,
    }
}

/// `fnmatch`. Of several stars only the last one is tried again, so this takes no more than
/// the product of the lengths.
fn glob(p: &[u8], n: &[u8], r: Rule) -> bool {
    let (mut i, mut j) = (0, 0);
    let mut back: Option<(usize, usize)> = None;
    loop {
        let step = if i == p.len() {
            if j == n.len() || (r.below && n[j] == b'/') {
                return true;
            }
            None
        } else if p[i] == b'*' {
            back = Some((i + 1, j));
            i += 1;
            continue;
        } else if j == n.len() {
            None
        } else {
            let (c, clen) = char_at(&n[j..]);
            match p[i] {
                b'?' => (c != u32::from(b'/') || r.match_slash).then_some((1, clen)),
                b'[' => match bracket(&p[i..], c, r) {
                    Some((hit, len)) => hit.then_some((len, clen)),
                    None => (n[j] == b'[').then_some((1, 1)),
                },
                b'\\' if i + 1 < p.len() => {
                    let (q, qlen) = char_at(&p[i + 1..]);
                    (fold(q, r.ignore_case) == fold(c, r.ignore_case)).then_some((1 + qlen, clen))
                }
                _ => {
                    let (q, qlen) = char_at(&p[i..]);
                    (fold(q, r.ignore_case) == fold(c, r.ignore_case)).then_some((qlen, clen))
                }
            }
        };
        match (step, &mut back) {
            (Some((a, b)), _) => {
                i += a;
                j += b;
            }
            (None, Some((pi, nj))) if *nj < n.len() && (r.match_slash || n[*nj] != b'/') => {
                *nj += char_at(&n[*nj..]).1;
                (i, j) = (*pi, *nj);
            }
            _ => return false,
        }
    }
}

/// `[…]` at the start of `p`: whether `c` is in it, and its length. `None`: it has no end.
fn bracket(p: &[u8], c: u32, r: Rule) -> Option<(bool, usize)> {
    let mut i = 1;
    let not = matches!(p.get(i), Some(b'!' | b'^'));
    i += usize::from(not);
    let first = i;
    let want = fold(c, r.ignore_case);
    let mut hit = false;
    loop {
        let b = *p.get(i)?;
        if b == b']' && i > first {
            i += 1;
            break;
        }
        if b == b'[' && p.get(i + 1) == Some(&b':') {
            let end = i + 2 + memchr::memmem::find(&p[i + 2..], b":]")?;
            hit |= class(&p[i + 2..end], c, r.ignore_case);
            i = end + 2;
            continue;
        }
        let one = |i: &mut usize| -> Option<u32> {
            if p.get(*i) == Some(&b'\\') {
                *i += 1;
            }
            let (q, n) = char_at(p.get(*i..).filter(|r| !r.is_empty())?);
            *i += n;
            Some(fold(q, r.ignore_case))
        };
        let low = one(&mut i)?;
        let mut high = low;
        if p.get(i) == Some(&b'-') && p.get(i + 1).is_some_and(|b| *b != b']') {
            i += 1;
            high = one(&mut i)?;
        }
        hit |= (low..=high).contains(&want);
    }
    let slash = c == u32::from(b'/') && !r.match_slash;
    Some((hit != not && !slash, i))
}

fn class(name: &[u8], c: u32, ignore_case: bool) -> bool {
    let Some(c) = char::from_u32(c) else {
        return false;
    };
    match name {
        b"alpha" => c.is_alphabetic(),
        b"digit" => c.is_ascii_digit(),
        b"alnum" => c.is_alphabetic() || c.is_ascii_digit(),
        b"upper" => c.is_uppercase() || (ignore_case && c.is_lowercase()),
        b"lower" => c.is_lowercase() || (ignore_case && c.is_uppercase()),
        b"space" => c.is_whitespace(),
        b"blank" => c == ' ' || c == '\t',
        b"punct" => c.is_ascii_punctuation(),
        b"cntrl" => c.is_control(),
        b"print" => !c.is_control(),
        b"graph" => !c.is_control() && !c.is_whitespace(),
        b"xdigit" => c.is_ascii_hexdigit(),
        _ => false,
    }
}

/// What `--exclude-vcs` leaves out.
pub const VCS: [&str; 21] = [
    "CVS",
    ".cvsignore",
    "RCS",
    "SCCS",
    ".svn",
    ".git",
    ".gitignore",
    ".gitattributes",
    ".gitmodules",
    ".arch-ids",
    "{arch}",
    "=RELEASE-ID",
    "=meta-update",
    "=update",
    ".bzr",
    ".bzrignore",
    ".bzrtags",
    ".hg",
    ".hgignore",
    ".hgtags",
    "_darcs",
];

/// What `--exclude-backups` leaves out.
pub const BACKUPS: [&str; 3] = [".#*", "*~", "#*#"];

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: Rule = Rule {
        wildcards: true,
        anchored: false,
        ignore_case: false,
        match_slash: true,
        below: true,
    };

    fn is(p: &str, n: &str, rule: Rule) -> bool {
        Pattern {
            text: p.into(),
            rule,
        }
        .matches(n.as_bytes())
    }

    #[test]
    fn owners_in_a_listing() {
        for plain in ["alice", "a b", "DOMAIN\\alice", "a:b", "x$", ""] {
            assert_eq!(owner(plain.as_bytes()), plain);
        }
        assert_eq!(owner(b"\x1b[31mroot"), "\\033[31mroot");
        assert_eq!(owner(b"a\nb\\"), "a\\nb\\\\");
        assert_eq!(owner(b"\x9b2J"), "\\2332J");
    }

    #[test]
    fn what_leads_out_is_cut() {
        for (n, want) in [
            ("a/b", 0),
            ("/a", 1),
            ("//a", 2),
            ("../a", 3),
            ("a/../../b", 8),
            ("..", 2),
            ("a..b/..c", 0),
            ("", 0),
            ("./..//x", 6),
        ] {
            assert_eq!(unsafe_prefix(n.as_bytes()), want, "{n}");
        }
        let mut c = Cuts::default();
        assert_eq!(
            c.safe(b"/a", false),
            (
                &b"a"[..],
                Some("Removing leading `/' from member names".into())
            )
        );
        assert_eq!(c.safe(b"/b", false), (&b"b"[..], None));
        assert!(c.safe(b"/b", true).1.is_some());
        assert_eq!(c.safe(b"/", false), (&b"."[..], None));
        assert!(c.safe(b"", false).1.is_some());
    }

    #[test]
    fn parts_are_stripped() {
        for (n, k, want) in [
            ("a/b/c", 1, "b/c"),
            ("a/b/c", 2, "c"),
            ("a/b/c", 3, ""),
            ("a//b", 1, "b"),
            ("/a/b", 1, "b"),
            ("a", 0, "a"),
        ] {
            assert_eq!(strip(n.as_bytes(), k), want.as_bytes(), "{n} {k}");
        }
    }

    #[test]
    fn escapes() {
        assert_eq!(unquote(br"a\nb\\c\101\?\q\"), b"a\nb\\cA\x7f\\q\\");
        assert_eq!(colon(b"a:b\n"), "a\\:b\\n");
        assert_eq!(shown(b"a:b\xff"), b"a:b\\377");
    }

    #[test]
    fn patterns() {
        for (p, n, want) in [
            ("*.o", "d/x.o", true),
            ("*.o", "x.o/y", true),
            ("d*o", "d/x.o", true),
            ("d/", "d/x", false),
            ("x", "d/x", true),
            ("x", "d/xy", false),
            ("[a-c]?", "bz", true),
            ("[!a-c]?", "bz", false),
            ("[]a]", "]", true),
            ("[[:digit:]]*", "7x", true),
            ("[", "[", true),
            (r"\*", "*", true),
            (r"\*", "x", false),
            ("?", "é", true),
            ("*a*b*c", "xaxbxc", true),
            ("*a*b*c", "xaxbxd", false),
            ("", "x", false),
        ] {
            assert_eq!(is(p, n, RULE), want, "{p} {n}");
        }
        let anchored = Rule {
            anchored: true,
            ..RULE
        };
        assert!(!is("x", "d/x", anchored));
        let part = Rule {
            match_slash: false,
            below: false,
            anchored: true,
            ..RULE
        };
        assert!(!is("d*o", "d/x.o", part));
        assert!(is("d/*", "d/x.o", part));
        let plain = Rule {
            wildcards: false,
            ..RULE
        };
        assert!(!is("*.o", "x.o", plain));
        assert!(is(
            "AB",
            "x/ab/c",
            Rule {
                ignore_case: true,
                ..plain
            }
        ));
    }

    #[test]
    fn many_stars_take_no_time() {
        let p = "*a".repeat(50);
        let n = "a".repeat(20_000) + "b";
        assert!(!is(
            &p,
            &n,
            Rule {
                anchored: true,
                ..RULE
            }
        ));
    }
}
