//! `--include` / `--exclude` / `--exclude-dir` (spec card §2): gnulib's exclusion matcher.
//!
//! Fresh code, and a second copy of the matcher `applets/du/src/exclude.rs` implements:
//! uutils matches these globs with the `glob` crate, whose `*` never crosses `/`, and the
//! spec card does not allow that dependency (§11 lists only aho-corasick). The rules are
//! `lib/exclude.c` and `lib/fnmatch_loop.c` of coreutils 9.4; CONTRACT_REQUEST.md asks
//! the core to own this matcher instead of every applet copying it.
//!
//! Where grep differs (`grep.c:845-851`, `exclude_options (command_line)`):
//!
//! * A file the walk found is tested against the entry's own component with an
//!   ANCHORED pattern list (`grep.c:1665`: `skipped_file (ent->fts_name, false, …)`),
//!   so `--include='sub/*'` matches nothing found under `sub` while `--include='*.txt'`
//!   matches `sub/x.txt` (measured).
//! * A command-line operand is tested unanchored: its name as given, and every suffix
//!   after a `/` (`exclude.c:328-372`).
//! * `--include` and `--exclude` share one list, the include groups tagged
//!   `EXCLUDE_INCLUDE`; the segments are stored newest first, so the last matching group
//!   decides, and a name that matches no group takes the opposite of the first option
//!   (`exclude.c:464-506`). Measured: `grep -r --exclude=x --include='*' t` lists `t/x`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Exclude,
    Include,
}

#[derive(Clone, Debug)]
pub struct Seg {
    pub kind: Kind,
    pub pats: Vec<Pattern>,
}

impl Seg {
    /// Whether a candidate of this segment matches one of its patterns.
    fn matches(&self, name: &[u8], command_line: bool) -> bool {
        self.pats.iter().any(|p| match p {
            Pattern::Literal(lit) => {
                if command_line {
                    candidates(name, false).contains(&lit.as_slice())
                } else {
                    lit.as_slice() == name
                }
            }
            Pattern::Glob(g) => {
                if command_line {
                    candidates(name, true).iter().any(|c| fnmatch(g, c))
                } else {
                    fnmatch(g, name)
                }
            }
        })
    }
}

/// The pattern list of one run (`struct exclude`): its groups in option order.
#[derive(Clone, Debug, Default)]
pub struct Exclude {
    segs: Vec<Seg>,
}

impl Exclude {
    /// `add_exclude`: consecutive options of the same kind are one segment
    /// (`exclude.c:509-530`).
    pub fn add(&mut self, pattern: &[u8], include: bool) {
        let kind = if include {
            Kind::Include
        } else {
            Kind::Exclude
        };
        self.add_kind(pattern, kind);
    }

    /// The same with the kind named: options are added in the order they were given, so
    /// that `excludes` can take the default from the first one (`exclude.c:494-500`).
    pub fn add_kind(&mut self, pattern: &[u8], kind: Kind) {
        let pat = compile(pattern);
        let n = self.segs.len();
        if 0 < n && self.segs[n - 1].kind == kind {
            self.segs[n - 1].pats.push(pat);
        } else {
            let mut s = Seg {
                kind,
                pats: Vec::new(),
            };
            s.pats.push(pat);
            self.segs.push(s);
        }
    }

    /// `excluded_file_name` (`exclude.c:464-506`): the segments are stored newest first,
    /// so the first one that matches in that scan is the last option that applies; with
    /// none matching, the default is the opposite of the last segment scanned, i.e. of
    /// the first option.
    pub fn excludes(&self, name: &[u8], command_line: bool) -> bool {
        let n = self.segs.len();
        if n == 0 {
            return false;
        }
        let mut i = n;
        while 0 < i {
            i -= 1;
            if self.segs[i].matches(name, command_line) {
                return self.segs[i].kind == Kind::Exclude;
            }
        }
        self.segs[0].kind == Kind::Include
    }
}

