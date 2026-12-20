//! `--exclude=PATTERN` / `-X FILE` (spec card §2): gnulib's exclusion matcher.
//!
//! Fresh code. uutils' `du` matches these patterns with the `glob` crate
//! (`vendor/uutils-coreutils/src/uu/du/src/du.rs:525-537`), which the card does not allow
//! as a dependency (du.md §11) and which does not do what GNU does: `glob`'s `*` never
//! crosses `/`, and upstream also tries the bare entry name, which GNU never does. The
//! rules here come from `lib/exclude.c` and `lib/fnmatch_loop.c` of coreutils 9.4 and are
//! checked against the reference container (`cargo xtask gnu-run du -- …`).
//!
//! What GNU does (`du.c:485` and `566`, `exclude.c:493-558`, `exclude.c:353-372`,
//! `exclude.c:445-478`):
//!
//! * A pattern is added with `EXCLUDE_WILDCARDS` and nothing else, so `fnmatch` runs with
//!   no flags: `*` and `?` match `/` and a leading `.` (fnmatch_loop.c:62-77), and `\`
//!   escapes the next character (fnmatch_loop.c:79-86).
//! * A pattern with no wildcard (`?`, `*`, `[`; `.`/`(`/`{` are ordinary, `\x` is an
//!   escape) is unescaped and stored as a literal (`exclude.c:139-166`, `190-196`,
//!   `549-560`).
//! * Neither kind is anchored: the candidates are the whole path and every suffix that
//!   starts after a `/` (`exclude.c:364-370` for globs, `exclude.c:404-433` for
//!   literals). So `--exclude=sub` hides `d/sub`, and `--exclude='*.log'` hides
//!   `d/sub/b.log` in one step because `*` crosses `/`.
//! * The last matching pattern decides; with only excludes that is "any pattern matches ⇒
//!   excluded" (`exclude.c:445-478`).

/// A compiled pattern: what `add_exclude` put in a segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// A pattern without wildcards, backslash escapes removed: compared literally.
    Literal(Vec<u8>),
    /// A wildcard pattern: `fnmatch` with no flags.
    Glob(Vec<u8>),
}

/// The pattern list of one run (`struct exclude`).
#[derive(Clone, Debug, Default)]
pub struct Exclude {
    pats: Vec<Pattern>,
}

impl Exclude {
    /// `add_exclude (exclude, pattern, EXCLUDE_WILDCARDS)` (`exclude.c:493`).
    pub fn add(&mut self, pattern: &[u8]) {
        self.pats.push(compile(pattern));
    }

    pub fn empty(&self) -> bool {
        self.pats.is_empty()
    }

    /// `excluded_file_name (exclude, file)` (`du.c:522`).
    pub fn excludes(&self, path: &[u8]) -> bool {
        self.pats.iter().any(|p| match p {
            // `file_name_matches`: the whole path and the text after each `/`, exactly.
            Pattern::Literal(lit) => candidates(path, false).contains(&lit.as_slice()),
            // `exclude_fnmatch`: the same, except that a `/` followed by another `/`
            // starts no candidate.
            Pattern::Glob(g) => candidates(path, true).iter().any(|c| fnmatch(g, c)),
        })
    }
}

/// The path itself, then every suffix that begins after a `/`. `skip_empty` is the
/// fnmatch loop's `p[1] != '/'` test (`exclude.c:367`); the literal branch has no such
/// test (`exclude.c:420-431`). At most one entry per path component.
fn candidates(path: &[u8], skip_empty: bool) -> Vec<&[u8]> {
    let mut out = vec![path];
    let mut i = 0usize;
    while let Some(off) = path[i..].iter().position(|&b| b == b'/') {
        i += off + 1;
        if skip_empty && path.get(i) == Some(&b'/') {
            continue;
        }
        out.push(&path[i..]);
    }
    out
}

