//! `fnmatch (pattern, name, 0)` — the TERM/COLORTERM glob matcher of `dircolors.c:331`.
//!
//! Not a port of coreutils' `lib/fnmatch_loop.c`: an iterative backtracker written here,
//! of the same shape as `applets/du/src/exclude.rs`'s matcher, with the `fnmatch` semantics
//! GNU calls measured against the reference (spec card §11 forbids the `glob`/`fnmatch`
//! crates): no flags, so `*` and `?` match `/` and a leading `.`, `\` escapes the next
//! character, `[...]` is a POSIX bracket set, an unterminated `[` matches a literal `[`
//! and a `[:name:]` whose name is not a known class makes the whole bracket set match
//! nothing (glibc; both measured, review round 1).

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

/// A `[...]` set at `pat[p]` against the name at `i`: the positions after a match. An
/// unterminated set (no `]`) is a literal `[` (glibc's `fnmatch`: measured with
/// `TERM=[` against `dircolors` in the reference — the pattern `[` matches the TERM `[`,
/// and `x[` matches `x[`); a `[:name:]` whose name is not a known class makes the whole
/// set match nothing (`[[:foo:]]` matches no TERM, GNU included).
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
            // `[:name:]`: a known class or the whole set is invalid (glibc matches no
            // string against an unknown class name such as `[[:foo:]]`).
            let (end, items) = posix_class(pat, q + 2)?;
            if items.iter().any(|&(a, b)| ch >= a && ch <= b) {
                hit = true;
            }
            (None, end)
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
    // The pattern ran out without a `]`: glibc treats the `[` as itself.
    if name[i] == b'[' {
        return Some((p + 1, i + 1));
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

#[cfg(test)]
mod tests {
    use super::fnmatch;

    /// The patterns the built-in database and the upstream tests use, against the same
    /// reference the matcher in `applets/du` was checked against.
    #[test]
    fn builtin_and_upstream_patterns() {
        assert!(fnmatch(b"rxvt*", b"rxvt-256color"));
        assert!(fnmatch(b"screen*", b"screen"));
        assert!(fnmatch(b"tmux*", b"tmux-256color"));
        assert!(fnmatch(b"konsole*", b"konsole"));
        assert!(fnmatch(b"Eterm", b"Eterm"));
        assert!(!fnmatch(b"Eterm", b"eterm"), "case matters");
        assert!(fnmatch(b"*color*term*", b"colorterm"));
        assert!(!fnmatch(b"*color*term*", b"colortrue"), "term != true");
        assert!(fnmatch(b"?one", b"none"), "? matches one character");
        assert!(!fnmatch(b"?one", b"one"));
        assert!(fnmatch(b"con[0-9]*x[0-9]*", b"con0x0"));
        assert!(fnmatch(b"[!a]_negation", b"b_negation"));
        assert!(!fnmatch(b"[!a]_negation", b"a_negation"));
        assert!(fnmatch(b"[^a]_negation", b"b_negation"));
        assert!(
            fnmatch(b"?*", b"x"),
            "the database's default COLORTERM line"
        );
        assert!(
            !fnmatch(b"?*", b""),
            "an unset COLORTERM matches no pattern"
        );
        // An unterminated `[` is a literal `[` (glibc; review round 1, S3: `TERM=[`
        // against pattern `[`, and `TERM=x[` against `x[`, match in the reference).
        assert!(fnmatch(b"[", b"["));
        assert!(fnmatch(b"x[", b"x["));
        assert!(!fnmatch(b"[", b"anything"));
        assert!(!fnmatch(b"[ab", b"ab"), "the literal is only the `[`");
        // An unknown `[:name:]` class makes the whole bracket match nothing (glibc;
        // review round 1): `[[:foo:]]` matched `[]` here before.
        assert!(!fnmatch(b"[[:foo:]]", b"[]"));
        assert!(!fnmatch(b"[[:foo:]]", b"f"));
        // …while the known classes still work inside the same set.
        assert!(fnmatch(b"[[:alpha:]0-9]", b"a"));
        assert!(fnmatch(b"[[:alpha:]0-9]", b"7"));
        assert!(!fnmatch(b"[[:alpha:]0-9]", b"-"));
    }
}