/// A compiled pattern: what `add_exclude` put in a segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// A pattern without wildcards, backslash escapes removed: compared literally.
    Literal(Vec<u8>),
    /// A wildcard pattern: `fnmatch` with no flags.
    Glob(Vec<u8>),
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

    /// The `--exclude` list: every pattern added as an exclude.
    fn ex(pats: &[&str]) -> Exclude {
        let mut e = Exclude::default();
        for p in pats {
            e.add(p.as_bytes(), false);
        }
        e
    }

    #[test]
    fn wildcards_cross_a_slash() {
        // measured: `grep -r --exclude='*.log' t` hides `t/x.log` and `t/sub/y.log`
        // alike, because the pattern is tested against the entry's component and `*`
        // crosses `/` (fnmatch with no flags, exclude.c:328-372)
        let e = ex(&["*.log"]);
        assert!(e.excludes(b"x.log", true));
        assert!(e.excludes(b"sub/y.log", true));
        assert!(!e.excludes(b"x", true));
        let e = ex(&["*/*"]);
        assert!(e.excludes(b"sub/y", true));
        assert!(!e.excludes(b"sub", true));
        // a tree entry is the component alone, so a `/` in the pattern matches nothing
        assert!(!e.excludes(b"y", false));
    }

    #[test]
    fn a_command_line_operand_is_not_anchored() {
        // measured: `grep -r --exclude=sub t` hides `t/sub` and `t/x/sub` alike — the
        // candidates are the name as given and every suffix after a `/` (exclude.c:328-372)
        let e = ex(&["sub"]);
        assert!(e.excludes(b"sub", true));
        assert!(e.excludes(b"x/sub", true));
        assert!(!e.excludes(b"xsub", true));
        // the literal branch is exact per candidate: no `/`, no candidates
        assert!(!e.excludes(b"subdir", true));
        let e = ex(&["sub/x"]);
        assert!(e.excludes(b"x/sub/x", true));
        assert!(!e.excludes(b"x", true));
    }

    #[test]
    fn a_tree_entry_is_tested_by_its_own_component() {
        // grep.c:1662-1668: `skipped_file (ent->fts_name, false, …)` — the walk tests the
        // entry's component alone: the literal must equal it, the glob fnmatches it
        let e = ex(&["sub"]);
        assert!(e.excludes(b"sub", false));
        assert!(!e.excludes(b"xsub", false));
        let e = ex(&["*.log"]);
        assert!(e.excludes(b"y.log", false));
        assert!(!e.excludes(b"y.txt", false));
    }

    #[test]
    fn include_and_exclude_share_one_list() {
        // grep.c:845-851: the options are one list, the include groups tagged
        // `EXCLUDE_INCLUDE`; the last matching group decides, and a name that matches no
        // group takes the opposite of the first one (exclude.c:464-506). Measured: `grep
        // -r --exclude=x --include='*' t` lists `t/x`.
        let mut e = Exclude::default();
        e.add(b"x", false);
        e.add(b"*", true);
        assert!(!e.excludes(b"x", true), "the later include group wins");
        assert!(!e.excludes(b"anything", true));
        let mut e = Exclude::default();
        e.add(b"*", true);
        e.add(b"x", false);
        assert!(e.excludes(b"x", true), "the later exclude group wins");
        assert!(
            !e.excludes(b"anything", true),
            "no match: the opposite of the first"
        );
        // a name that matches none takes the opposite of the first option
        let mut e = Exclude::default();
        e.add(b"nomatch", true);
        assert!(
            e.excludes(b"x", true),
            "first option include: the rest is excluded"
        );
        let mut e = Exclude::default();
        e.add(b"nomatch", false);
        assert!(
            !e.excludes(b"x", true),
            "first option exclude: the rest is kept"
        );
        // consecutive options of one kind are one segment
        let e = ex(&["a", "b"]);
        assert!(e.excludes(b"a", true));
        assert!(e.excludes(b"b", true));
        assert!(!e.excludes(b"c", true));
    }

    #[test]
    fn literal_and_glob_patterns() {
        // `a\*b` has no wildcard once unescaped: it is the literal `a*b` (exclude.c:559)
        assert_eq!(compile(b"a\\*b"), Pattern::Literal(b"a*b".to_vec()));
        let e = ex(&["a\\*b"]);
        assert!(e.excludes(b"d/a*b", true));
        assert!(!e.excludes(b"d/axb", true));
        // `[` is a wildcard, and an unterminated set matches nothing
        assert_eq!(compile(b"["), Pattern::Glob(b"[".to_vec()));
        let e = ex(&["["]);
        assert!(!e.excludes(b"d/x", true));
        assert!(!e.excludes(b"d/[", true));
        // an empty pattern excludes nothing (measured)
        let e = ex(&[""]);
        assert!(!e.excludes(b"d", true));
        assert!(!e.excludes(b"d/x", true));
        // a trailing backslash is kept: the unescape loop only drops a `\` that has a
        // byte after it
        assert_eq!(compile(b"a\\"), Pattern::Literal(b"a\\".to_vec()));
    }

    #[test]
    fn fnmatch_basics() {
        assert!(fnmatch(b"a?c", b"abc"));
        assert!(
            fnmatch(b"a?c", b"a/c"),
            "`?` matches one character, `/` included"
        );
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
        assert!(fnmatch(b"[[:alpha:][:digit:]]", b"x"));
        assert!(fnmatch(b"[[:upper:]]", b"A"));
        assert!(!fnmatch(b"[[:upper:]]", b"a"));
        assert!(fnmatch(b"[[:lower:]]", b"a"));
        assert!(fnmatch(b"[[:alnum:]]", b"5"));
        assert!(fnmatch(b"[[:blank:]]", b"\t"));
        assert!(fnmatch(b"[[:cntrl:]]", b"\x01"));
        assert!(fnmatch(b"[[:graph:]]", b"~"));
        assert!(!fnmatch(b"[[:graph:]]", b" "));
        assert!(fnmatch(b"[[:print:]]", b" "));
        assert!(fnmatch(b"[[:punct:]]", b"@"));
        assert!(fnmatch(b"[[:space:]]", b"\r"));
        assert!(fnmatch(b"[[:xdigit:]]", b"f"));
        assert!(
            !fnmatch(b"[[:nope:]]", b"a"),
            "an unknown class is a literal [[:nope:]]"
        );
        assert!(!fnmatch(b"?", b"/x"));
        assert!(
            fnmatch(b"?x", "éx".as_bytes()),
            "`?` is one character, not one byte"
        );
        assert!(!fnmatch("??".as_bytes(), "é".as_bytes()));
        assert!(fnmatch(b"*.log", b"d/sub/x.log"));
        assert!(!fnmatch(b"a", b"ab"));
        assert!(!fnmatch(b"", b"a"));
        assert!(fnmatch(b"", b""));
        // a trailing backslash loses (fnmatch_loop.c:83)
        assert!(!fnmatch(b"a\\", b"a\\"));
        assert!(fnmatch(b"a\\\\", b"a\\"));
        // a range whose `hi` is escaped, and a `-` that is the last element
        assert!(fnmatch(b"[a-\\z]", b"z"));
        assert!(fnmatch(b"[a-z-]", b"-"));
        assert!(!fnmatch(b"[z-a]", b"m"), "a reversed range matches nothing");
        // backtracking over several stars
        assert!(fnmatch(b"*a*a", b"xxayxa"));
        assert!(fnmatch(b"a**a", b"axxa"), "consecutive stars are one star");
        assert!(!fnmatch(b"*a*a", b"xxayxb"));
    }

    #[test]
    fn several_patterns_any_match() {
        let e = ex(&["*.log", "sub"]);
        assert!(e.excludes(b"sub", true));
        assert!(e.excludes(b"a.log", true));
        assert!(!e.excludes(b"a.txt", true));
    }

    #[test]
    fn doubled_slashes_start_a_candidate_only_once() {
        // exclude.c:367 skips a `/` whose next byte is `/`; the literal branch does not
        assert_eq!(
            candidates(b"a//b", true),
            vec![&b"a//b"[..], &b"b"[..]],
            "glob candidates: one entry per component"
        );
        assert_eq!(
            candidates(b"a//b", false),
            vec![&b"a//b"[..], &b"/b"[..], &b"b"[..]],
            "literal candidates: every suffix after a `/`"
        );
        assert_eq!(candidates(b"d", true), vec![&b"d"[..]]);
        assert_eq!(candidates(b"d/", true), vec![&b"d/"[..], b""]);
    }

    #[test]
    fn a_pattern_is_a_literal_when_it_escapes_its_wildcard() {
        // `?` escaped is no wildcard: the pattern is the literal `a?b`
        assert_eq!(compile(b"a\\?b"), Pattern::Literal(b"a?b".to_vec()));
        assert_eq!(compile(b"a["), Pattern::Glob(b"a[".to_vec()));
        assert_eq!(compile(b"ab"), Pattern::Literal(b"ab".to_vec()));
        assert_eq!(compile(b"a*b"), Pattern::Glob(b"a*b".to_vec()));
        assert_eq!(compile(b""), Pattern::Literal(Vec::new()));
    }
}