/// `fnmatch_pattern_has_wildcards (pattern, EXCLUDE_WILDCARDS)` (`exclude.c:139-166`):
/// `?`, `*`, `[` are wildcards, `\` escapes the next character, nothing else is.
fn has_wildcards(p: &[u8]) -> bool {
    let mut i = 0;
    while i < p.len() {
        match p[i] {
            b'?' | b'*' | b'[' => return true,
            b'\\' => {
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// `add_exclude`'s two branches, including `unescape_pattern` for the literal one.
pub fn compile(p: &[u8]) -> Pattern {
    if has_wildcards(p) {
        Pattern::Glob(p.to_vec())
    } else {
        let mut out = Vec::with_capacity(p.len());
        let mut i = 0;
        while i < p.len() {
            if p[i] == b'\\' && i + 1 < p.len() {
                i += 1;
            }
            out.push(p[i]);
            i += 1;
        }
        Pattern::Literal(out)
    }
}

/// The character at `i` and its length: a whole UTF-8 sequence where the bytes form one
/// (glibc widens the string in a UTF-8 locale), otherwise the byte itself.
fn next_char(s: &[u8], i: usize) -> (u32, usize) {
    let len = utf8_len(s[i]);
    if len > 1
        && let Some(ch) = s
            .get(i..i + len)
            .and_then(|t| std::str::from_utf8(t).ok())
            .and_then(|t| t.chars().next())
    {
        return (ch as u32, len);
    }
    (u32::from(s[i]), 1)
}

fn utf8_len(b: u8) -> usize {
    match b {
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 1,
    }
}

/// `fnmatch (pattern, name, 0)`: `*` matches any run of characters including `/`, `?` one
/// character, `[...]` a set, `\` an escape. One backtrack point per `*`.
pub fn fnmatch(pat: &[u8], name: &[u8]) -> bool {
    let (mut p, mut i) = (0usize, 0usize);
    // after the last `*` in the pattern, and the name position to retry from
    let mut star: Option<usize> = None;
    let mut star_i = 0usize;
    loop {
        if pat.get(p) == Some(&b'*') {
            // consecutive stars are one star (fnmatch_loop.c:111)
            let mut q = p + 1;
            while pat.get(q) == Some(&b'*') {
                q += 1;
            }
            star = Some(q);
            star_i = i;
            p = q;
            continue;
        }
        if p >= pat.len() {
            // the pattern is exhausted; the name must be too, or a `*` must be able to
            // take what is left (fnmatch_loop.c's FSM_BACKRETRYFOREGROUP path)
            if i >= name.len() {
                return true;
            }
            match star {
                Some(sp) if star_i < name.len() => {
                    star_i += next_char(name, star_i).1;
                    i = star_i;
                    p = sp;
                    continue;
                }
                _ => return false,
            }
        }
        match element(pat, p, name, i) {
            Some((np, ni)) => {
                p = np;
                i = ni;
            }
            None => match star {
                Some(sp) if star_i < name.len() => {
                    star_i += next_char(name, star_i).1;
                    i = star_i;
                    p = sp;
                }
                _ => return false,
            },
        }
    }
}

/// The pattern element at `p` against the name at `i`: the positions after a match.
fn element(pat: &[u8], p: usize, name: &[u8], i: usize) -> Option<(usize, usize)> {
    match pat[p] {
        b'?' => {
            if i >= name.len() {
                return None;
            }
            Some((p + 1, i + next_char(name, i).1))
        }
        b'[' => bracket(pat, p, name, i),
        b'\\' => {
            let c = *pat.get(p + 1)?; // a trailing `\` loses (fnmatch_loop.c:83-84)
            if i >= name.len() || name[i] != c {
                return None;
            }
            Some((p + 2, i + 1))
        }
        c => {
            if i >= name.len() || name[i] != c {
                return None;
            }
            Some((p + 1, i + 1))
        }
    }
}

/// A `[...]` set at `pat[p]` against the name at `i`: the positions after a match. A set
/// without its `]` matches nothing (`fnmatch` reports `FNM_NOMATCH`; measured: GNU's
/// `du --exclude='[' d` excludes nothing).
fn bracket(pat: &[u8], p: usize, name: &[u8], i: usize) -> Option<(usize, usize)> {
    if i >= name.len() {
        return None;
    }
    let (ch, clen) = next_char(name, i);
    let mut q = p + 1;
    let mut neg = false;
    if matches!(pat.get(q), Some(b'!') | Some(b'^')) {
        neg = true;
        q += 1;
    }
    let mut hit = false;
    let mut first = true;
    while q < pat.len() {
        let c = pat[q];
        if c == b']' && !first {
            q += 1;
            return if hit != neg {
                Some((q, i + clen))
            } else {
                None
            };
        }
        first = false;
        // one element: a POSIX class, an escape, or a character; then maybe a range
        let (lo, mut q2) = if c == b'[' && pat.get(q + 1) == Some(&b':') {
            match posix_class(pat, q + 2) {
                Some((end, items)) => {
                    if items.iter().any(|&(a, b)| ch >= a && ch <= b) {
                        hit = true;
                    }
                    (None, end)
                }
                None => (Some(u32::from(c)), q + 1),
            }
        } else if c == b'\\' && q + 1 < pat.len() {
            (Some(u32::from(pat[q + 1])), q + 2)
        } else {
            let (v, n) = next_char(pat, q);
            (Some(v), q + n)
        };
        // a range `lo-hi`, unless the `-` is the last element
        let range = q2 < pat.len() && pat[q2] == b'-' && q2 + 1 < pat.len() && pat[q2 + 1] != b']';
        if range {
            let (hi, hq) = if pat[q2 + 1] == b'\\' && q2 + 2 < pat.len() {
                (u32::from(pat[q2 + 2]), q2 + 2)
            } else {
                let (v, n) = next_char(pat, q2 + 1);
                (v, q2 + n)
            };
            if let Some(lo) = lo
                && lo <= hi
                && ch >= lo
                && ch <= hi
            {
                hit = true;
            }
            q2 = hq + 1;
        } else if let Some(lo) = lo
            && lo == ch
        {
            hit = true;
        }
        q = q2;
    }
    None
}

/// A `[:name:]` class: its ranges and the index just past `:]`.
fn posix_class(pat: &[u8], at: usize) -> Option<(usize, &'static [(u32, u32)])> {
    let end = pat[at..].iter().position(|&c| c == b']')? + at;
    if end == at || pat[end - 1] != b':' {
        return None;
    }
    let name = &pat[at..end - 1];
    let ranges: &'static [(u32, u32)] = match name {
        b"alnum" => ALNUM,
        b"alpha" => ALPHA,
        b"blank" => BLANK,
        b"cntrl" => CNTRL,
        b"digit" => DIGIT,
        b"graph" => GRAPH,
        b"lower" => LOWER,
        b"print" => PRINT,
        b"punct" => PUNCT,
        b"space" => SPACE,
        b"upper" => UPPER,
        b"xdigit" => XDIGIT,
        _ => return None,
    };
    Some((end + 1, ranges))
}

const DIGIT: &[(u32, u32)] = &[(b'0' as u32, b'9' as u32)];
const ALPHA: &[(u32, u32)] = &[(b'A' as u32, b'Z' as u32), (b'a' as u32, b'z' as u32)];
const UPPER: &[(u32, u32)] = &[(b'A' as u32, b'Z' as u32)];
const LOWER: &[(u32, u32)] = &[(b'a' as u32, b'z' as u32)];
const ALNUM: &[(u32, u32)] = &[
    (b'0' as u32, b'9' as u32),
    (b'A' as u32, b'Z' as u32),
    (b'a' as u32, b'z' as u32),
];
const BLANK: &[(u32, u32)] = &[(b' ' as u32, b' ' as u32), (b'\t' as u32, b'\t' as u32)];
const CNTRL: &[(u32, u32)] = &[(0, 0x1f), (0x7f, 0x7f)];
const GRAPH: &[(u32, u32)] = &[(b'!' as u32, b'~' as u32)];
const PRINT: &[(u32, u32)] = &[(b' ' as u32, b'~' as u32)];
const PUNCT: &[(u32, u32)] = &[
    (b'!' as u32, b'/' as u32),
    (b':' as u32, b'@' as u32),
    (b'[' as u32, b'`' as u32),
    (b'{' as u32, b'~' as u32),
];
const SPACE: &[(u32, u32)] = &[(b'\t' as u32, b'\r' as u32), (b' ' as u32, b' ' as u32)];
const XDIGIT: &[(u32, u32)] = &[
    (b'0' as u32, b'9' as u32),
    (b'A' as u32, b'F' as u32),
    (b'a' as u32, b'f' as u32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn ex(pats: &[&str]) -> Exclude {
        let mut e = Exclude::default();
        for p in pats {
            e.add(p.as_bytes());
        }
        e
    }

    #[test]
    fn wildcards_cross_a_slash() {
        // measured: `du --exclude='*.log' d` hides `d/x.log` and `d/sub/y.log`;
        // `--exclude='*/*'` hides everything below the operand; `--exclude='d/*' d` leaves
        // the operand with nothing in it
        let e = ex(&["*.log"]);
        assert!(e.excludes(b"d/x.log"));
        assert!(e.excludes(b"d/sub/y.log"));
        assert!(!e.excludes(b"d"));
        assert!(!e.excludes(b"d/log"));
        let e = ex(&["*/*"]);
        assert!(e.excludes(b"d/sub"));
        assert!(!e.excludes(b"d"));
    }

    #[test]
    fn a_pattern_is_not_anchored() {
        // measured: `du --exclude=sub d` hides `d/sub` and `d/x/sub` alike — the candidate
        // list is the whole path and every suffix after a `/` (`exclude.c:404-433`).
        let e = ex(&["sub"]);
        assert!(e.excludes(b"d/sub"));
        assert!(e.excludes(b"a/b/sub"));
        assert!(e.excludes(b"sub"));
        assert!(e.excludes(b"d/x/sub"));
        assert!(!e.excludes(b"d/subdir"));
        let e = ex(&["sub/x"]);
        assert!(e.excludes(b"d/sub/x"));
        assert!(!e.excludes(b"d/x"));
    }

    #[test]
    fn literal_and_glob_patterns() {
        // `a\*b` has no wildcard once unescaped: it is the literal `a*b` (exclude.c:559)
        let e = ex(&["a\\*b"]);
        assert_eq!(e.pats[0], Pattern::Literal(b"a*b".to_vec()));
        assert!(e.excludes(b"d/a*b"));
        assert!(!e.excludes(b"d/axb"));
        // `[` is a wildcard, and an unterminated set matches nothing
        let e = ex(&["["]);
        assert_eq!(e.pats[0], Pattern::Glob(b"[".to_vec()));
        assert!(!e.excludes(b"d/x"));
        assert!(!e.excludes(b"d/["));
        // an empty pattern excludes nothing (measured)
        let e = ex(&[""]);
        assert!(!e.excludes(b"d"));
        assert!(!e.excludes(b"d/x"));
    }

    #[test]
    fn fnmatch_basics() {
        assert!(fnmatch(b"a?c", b"abc"));
        assert!(fnmatch(b"a?c", b"a/c"));
        assert!(!fnmatch(b"a?c", b"ac"));
        assert!(fnmatch(b"*", b"a/b"));
        assert!(fnmatch(b"a*", b"a"));
        assert!(fnmatch(b"[abc]", b"b"));
        assert!(fnmatch(b"[!abc]", b"d"));
        assert!(!fnmatch(b"[!abc]", b"a"));
        assert!(fnmatch(b"[^abc]", b"d"));
        assert!(fnmatch(b"[a-c]", b"b"));
        assert!(fnmatch(b"[]x]", b"]"));
        assert!(fnmatch(b"[a-]", b"-"));
        assert!(fnmatch(b"a\\*b", b"a*b"));
        assert!(!fnmatch(b"a\\*b", b"axb"));
        assert!(fnmatch(b"[[:digit:]]", b"7"));
        assert!(!fnmatch(b"[[:digit:]]", b"a"));
        assert!(fnmatch(b"[[:alpha:][:digit:]]", &b"_x"[1..]));
        assert!(!fnmatch(b"?", b"/x"));
        assert!(fnmatch(b"?x", "éx".as_bytes()));
        assert!(!fnmatch("??".as_bytes(), "é".as_bytes()));
        assert!(fnmatch(b"*.log", b"d/sub/x.log"));
        assert!(!fnmatch(b"a", b"ab"));
        assert!(!fnmatch(b"", b"a"));
        assert!(fnmatch(b"", b""));
        // a trailing backslash loses (fnmatch_loop.c:83)
        assert!(!fnmatch(b"a\\", b"a\\"));
        assert!(fnmatch(b"a\\\\", b"a\\"));
    }

    #[test]
    fn several_patterns_any_match() {
        let e = ex(&["*.log", "sub"]);
        assert!(e.excludes(b"d/sub"));
        assert!(e.excludes(b"d/a.log"));
        assert!(!e.excludes(b"d/a.txt"));
    }

    #[test]
    fn doubled_slashes_start_a_candidate_only_once() {
        // exclude.c:367 skips a `/` whose next byte is `/`; the literal branch does not
        assert_eq!(candidates(b"a//b", true), vec![&b"a//b"[..], &b"b"[..]]);
        assert_eq!(
            candidates(b"a//b", false),
            vec![&b"a//b"[..], &b"/b"[..], &b"b"[..]]
        );
        assert_eq!(candidates(b"d", true), vec![&b"d"[..]]);
        assert_eq!(candidates(b"d/", true), vec![&b"d/"[..], b""]);
    }
}
