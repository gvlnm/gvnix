//! The matcher of one run: the patterns as the reference would compile them, and the two
//! questions `run` asks them — does this line match, and which parts of it are the matches
//! (`-o`, spec card §7 pitfall 5 and §2's `-o` row).
//!
//! Every pattern kind goes through the core's `gnu::posix_regex` (api-0.43, spec card §1):
//! `-G` and `-E` compile the pattern as written, `-F` first escapes it into a BRE, which is
//! exactly `grep.c:2321-2379`'s `fgrep_to_grep_pattern` — down to the set of characters
//! it escapes (`$ * . [ \ ^`, the BRE metacharacters; `+ ? | ( ) { }` are literal there).
//!
//! `-w`/`-x` are the wrapped patterns of `dfasearch.c:301-320`, whose strings are copied
//! verbatim here. The leftmost-longest match of the wrapped pattern *is* the word/line
//! match, and the pattern's own match is one of its groups — which is what `-o` prints
//! (measured: `grep -ow a` on `a-b` prints `a`, and `grep -owE 'ab-|ab|a'` on `ab-x`
//! prints `ab`, the shorter body the reference's own word loop settles on).

use crate::args::{GrepArgs, Matcher};
use gvnix_applet_api::gnu::Dialect;
use gvnix_applet_api::gnu::PosixMatch;
use gvnix_applet_api::gnu::PosixOptions;
use gvnix_applet_api::gnu::PosixRegex;
use gvnix_applet_api::gnu::PosixRegexError;
use gvnix_applet_api::prelude::*;

#[derive(Clone, Debug)]
pub struct Pattern {
    pub bytes: Vec<u8>,
    /// `-f FILE`: the name the reference prefixes its message with (`-` for stdin).
    pub file: Option<OsString>,
    /// The 1-based line within that file.
    pub line: usize,
}

/// The dialect, and the case/locale rules: `icase` is `-i`, `utf8` the run's codeset —
/// which is what `.` over a multibyte character and the encoding-error rule of
/// `grep.c:1163-1170` follow from.
pub fn options(a: &GrepArgs) -> PosixOptions {
    let dialect = if a.matcher == Matcher::Extended {
        Dialect::Extended
    } else {
        Dialect::Basic
    };
    // `-F` is escaped into BRE (grep.c:2962-2967 sets the G matcher after
    // `fgrep_to_grep_pattern`), so only `-E` is ERE.
    PosixOptions {
        dialect,
        icase: a.ignore_case,
        multiline: false,
        utf8: a.utf8,
        sed_escapes: false,
    }
}

/// Whether the compiled patterns use ERE: the `-w`/`-x` wrap follows the dialect
/// (`dfasearch.c:303`: `int bk = !(syntax_bits & RE_NO_BK_PARENS)`).
pub fn extended(a: &GrepArgs) -> bool {
    options(a).dialect == Dialect::Extended
}

/// A fixed string as a BRE pattern (`fgrep_to_grep_pattern`, grep.c:2361-2371): a backslash
/// before each of `$ * . [ \ ^`. A multibyte character is copied as is; a byte that begins
/// no valid character is copied as one byte (the reference's `case -1`).
fn escape_fixed(p: &[u8], utf8: bool) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < p.len() {
        let b = p[i];
        if utf8 && b >= 0x80 {
            let n = seq_len(p, i);
            out.extend_from_slice(&p[i..i + n]);
            i += n;
            continue;
        }
        if b == b'$' || b == b'*' || b == b'.' || b == b'[' || b == b'\\' || b == b'^' {
            out.push(b'\\');
        }
        out.push(b);
        i += 1;
    }
    out
}

/// The length of the UTF-8 sequence starting at `i`; 1 when the bytes are not one.
fn seq_len(p: &[u8], i: usize) -> usize {
    let lead = p[i];
    let want = if lead & 0xE0 == 0xC0 {
        2
    } else if lead & 0xF0 == 0xE0 {
        3
    } else if lead & 0xF0 == 0xF0 {
        4
    } else {
        1
    };
    if i + want > p.len() {
        return 1;
    }
    let mut j = 1;
    while j < want {
        if p[i + j] & 0xC0 != 0x80 {
            return 1;
        }
        j += 1;
    }
    want
}

/// The pattern text the reference would compile for the pattern as such: what the plan
/// lowering's `translated()` and a plain `-o` span come from.
pub fn pattern_of(a: &GrepArgs, p: &[u8]) -> Vec<u8> {
    if a.matcher == Matcher::Fixed {
        return escape_fixed(p, a.utf8);
    }
    p.to_vec()
}

/// The pattern text the engine compiles for the *selection*, and which group of its match
/// is the pattern's own. The wrappers are `dfasearch.c:305-308` copied verbatim:
/// `line_beg_bk`/`line_end_bk`, `word_beg_bk`/`word_end_bk`, and their `_no_bk` twins for
/// ERE. `-x` wins over `-w` (that block picks one wrap, and `EGexecute:514-528` tests
/// `match_lines` before its word loop).
pub fn selection_of(a: &GrepArgs, p: &[u8]) -> (Vec<u8>, usize) {
    let body = pattern_of(a, p);
    let ere = extended(a);
    if a.line_match {
        let (pre, post): (&[u8], &[u8]) = if ere {
            (b"^(", b")$")
        } else {
            (b"^\\(", b"\\)$")
        };
        let mut v = Vec::new();
        v.extend_from_slice(pre);
        v.extend(body);
        v.extend_from_slice(post);
        return (v, 1);
    }
    if a.word {
        // dfasearch.c:305-308: WORD_REGEXP and WORD_REGEXP_NOBK.
        let (pre, post): (&[u8], &[u8]) = if ere {
            (b"(^|[^[:alnum:]_])(", b")([^[:alnum:]_]|$)")
        } else {
            (b"\\(^\\|[^[:alnum:]_]\\)\\(", b"\\)\\([^[:alnum:]_]\\|$\\)")
        };
        let mut v = Vec::new();
        v.extend_from_slice(pre);
        v.extend(body);
        v.extend_from_slice(post);
        // groups: 1 the leading boundary, 2 the pattern's own match, 3 the trailing one.
        return (v, 2);
    }
    (body, 0)
}

/// A run's compiled patterns. `err` holds every pattern the reference would refuse to
/// compile, in the order it reports them: `dfasearch.c:264-266` reports each failing
/// pattern and 279-280 `exit (EXIT_TROUBLE)`s after the loop, so one bad pattern does
/// not hide the next. With `-w`/`-x` the patterns are compiled *bare* first (that same
/// loop) and only then wrapped (`dfasearch.c:301-322`) — see [`Engine::build`].
///
/// `warnings` holds the reference's dfa warnings (`* at start of expression`), in the
/// order `dfaparse` produces them (`dfasearch.c:329`, after every pattern has compiled:
/// a refused pattern ends the run there, `dfasearch.c:279-280`, so no warning is
/// printed). `grep: warning: <text>` is `run()`'s to print.
#[derive(Clone, Debug)]
pub struct Engine {
    /// The dfa warnings of this pattern set, empty when any pattern was refused.
    pub warnings: Vec<String>,
    pub sel: Vec<PosixRegex>,
    /// The same patterns with sed's `M` (`^`/`$` at every line boundary, `.` stops at a
    /// newline), for the buffer search of [`Scan`]. Empty when that search must not be
    /// used — see [`Engine::buffer_scan`]. Shared so a buffer can start a search without
    /// building anything.
    pub cand: std::sync::Arc<[PosixRegex]>,
    /// Whether `cand` holds one regex per entry of `sel`, so a buffer search over `cand`
    /// can stand in for "no line here can match".
    pub buffer_scan: bool,
    /// The strings the patterns amount to, when the buffer search may look for their
    /// occurrences instead of running the matcher: no `-i`, no `-w`/`-x` wrapper, and every
    /// pattern a `|` of plain strings or a `-F` operand. Only ever set with `buffer_scan`.
    /// See [`literal_set`]; a single plain string is a set of one, as [`literal_pattern`]
    /// used to be.
    pub lits: Option<std::sync::Arc<LitSet>>,
    /// Which group of a selection match the pattern itself made: 0 is the whole match.
    pub group: usize,
    /// The patterns as such, unwrapped: `dc->patterns[]` (`dfasearch.c:331-339` compiles
    /// the *unwrapped* `buf` for the Regex path while the DFA gets the wrapped one). Only
    /// filled for a `-w` run, which is the only one whose word test can need them — see
    /// [`Engine::word_selects`].
    bare: Vec<PosixRegex>,
    /// `-w` in a UTF-8 codeset, without `-x` (which wins over it in the wrapper choice):
    /// the case where an invalid byte is a word boundary for GNU and cannot be one for the
    /// wrapped pattern (REVIEW.md finding 9). [`Engine::matches`] and [`Engine::parts`]
    /// answer those lines with the reference's own word test instead.
    word_utf8: bool,
    pub err: Vec<String>,
}

/// Whether a pattern text uses GNU's `\`` or `\'`, which anchor to the *buffer*: over a
/// buffer they mean its two ends, while the per-line judge sees each line as a buffer of
/// its own. Such a pattern keeps the per-line path. A backslash before either is what
/// makes them anchors, so `\\\`` (an escaped backslash, then a backtick) is not one.
fn buffer_anchor(p: &[u8]) -> bool {
    let mut i = 0;
    while i < p.len() {
        if p[i] != b'\\' {
            i += 1;
            continue;
        }
        match p.get(i + 1) {
            Some(b'`') | Some(b'\'') => return true,
            Some(_) => i += 2,
            None => return false,
        }
    }
    false
}

/// The plain strings a run's patterns amount to, for a buffer search that looks for
/// occurrences instead of running the matcher. The reference does the same when a pattern's
/// matches are keywords: `EGexecute` asks its KWset before the DFA (`kwsexec`,
/// dfasearch.c:386-391; kwsearch.c's `bnode_vector` is a first-byte test like the one
/// below). What makes that sound here is that these strings *are* the patterns — see
/// [`literal_set`] — so an occurrence of one is a match of the pattern, at the place it is
/// found and of the length found. A single string is a set of one: that was `find_lit`.
#[derive(Clone, Debug)]
pub struct LitSet {
    /// One entry per distinct first byte, its strings shortest first: the match reported at
    /// a position is the shortest one starting there, as [`Scan::best`] prefers the shorter
    /// of two patterns that start at the same place.
    by_first: Vec<(u8, Vec<Box<[u8]>>)>,
    /// Those first bytes, ascending, for the scan that finds the leftmost of them.
    firsts: Vec<u8>,
    /// `firsts` as a lookup, for a set wider than `memchr3` reaches.
    table: [bool; 256],
    /// One of the strings is empty — `grep ''`, `a|`: it matches at every position.
    empty: bool,
}

impl LitSet {
    fn new(strings: Vec<Box<[u8]>>) -> Option<LitSet> {
        if strings.is_empty() {
            return None;
        }
        let empty = strings.iter().any(|s| s.is_empty());
        let mut by_first: Vec<(u8, Vec<Box<[u8]>>)> = Vec::new();
        for s in strings {
            if s.is_empty() {
                continue;
            }
            match by_first.iter_mut().find(|(b, _)| *b == s[0]) {
                Some((_, v)) => v.push(s),
                None => by_first.push((s[0], vec![s])),
            }
        }
        for (_, v) in by_first.iter_mut() {
            v.sort_by_key(|s| s.len());
        }
        by_first.sort_by_key(|(b, _)| *b);
        let firsts: Vec<u8> = by_first.iter().map(|(b, _)| *b).collect();
        let mut table = [false; 256];
        for b in &firsts {
            table[*b as usize] = true;
        }
        Some(LitSet {
            by_first,
            firsts,
            table,
            empty,
        })
    }

    /// The leftmost occurrence of any of the strings at or after `from`: its start and its
    /// end. A match of these strings can only begin where one of their first bytes is, so
    /// the leftmost such byte at or after `from` settles the question: if no string begins
    /// there, the next candidate is one byte later and nothing in between can match. The
    /// first byte is scanned with `memchr` and the rest compared at each sighting: the
    /// ready-made substring search (`memchr::memmem`) and the regex engine's own literal
    /// prefilter both cost more on the G10 corpus — a Bloom/prefilter pass over the text
    /// before the comparing — than a byte scan and a compare, which is what GNU's keyword
    /// search does for short keywords.
    pub fn find(&self, buf: &[u8], from: usize) -> Option<(usize, usize)> {
        if self.empty {
            return Some((from, from));
        }
        let mut at = from;
        loop {
            let p = self.first_at(buf, at)?;
            if let Some((_, v)) = self.by_first.iter().find(|(b, _)| *b == buf[p]) {
                for s in v {
                    if buf[p..].starts_with(s) {
                        return Some((p, p + s.len()));
                    }
                }
            }
            at = p + 1;
        }
    }

    /// The leftmost byte at or after `from` that begins one of the strings: one SIMD scan
    /// for up to three of them, a table walk for more.
    fn first_at(&self, buf: &[u8], from: usize) -> Option<usize> {
        let rest = &buf[from..];
        let i = match self.firsts.as_slice() {
            [a] => memchr::memchr(*a, rest)?,
            [a, b] => memchr::memchr2(*a, *b, rest)?,
            [a, b, c] => memchr::memchr3(*a, *b, *c, rest)?,
            _ => rest.iter().position(|c| self.table[*c as usize])?,
        };
        Some(from + i)
    }
}

/// `pat` split at every `sep`; always at least one part.
fn split_parts<'p>(pat: &'p [u8], sep: &[u8]) -> Vec<&'p [u8]> {
    let mut out = Vec::new();
    let (mut start, mut i) = (0usize, 0usize);
    while i + sep.len() <= pat.len() {
        if &pat[i..i + sep.len()] == sep {
            out.push(&pat[start..i]);
            start = i + sep.len();
            i = start;
        } else {
            i += 1;
        }
    }
    out.push(&pat[start..]);
    out
}

/// Every pattern as plain strings, or `None` when any of them is not one. A `-F` operand is
/// one string whatever its bytes are, because [`escape_fixed`] has made the metacharacters
/// of its pattern text literal; a BRE or ERE is strings when its top level is a `|` over
/// parts that hold no operator at all, each part then checked by [`literal_pattern`] — which
/// refuses `.`, `*`, `[`, `\`, `^`, `$` and the rest, so no split here can invent an
/// alternation that is not one: in BRE the only `|` that is an operator is preceded by the
/// `\` this splits on, and every other backslash stays inside its part to be refused there.
/// `-i` is out (a case-folded string is not this one), as are `-w`/`-x` (their wrapper is an
/// operator). An anchored pattern could be searched for its string and then confirmed at the
/// anchor; the reference's keyword prefilter stops at the same place, so this does not.
fn literal_set(a: &GrepArgs, pats: &[Pattern]) -> Option<Vec<Box<[u8]>>> {
    if a.ignore_case || a.line_match || a.word || pats.is_empty() {
        return None;
    }
    let sep: &[u8] = if extended(a) { b"|" } else { br"\|" };
    let mut out: Vec<Box<[u8]>> = Vec::new();
    for p in pats {
        if a.matcher == Matcher::Fixed {
            out.push(p.bytes.as_slice().into());
            continue;
        }
        for part in split_parts(&p.bytes, sep) {
            out.push(literal_pattern(a, part)?.into());
        }
    }
    Some(out)
}

/// A pattern that is a plain string to look for, rather than a regular expression: none
/// of its dialect's metacharacters, and no backslash — in GNU a backslash before a letter
/// is an operator escape (`\b`, `\s`, `\<`, a BRE group or `\|`). `-F` hands the engine
/// its operand escaped, so the operand itself is the string. `-i` is left out: a
/// case-insensitive substring is not this one. `-w`/`-x` wrap the pattern with operators,
/// so their runs keep the regex search even when the operand is a literal.
fn literal_pattern<'p>(a: &GrepArgs, p: &'p [u8]) -> Option<&'p [u8]> {
    if a.ignore_case || a.line_match || a.word {
        return None;
    }
    if a.matcher == Matcher::Fixed {
        return Some(p);
    }
    let meta: &[u8] = if extended(a) {
        b".[]{}()*+?|^$\\"
    } else {
        // BRE: `.`, `*`, `[`, `\`, and `^`/`$` where they are special. Any of them
        // anywhere is refused; `\(`, `\{`, `\|`, `\~` and the letter escapes have the
        // backslash that this already refuses.
        b".[]*\\^$"
    };
    if p.iter().any(|c| meta.contains(c)) {
        None
    } else {
        Some(p)
    }
}

/// The buffer search: where a pattern may *start* to match. This is the reference's
/// division of the work: `grepbuf` hands `execute` the *rest of the buffer*, never one
/// line (grep.c:1468), and `EGexecute` (dfasearch.c:354-599) searches that range with a
/// KWset (`kwsexec`, 386-391) and its DFA (`dfaexec`, 461), narrowing to the line of a
/// possible match only to ask the real regex about *that line* (`re_search` over
/// `beg..end` with the eol excluded, 502). What it hands back is a line, its start and
/// its length (596-599), and `grepbuf` continues at the line after it (grep.c:1463);
/// when the search reports no candidate the rest of the buffer is not looked at at all
/// (grep.c:1470-1474). [`Scan::verdict`] answers
/// for a line without the per-line judge in two of its three cases:
///
/// * no candidate starts in the line, so the line cannot match — the point of the search;
/// * a match lies *inside* the line, so the line does match: the same pattern over the
///   same bytes at the same offset, and the two engines differ only in `s`/`m`
///   (posix_regex.rs:583-585) where a line holds no newline (hence `--null-data` is
///   excluded) and an `m` `^`/`$` inside a line can only match at its two ends, which are
///   the ends of a line subject anyway;
/// * otherwise a candidate starts in the line and reaches past it (a negated bracket or
///   `[[:space:]]` matches the newline), and only the per-line judge can say.
///
/// It never misses a line the per-line judge would select: every match inside a line is a
/// match of the same pattern at the same offset in the buffer. `\``/`\'` are the
/// exception — they anchor to the buffer, not the line — and `Engine::buffer_scan` is
/// false for them. [`tests::the_buffer_search_never_misses_a_line_the_judge_selects`]
/// checks all of it by comparing the two walks line by line.
pub struct Scan {
    re: std::sync::Arc<[PosixRegex]>,
    /// Plain strings to look for instead of `re` — see [`Engine::lits`].
    lits: Option<std::sync::Arc<LitSet>>,
    /// The next candidate: where a match starts and where it ends, from the last position
    /// searched.
    at: Option<(usize, usize)>,
    /// No candidate is left at or after the position reached.
    done: bool,
}

/// What the buffer search says about one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// No match starts in the line: it cannot match.
    No,
    /// A match starts in the line and reaches past it: the per-line judge must answer.
    Maybe,
    /// A match lies inside the line: the line matches.
    Yes,
}

impl Scan {
    pub fn new(re: std::sync::Arc<[PosixRegex]>, lits: Option<std::sync::Arc<LitSet>>) -> Scan {
        let done = re.is_empty();
        Scan {
            re,
            lits,
            at: None,
            done,
        }
    }

    /// What a match may do inside the line `buf[start..end]`. `start` never goes backwards
    /// between calls (the lines of a buffer, in order), which is what lets one search
    /// answer for many lines.
    pub fn verdict(&mut self, buf: &[u8], start: usize, end: usize) -> Verdict {
        if self.done {
            return Verdict::No;
        }
        if self.at.is_none_or(|(p, _)| p < start) {
            self.at = self.best(buf, start);
            if self.at.is_none() {
                self.done = true;
                return Verdict::No;
            }
        }
        let Some((p, e)) = self.at else {
            return Verdict::No;
        };
        // `end` is the position of the line's terminator, and the next line starts at
        // `end + 1`: a candidate *at* `end` is this line's, not the next line's. That is
        // where a match of no characters at the end of a line is found — `$`, `x*$`, `\>`
        // (measured, `printf 'ab\n' | grep '$'` selects the line, and so does an empty
        // line for a pattern that matches nothing: `printf '\n' | grep 'x*'`). A candidate
        // past `end` is the next line's.
        if p > end {
            return Verdict::No;
        }
        // The match lies inside the line: it is a match of the same pattern over the same
        // bytes at the same offset, so the line matches and the judge would say so. That
        // holds because a line cannot hold a newline (a run with `--null-data` does not
        // get here), the two engines differ only in `s`/`m` (posix_regex.rs:583-585), and
        // an `m` `^`/`$` inside a line can only match at its two ends — which are the ends
        // of the line subject, where the per-line `^`/`$` match too.
        if e <= end {
            return Verdict::Yes;
        }
        // It reaches past the line (a negated bracket or `[[:space:]]` matches the newline
        // that ends it): only the per-line judge can say.
        Verdict::Maybe
    }

    /// Where the next match starts at or after `from`, searching only if the cached
    /// candidate is behind it. `verdict` asks this for every line, so in a walk of the
    /// lines of a buffer it costs nothing.
    pub fn after(&mut self, buf: &[u8], from: usize) -> Option<usize> {
        if self.done {
            return None;
        }
        if self.at.is_none_or(|(p, _)| p < from) {
            self.at = self.best(buf, from);
            if self.at.is_none() {
                self.done = true;
                return None;
            }
        }
        self.at.map(|(p, _)| p)
    }

    /// The leftmost match at or after `from`, over every pattern: its start and its end.
    /// Of two patterns starting at the same place the shorter one is kept, as it is the
    /// one more likely to show that a line matches.
    ///
    /// `cand_at` (api-0.93, CONTRACT_REQUEST.md §2) answers this: the leftmost start and
    /// the end of the first alternative matching there, without `find_at`'s second search
    /// for the longest alternative, which `verdict` never asks. Its end is never later
    /// than the leftmost-longest one, so a match reported inside a line is still a match
    /// of that line.
    fn best(&self, buf: &[u8], from: usize) -> Option<(usize, usize)> {
        if let Some(set) = &self.lits {
            // The patterns are these strings: their leftmost occurrence is the leftmost
            // match, and the shortest string beginning there is the one to report.
            return set.find(buf, from);
        }
        let mut best: Option<(usize, usize)> = None;
        for r in self.re.iter() {
            if let Some(m @ (s, e)) = r.cand_at(buf, from)
                && best.is_none_or(|(b, be)| s < b || s == b && e < be)
            {
                best = Some(m);
            }
        }
        best
    }
}

impl Engine {
    /// The engine of a run with no patterns yet: it matches nothing (grep.c's empty
    /// `keys` buffer, which is what `-f /dev/null` leaves).
    pub fn empty() -> Engine {
        Engine {
            sel: Vec::new(),
            cand: std::sync::Arc::from(Vec::new()),
            buffer_scan: false,
            lits: None,
            group: 0,
            bare: Vec::new(),
            word_utf8: false,
            err: Vec::new(),
            warnings: Vec::new(),
        }
    }

    pub fn build(a: &GrepArgs, pats: &[Pattern]) -> Engine {
        let o = options(a);
        let (_, group) = selection_of(a, b"");
        let mut e = Engine {
            sel: Vec::new(),
            cand: std::sync::Arc::from(Vec::new()),
            buffer_scan: false,
            lits: None,
            group,
            bare: Vec::new(),
            word_utf8: a.word && !a.line_match && a.utf8,
            err: Vec::new(),
            warnings: Vec::new(),
        };
        // The buffer search is off for `--null-data`, whose "lines" do hold newlines (a
        // match inside one could use `.` across one, which `M` forbids), and for a pattern
        // anchored to the buffer. Building the same patterns twice costs startup time only
        // where they are used; a pattern that will not compile twice (the engine refusing
        // the larger automaton) keeps the per-line path rather than failing the run.
        e.buffer_scan = !a.null_data
            && !e.word_utf8
            && !pats
                .iter()
                .any(|p| buffer_anchor(&selection_of(a, &p.bytes).0));
        // `-w` in a UTF-8 codeset keeps the per-line judge for every line: the buffer
        // search asks the *wrapped* pattern, and its boundary bracket cannot match a byte
        // that begins no character, which is exactly where a line GNU selects differs. The
        // judge answers such a line with the reference's word test ([`Engine::word_selects`]).
        let mut m = o;
        m.multiline = true;
        let mut cand: Vec<PosixRegex> = Vec::new();
        let mut errs: Vec<String> = Vec::new();
        // `-w`/`-x` compile every pattern *bare* first, in pattern order, and report the
        // error of each one that fails (`dfasearch.c:236-280`'s loop). Only after that
        // does the wrapper get built (301-322). Compiling the wrapped pattern alone lets
        // its groups absorb the pattern's own broken syntax: measured, `grep -w '[' f`
        // says `Invalid regular expression` and exits 2, where the wrapped `\(…\([\)…\)`
        // would have been accepted, and `grep -x 'a\)\|\(b'` reports `Unmatched ) or \)`.
        if a.word || a.line_match {
            for p in pats {
                match PosixRegex::new_dfa(&pattern_of(a, &p.bytes), &o) {
                    // kept for the `-w` word test, as `dc->patterns[]` holds them
                    Ok(r) if a.word => e.bare.push(r),
                    Ok(_) => {}
                    Err(r) => errs.push(describe(p, &r)),
                }
            }
        }
        if errs.is_empty() {
            // The reference parses the *whole* pattern buffer with its dfa once every
            // pattern has compiled (`dfasearch.c:329`), and `grep.c:157-190`
            // (`remove_duplicates`) has already dropped repeated patterns from it — so
            // each distinct pattern warns once, in pattern order, and a refused pattern
            // means no warning at all (the exit at 279-280 comes before the parse).
            // The warnings of the dfa's own rules come from `new_dfa` (api-0.94).
            let mut seen: Vec<&[u8]> = Vec::new();
            for p in pats {
                let (text, _) = selection_of(a, &p.bytes);
                match PosixRegex::new_dfa(&text, &o) {
                    Err(r) => errs.push(describe(p, &r)),
                    Ok(r) => {
                        if !seen.contains(&p.bytes.as_slice()) {
                            seen.push(&p.bytes);
                            e.warnings.extend(r.warnings().iter().cloned());
                        }
                        e.sel.push(r);
                    }
                }
                if e.buffer_scan {
                    match PosixRegex::new_dfa(&text, &m) {
                        Ok(r) => cand.push(r),
                        Err(_) => e.buffer_scan = false,
                    }
                }
            }
        }
        if !errs.is_empty() {
            e.err = errs;
            e.warnings.clear();
            e.cand = std::sync::Arc::from(Vec::new());
            e.buffer_scan = false;
            return e;
        }
        e.cand = std::sync::Arc::from(if e.buffer_scan { cand } else { Vec::new() });
        // Plain strings: the buffer search looks for those strings.
        e.lits = if e.buffer_scan {
            LitSet::new(literal_set(a, pats).unwrap_or_default()).map(std::sync::Arc::new)
        } else {
            None
        };
        e
    }

    /// Whether this line is selected: any pattern matches it anywhere. The caller inverts
    /// for `-v`. Only existence is asked, so the longest-match search of `find_at` is not
    /// run: `first` and `all` agree on whether a match exists.
    pub fn matches(&self, line: &[u8]) -> bool {
        if self.sel.iter().any(|r| r.is_match(line)) {
            return true;
        }
        // A line that is not a valid encoding can still be selected by `-w`: a byte that
        // begins no character ends the run of word constituents in the reference's word
        // test, so it is a boundary (searchutils.c:163-183, 198-218; the test itself runs
        // after the match at dfasearch.c:528-549, kwsearch.c:169-180). Our wrapper's
        // bracket cannot: in a UTF-8 codeset it answers for whole characters, and there is
        // no character for an invalid byte. Such a line goes the way the reference's Regex
        // path does — the unwrapped pattern, and the word test on the character before and
        // after its match. REVIEW.md finding 9.
        self.word_utf8 && !valid_encoding(line) && self.word_selects(line)
    }

    /// The reference's word test over this line: whether some match of the unwrapped
    /// pattern has a non-word character, or the end of the line, on both sides. Asked only
    /// for a line that is not a valid encoding, where the wrapped pattern cannot see the
    /// boundary an invalid byte is; `dc->patterns[]` (dfasearch.c:331-339) and the loop at
    /// dfasearch.c:528-549 are the same combination. A match is taken at its full length,
    /// not through the reference's `shorter_len` retry (dfasearch.c:538-548), which only
    /// matters for a `-w` pattern with alternatives of different lengths next to an invalid
    /// byte.
    fn word_selects(&self, line: &[u8]) -> bool {
        self.bare.iter().any(|r| {
            let mut at = 0;
            while let Some((s, e)) = r.find_at(line, at) {
                if word_ok(line, s, e) {
                    return true;
                }
                at = s + 1;
            }
            false
        })
    }

    /// The `-o` parts of a line that is not a valid encoding, from the same word test: the
    /// leftmost accepted match, then the next one after it — as the reference prints the
    /// body of every match its word loop accepts.
    fn word_parts(&self, line: &[u8]) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        let mut cur = 0;
        while let Some((s, e)) = self.best_bare(line, cur) {
            if word_ok(line, s, e) && s < e {
                out.push((s, e));
                cur = e;
            } else {
                cur = s + 1;
            }
        }
        out
    }

    /// The leftmost match at or after `at` over the unwrapped patterns; of two at the same
    /// place the shorter one, as in [`Scan::best`].
    fn best_bare(&self, line: &[u8], at: usize) -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize)> = None;
        for r in self.bare.iter() {
            if let Some(m) = r.find_at(line, at)
                && best.is_none_or(|(bs, be)| m.0 < bs || m.0 == bs && m.1 < be)
            {
                best = Some(m);
            }
        }
        best
    }

    /// The buffer search of these patterns; `None` when the run stays per line.
    pub fn scan(&self) -> Option<Scan> {
        self.buffer_scan
            .then(|| Scan::new(self.cand.clone(), self.lits.clone()))
    }

    /// The parts of the line that matched, for `-o` (`print_line_middle`, grep.c:1218-1247:
    /// the leftmost, then from just after the text printed — `cur = b + match_size`; an
    /// empty match makes the loop "make minimal progress" and prints nothing). With `-w`
    /// the text printed is the pattern's own group, and the reference's word test looks at
    /// the character before a match (dfasearch.c:528-549), so the search for the next part
    /// starts one byte back: that byte is the wrapper's leading context.
    pub fn parts(&self, line: &[u8]) -> Vec<(usize, usize)> {
        if self.word_utf8 && !valid_encoding(line) {
            return self.word_parts(line);
        }
        let mut out: Vec<(usize, usize)> = Vec::new();
        let back = if self.group == 0 { 0 } else { 1 };
        let mut cur = 0;
        while cur <= line.len() {
            let Some(h) = self.best_at(line, cur.saturating_sub(back)) else {
                break;
            };
            // A part that begins before `cur` was printed already (the `-x` wrapper, and
            // the `-w` one through its empty `^` alternative, both start at 0).
            if h.2 < cur {
                cur += 1;
                continue;
            }
            if h.2 < h.3 {
                out.push((h.2, h.3));
                cur = h.3;
            } else {
                cur = cur.max(h.2) + 1;
            }
        }
        out
    }

    /// The earliest match at or after `at` across the patterns: `EGexecute` (dfasearch.c
    /// 497-583) tries every pattern and keeps the leftmost; a tie at the same start goes
    /// to the longer one — `if (match < best_match || (match == best_match && len >
    /// best_len))`, `/* Best exact match:  leftmost, then longest. */` (578-580). It is
    /// the whole match that is compared, not the part of it the pattern made.
    /// `(start, end, body_start, body_end)`.
    fn best_at(&self, line: &[u8], at: usize) -> Option<(usize, usize, usize, usize)> {
        let mut best: Option<(usize, usize, usize, usize)> = None;
        for r in &self.sel {
            let Some(m) = r.captures_at(line, at) else {
                continue;
            };
            let own = self.group_of(&m);
            let cur = (m.start, m.end, own.0, own.1);
            let keep = match best {
                None => true,
                Some((s0, e0, _, _)) => cur.0 < s0 || (cur.0 == s0 && cur.1 > e0),
            };
            if keep {
                best = Some(cur);
            }
        }
        best
    }

    /// The span of the group `group` names, or the whole match when it took no part.
    fn group_of(&self, m: &PosixMatch) -> (usize, usize) {
        if self.group == 0 {
            return (m.start, m.end);
        }
        match m.groups.get(self.group - 1) {
            Some(Some((s, e))) => (*s, *e),
            _ => (m.start, m.end),
        }
    }
}

/// The reference's message for a pattern it refuses (`dfasearch.c:181-190`): the text alone
/// for a pattern from `-e` or the operand, and `file:line: ` before it for one from
/// `-f FILE`. The wording is the core helper's (`PosixRegexError`), whose texts follow
/// glibc; NOTES.md lists where the reference's own parser differs.
fn describe(p: &Pattern, e: &PosixRegexError) -> String {
    let msg = e.to_string();
    match p.file.as_ref() {
        None => msg,
        Some(f) => {
            let name = String::from_utf8_lossy(f.as_encoded_bytes()).into_owned(); // lint: allow(lossy) a file named in a message
            format!("{}:{}: {}", name, p.line, msg)
        }
    }
}

/// Whether `line` is a valid encoding: what `buf_has_encoding_errors` asks of a line
/// (grep.c:758-773), and the condition under which a `-w` run has to ask the word test
/// rather than the wrapped pattern.
fn valid_encoding(line: &[u8]) -> bool {
    std::str::from_utf8(line).is_ok()
}

/// `wordchar` (searchutils.c:29-33): `_`, or a letter or a digit of the run's codeset. In
/// a UTF-8 codeset that is `iswalnum`, which is the same set the wrapped pattern's
/// `[^[:alnum:]_]` is asked about.
fn wordchar(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// The length of the character a UTF-8 lead byte starts, or `None` for a byte that starts
/// none (a continuation byte, `0xc0`/`0xc1`, or `0xf5` and above). This is `mbrtowc`'s and
/// `localeinfo.sbclen`'s answer in one step.
fn char_len(lead: u8) -> Option<usize> {
    match lead {
        0x00..=0x7f => Some(1),
        0xc2..=0xdf => Some(2),
        0xe0..=0xef => Some(3),
        0xf0..=0xf4 => Some(4),
        _ => None,
    }
}

/// `wordchar_next` (searchutils.c:198-203 through `wordchars_count`, 163-183): whether the
/// bytes at `i` begin a word character. The end of the line does not, and neither does a
/// byte that begins no character: an encoding error is treated as a character of its own,
/// and no character is a word constituent.
fn wordchar_next(line: &[u8], i: usize) -> bool {
    let Some(&b) = line.get(i) else {
        return false;
    };
    if b < 0x80 {
        return wordchar(b as char);
    }
    match char_len(b) {
        // a complete, valid character: `wordchar` of it. A truncated or ill-formed one is
        // an encoding error, and `wordchars_count` breaks at it without counting a byte.
        Some(n) if line.len() - i >= n => std::str::from_utf8(&line[i..i + n])
            .ok()
            .and_then(|t| t.chars().next())
            .is_some_and(wordchar),
        _ => false,
    }
}

/// `wordchar_prev` (searchutils.c:205-219 with `mb_goback`, 91-115): whether the character
/// whose encoding contains the byte before `i` is a word constituent. The start of the line
/// is no constituent, an ASCII byte is asked on its own, and a byte that belongs to no
/// character is an encoding error and none.
fn wordchar_prev(line: &[u8], i: usize) -> bool {
    let j = match i.checked_sub(1) {
        None => return false, // `buf == cur`
        Some(j) => j,
    };
    let b = line[j];
    if b < 0x80 {
        return wordchar(b as char); // `using_utf8 & ~(b >> 7)`
    }
    let mut start = j;
    if b & 0xc0 == 0x80 {
        'lead: for k in 1..=3usize {
            let p = match j.checked_sub(k) {
                // the reference may read back to a sentinel byte, which is not a
                // continuation byte and is never long enough: the same answer as stopping
                None => break 'lead,
                Some(p) => p,
            };
            let c = line[p];
            if c & 0xc0 != 0x80 {
                let long_enough = (!c >> (7 - k)) == 0;
                if long_enough
                    && char_len(c).is_some_and(|n| {
                        // `imbrlen (cur - k, end - (cur - k)) >= 0`: a whole character
                        j + 1 >= p + n && std::str::from_utf8(&line[p..p + n]).is_ok()
                    })
                {
                    start = p;
                }
                break 'lead;
            }
        }
    }
    wordchar_next(line, start)
}

/// The reference's word test on a match of the bare pattern (`dfasearch.c:532-533`,
/// `kwsearch.c:169-180`): no word constituent just before it and none just after.
fn word_ok(line: &[u8], start: usize, end: usize) -> bool {
    !wordchar_next(line, end) && !wordchar_prev(line, start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_for(argv: &[&str]) -> GrepArgs {
        crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            .expect("parse")
    }

    fn pat(bytes: &[u8]) -> Pattern {
        Pattern {
            bytes: bytes.to_vec(),
            file: None,
            line: 0,
        }
    }

    #[test]
    fn fixed_strings_escape_into_bre() {
        let a = args_for(&["-F", "a.b"]);
        let p = Pattern {
            bytes: b"a.b".to_vec(),
            file: None,
            line: 0,
        };
        let e = Engine::build(&a, &[p]);
        assert!(e.err.is_empty());
        assert!(e.matches(b"a.b"));
        assert!(!e.matches(b"axb"), "the dot is literal (card §2's -F row)");
    }

    /// REVIEW.md finding 9. Measured against GNU 3.11 in `LC_ALL=C.UTF-8` with `-a`: a byte
    /// that begins no character counts as a non-word character on either side of the match,
    /// while the bytes of a real character count as that character (and é is one).
    #[test]
    fn word_boundary_beside_an_invalid_byte() {
        let ab = Engine::build(&args_for(&["-w", "ab"]), &[pat(b"ab")]);
        // `printf '\377ab\303\n' | grep -a -w ab` selects the line; gvnix printed nothing.
        assert!(ab.matches(b"\xffab"));
        assert!(ab.matches(b"ab\xff"));
        assert!(
            ab.matches(b"\x80ab"),
            "a lone continuation byte begins no character"
        );
        assert!(
            ab.matches(b"ab\xc3"),
            "nor does a character cut short by the line end"
        );
        // A *valid* character next to the match is a different matter: the wrapper asks
        // `[^[:alnum:]_]`, whose class covers ASCII letters and digits only, so `-w ab`
        // still selects `éab` where GNU does not. NOTES.md keeps that as a known
        // difference; the word test below does treat é as a constituent.
        let b = Engine::build(&args_for(&["-w", "b"]), &[pat(b"b")]);
        assert!(b.matches(b"a\xfe\xffb"), "encoding errors on both sides");
        assert!(b.matches(b"a\x80b"), "a lone continuation byte before it");
        let a = Engine::build(&args_for(&["-w", "a"]), &[pat(b"a")]);
        assert!(a.matches(b"a\x80"), "a\\200 ends the word (GNU gives 0)");
    }

    /// The `-o` body of the same line: the pattern's own match, not the byte before it.
    #[test]
    fn word_only_matching_beside_an_invalid_byte() {
        let ab = Engine::build(&args_for(&["-a", "-o", "-w", "ab"]), &[pat(b"ab")]);
        // `printf '\377ab\303\n' | grep -a -o -w ab` prints `ab`.
        assert_eq!(ab.parts(b"\xffab\xc3"), vec![(1, 3)]);
        // A valid line keeps the wrapped-pattern path, whose group is the body.
        assert_eq!(ab.parts(b"x ab y"), vec![(2, 4)]);
    }

    /// The word test itself, as `searchutils.c:29-33, 163-219` reads.
    #[test]
    fn word_char_test_of_the_reference() {
        assert!(wordchar_next(b"ab", 0));
        assert!(wordchar_next(b"_9", 0));
        assert!(
            !wordchar_next(b"", 0),
            "the end of the line is no constituent"
        );
        assert!(
            !wordchar_next(b"\xffab", 0),
            "an encoding error is none either"
        );
        assert!(wordchar_next(b"\xc3\xa9", 0), "é is one");
        assert!(
            !wordchar_next(b"\xc3\xa9", 1),
            "a continuation byte begins nothing"
        );
        assert!(
            !wordchar_prev(b"ab", 0),
            "the start of the line is no constituent"
        );
        assert!(wordchar_prev(b"ab", 1));
        assert!(!wordchar_prev(b"\xffab", 1));
        assert!(
            wordchar_prev(b"\xc3\xa9ab", 2),
            "the character containing the byte back"
        );
        assert!(
            !wordchar_prev(b"\xc3ab", 1),
            "a truncated character is no constituent"
        );
        assert!(word_ok(b"ab\xc3", 0, 2));
        assert!(!word_ok(b"ab\xc3\xa9", 0, 2));
        assert!(word_ok(b"\xffab", 1, 3));
    }

    #[test]
    fn word_and_line_wraps() {
        let p = Pattern {
            bytes: b"a".to_vec(),
            file: None,
            line: 0,
        };
        let w = Engine::build(&args_for(&["-w", "a"]), std::slice::from_ref(&p));
        assert!(w.matches(b"a-b"));
        assert!(!w.matches(b"ab"));
        assert!(!w.matches(b"xa"));
        // pitfall 6: letters, digits and `_` are word constituents
        assert!(!w.matches(b"a_"));
        assert!(!w.matches(b"a1"));
        let q = Pattern {
            bytes: b"a.".to_vec(),
            file: None,
            line: 0,
        };
        let x = Engine::build(&args_for(&["-x", "zz"]), &[q]);
        let p2 = Pattern {
            bytes: b"ab".to_vec(),
            file: None,
            line: 0,
        };
        assert!(x.matches(b"ab"));
        assert!(!x.matches(b"abc"));
        // `-x` wins over `-w`
        let both = Engine::build(&args_for(&["-w", "-x", "zz"]), &[p2]);
        assert!(both.matches(b"ab"));
    }

    #[test]
    fn shorter_word_body_is_found() {
        // measured: `grep -owE 'ab-|ab|a' ab-x` prints `ab`
        let p = Pattern {
            bytes: b"ab-|ab|a".to_vec(),
            file: None,
            line: 0,
        };
        let e = Engine::build(&args_for(&["-E", "-o", "-w", "x"]), &[p]);
        assert_eq!(e.parts(b"ab-x"), vec![(0usize, 2usize)]);
    }

    #[test]
    fn only_matching_parts_are_leftmost_longest() {
        // `grep -o 'a.'` over `abc\nabd` prints `ab` twice (card §8's grep-o case)
        let p = Pattern {
            bytes: b"a.".to_vec(),
            file: None,
            line: 0,
        };
        let e = Engine::build(&args_for(&["-o", "a."]), &[p]);
        assert_eq!(
            e.parts(b"xx ab ab"),
            vec![(3usize, 5usize), (6usize, 8usize)]
        );
        // an empty match prints nothing and makes one byte of progress
        let q = Pattern {
            bytes: b"x*".to_vec(),
            file: None,
            line: 0,
        };
        let e2 = Engine::build(&args_for(&["-o", "x*"]), &[q]);
        assert_eq!(e2.parts(b"abc"), Vec::new());
        // Several patterns: the longest match at the leftmost start wins, not the first
        // pattern's (REVIEW.md finding 3; `grep -o -e a -e ab` over `ab` prints `ab`).
        let two = [pat(b"a"), pat(b"ab")];
        let e3 = Engine::build(&args_for(&["-o", "-e", "a", "-e", "ab"]), &two);
        assert_eq!(e3.parts(b"ab ab"), vec![(0usize, 2usize), (3usize, 5usize)]);
        // An empty pattern does not take a start away from a longer one (`grep -o -e ''
        // -e '^c'` prints `c` for the line `c` and nothing for the others).
        let anchor = [pat(b""), pat(b"^c")];
        let e4 = Engine::build(&args_for(&["-o", "-e", "", "-e", "^c"]), &anchor);
        assert_eq!(e4.parts(b"c"), vec![(0usize, 1usize)]);
        assert_eq!(e4.parts(b"ab"), Vec::new());
        // With `-w` the next part is searched for from one byte before the resume point:
        // the wrapper's leading context is the character the word test looks at, so
        // `grep -w -o -e a -e ab` over `ab a` prints `ab` and then `a`.
        let e5 = Engine::build(&args_for(&["-w", "-o", "-e", "a", "-e", "ab"]), &two);
        assert_eq!(e5.parts(b"ab a"), vec![(0usize, 2usize), (3usize, 4usize)]);
    }

    #[test]
    fn back_references_are_refused() {
        // card §3: the helper's message
        let p = Pattern {
            bytes: b"(a)\\1".to_vec(),
            file: None,
            line: 0,
        };
        let e = Engine::build(&args_for(&["(a)\\1"]), &[p]);
        assert_eq!(
            e.err.as_slice(),
            &["back-references are not supported by gvnix"],
        );
    }

    #[test]
    fn file_patterns_are_named_in_the_error() {
        let p = Pattern {
            bytes: b"[".to_vec(),
            file: Some(OsString::from("pf")),
            line: 2,
        };
        let e = Engine::build(&args_for(&["-f", "pf"]), &[p]);
        // The core helper answers this one as glibc does (api-0.95), so the message is
        // GNU's; NOTES.md no longer lists the `[`-in-BRE wording as a difference.
        assert_eq!(e.err.as_slice(), &["pf:2: Invalid regular expression"]);
    }

    #[test]
    fn every_pattern_that_fails_to_compile_is_reported() {
        // REVIEW.md finding 3(b): `grep -e 'a\' -e '\('` answers `Trailing backslash`
        // and then `Unmatched ( or \(`, and a `-f` FILE with both on its lines answers
        // `bp:1: …` and `bp:2: …` (`dfasearch.c:264-266` reports each, 279-280 exits).
        // Measured against GNU.
        let e = Engine::build(
            &args_for(&["-e", "a\\", "-e", "\\("]),
            &[pat(b"a\\"), pat(b"\\(")],
        );
        assert_eq!(
            e.err.as_slice(),
            ["Trailing backslash", "Unmatched ( or \\("]
        );
        let from_file = |b: &[u8], line: usize| Pattern {
            bytes: b.to_vec(),
            file: Some(OsString::from("bp")),
            line,
        };
        let e = Engine::build(
            &args_for(&["-f", "bp"]),
            &[from_file(b"a\\", 1), from_file(b"\\(", 2)],
        );
        assert_eq!(
            e.err.as_slice(),
            ["bp:1: Trailing backslash", "bp:2: Unmatched ( or \\("]
        );
    }

    #[test]
    fn a_wrapped_pattern_is_compiled_bare_first() {
        // REVIEW.md finding 2: `dfasearch.c:236-280` compiles and reports every pattern
        // as written before 301-322 builds the `-w`/`-x` wrap, whose groups would
        // otherwise absorb the broken syntax. Measured against GNU.
        let cases: &[(&[&str], &str, &str)] = &[
            (&["-w"], "[bc", "Unmatched [, [^, [:, [., or [="),
            (&["-x"], "a\\)\\|\\(b", "Unmatched ) or \\)"),
            (&["-E", "-w"], "\\", "Trailing backslash"),
        ];
        for (pre, p, want) in cases {
            let mut argv: Vec<&str> = pre.to_vec();
            argv.push(p);
            let e = Engine::build(&args_for(&argv), &[pat(p.as_bytes())]);
            assert_eq!(e.err.as_slice(), &[want.to_string()], "{argv:?}");
        }
    }

    #[test]
    fn case_insensitive_and_utf8() {
        let p = Pattern {
            bytes: b"ABC".to_vec(),
            file: None,
            line: 0,
        };
        let e = Engine::build(&args_for(&["-i", "ABC"]), &[p]);
        assert!(e.matches(b"abc"));
        let q = Pattern {
            bytes: b"a.c".to_vec(),
            file: None,
            line: 0,
        };
        let e2 = Engine::build(&args_for(&["a.c"]), &[q]);
        assert!(e2.matches(b"a\xc3\xa9c"));
    }

    /// The lines of a text as the applet walks them: the complete ones — those a buffer
    /// holds, and answers for — then a trailing partial one, which it always judges.
    fn lines_of(text: &[u8]) -> Vec<(&[u8], bool)> {
        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos < text.len() {
            match memchr::memchr(b'\n', &text[pos..]) {
                Some(i) => {
                    out.push((&text[pos..pos + i], true));
                    pos += i + 1;
                }
                None => {
                    out.push((&text[pos..], false));
                    break;
                }
            }
        }
        out
    }

    /// The same walk as `run::Searcher::scan_lines`: the buffer search answers for the
    /// lines a buffer holds, the judge decides those it says "yes" to.
    fn select(engine: &Engine, text: &[u8], use_scan: bool) -> Vec<bool> {
        let mut sc = use_scan.then(|| engine.scan()).flatten();
        let base = text.as_ptr() as usize;
        lines_of(text)
            .into_iter()
            .map(|(line, in_buffer)| {
                let start = line.as_ptr() as usize - base;
                let end = start + line.len();
                let known = match (sc.as_mut(), in_buffer) {
                    (Some(c), true) => match c.verdict(text, start, end) {
                        Verdict::No => Some(false),
                        Verdict::Yes => Some(true),
                        Verdict::Maybe => None,
                    },
                    _ => None,
                };
                known.unwrap_or_else(|| engine.matches(line))
            })
            .collect()
    }

    #[test]
    fn the_buffer_search_never_misses_a_line_the_judge_selects() {
        // Every pattern here is judged twice over the same text: once line by line (what
        // the applet did before) and once with the buffer search in front of the judge.
        // The answers must be the same — the search may only skip lines it is *sure*
        // cannot match. `\``/`\'` are in the list to show they fall back, not fail.
        let prefixes: &[&[&str]] = &[&[] as &[&str], &["-E"], &["-w"], &["-x"], &["-i"], &["-F"]];
        let pats: &[&str] = &[
            "a",
            "^a",
            "a$",
            "a.b",
            "[^x]",
            "x*",
            "[[:space:]]",
            "\\<a",
            "a|b",
            "\\ba\\b",
            "z*",
            "\\`",
            "a\\'",
        ];
        let texts: &[&str] = &[
            "",
            "\n",
            "a",
            "a\n",
            "a\nb\n",
            "\na\n",
            "za\nbt\n",
            "\n\n",
            "xa\n\nb\n",
            "a\n\n",
            "a b\nc\n",
            "ab\n",
            "z\na\n",
            "q",
            "a\nq",
            "\t\n",
        ];
        let mut selected = 0usize;
        for pre in prefixes {
            for p in pats {
                let mut argv: Vec<&str> = pre.to_vec();
                argv.push(p);
                let e = Engine::build(&args_for(&argv), &[pat(p.as_bytes())]);
                assert!(e.err.is_empty(), "{argv:?}");
                // The test is only worth running where the search is in use: a pattern
                // anchored to the buffer falls back to the per-line path by design
                // (`buffer_anchor`). `-F` is exempt from that: it escapes its argument
                // into a BRE, so the fixed string of a backslash and a backtick is the
                // pattern of a literal backslash and a literal backtick, no anchor.
                let anchored = p.contains("\\`") || p.contains("\\'");
                // `-w` in a UTF-8 codeset turns the search off too: the wrapped pattern it
                // would search with cannot match a byte that begins no character, and that
                // byte is a boundary for GNU (REVIEW.md finding 9), so the search would
                // miss lines the judge selects.
                let word = *pre == ["-w"];
                if *pre != ["-F"] {
                    assert_eq!(e.buffer_scan, !(anchored || word), "{argv:?}");
                } else {
                    assert!(e.buffer_scan, "{argv:?}");
                }
                for t in texts {
                    let plain = select(&e, t.as_bytes(), false);
                    let scanned = select(&e, t.as_bytes(), true);
                    assert_eq!(plain, scanned, "pattern {p} over {t:?}");
                    selected += plain.iter().filter(|x| **x).count();
                }
            }
        }
        // some line was selected somewhere, or the comparison above proved nothing
        assert!(selected > 0);
    }

    /// An engine for `opts` (options alone) and `pats` (its patterns, each passed with its
    /// own `-e` when there is more than one). Panics on a pattern that does not compile.
    fn engine_for(opts: &[&str], pats: &[&[u8]]) -> Engine {
        let mut argv: Vec<String> = opts.iter().map(|s| (*s).to_string()).collect();
        for p in pats {
            if pats.len() > 1 {
                argv.push("-e".to_string());
            }
            argv.push(String::from_utf8_lossy(p).into_owned());
        }
        let refs: Vec<&str> = argv.iter().map(|s| s.as_str()).collect();
        let e = Engine::build(
            &args_for(&refs),
            &pats.iter().map(|p| pat(p)).collect::<Vec<_>>(),
        );
        assert!(e.err.is_empty(), "{argv:?}: {:?}", e.err);
        e
    }

    /// The strings a run is searched for, in the order [`LitSet`] keeps them; `None` when
    /// the run is searched by the engine instead.
    fn strings_of(opts: &[&str], pats: &[&[u8]]) -> Option<Vec<Vec<u8>>> {
        engine_for(opts, pats).lits.as_ref().map(|l| {
            l.by_first
                .iter()
                .flat_map(|(_, v)| v.iter().map(|s| s.to_vec()))
                .collect()
        })
    }

    fn some(v: &[&[u8]]) -> Option<Vec<Vec<u8>>> {
        Some(v.iter().map(|s| s.to_vec()).collect())
    }

    /// Deep stage round 1: the row `grep-2` (`-c -E 'a|b'`) cost x1.63 of the reference,
    /// because an alternation of plain strings was searched by the engine one line at a
    /// time, while the reference searches a pattern whose matches are known strings with a
    /// keyword scan (dfasearch.c:386-391). This pins which runs get the string set: a plain
    /// alternation, several plain patterns, one plain string. Not `-i`, `-w` or `-x`, whose
    /// filter is per line, and not a pattern with an operator in it.
    #[test]
    fn a_run_of_plain_strings_is_searched_as_a_set_of_strings() {
        assert_eq!(strings_of(&["-E"], &[b"a|b"]), some(&[b"a", b"b"]));
        assert_eq!(
            strings_of(&["-E"], &[b"abc|x"]),
            some(&[b"abc", b"x"]),
            "the parts keep their own length"
        );
        assert_eq!(strings_of(&["-F"], &[b"ab", b"c"]), some(&[b"ab", b"c"]));
        assert_eq!(
            strings_of(&[], &[b"alpha"]),
            some(&[b"alpha"]),
            "one string is the one-element case of the set"
        );
        assert_eq!(
            strings_of(&["-F"], &[b"a|b"]),
            some(&[b"a|b"]),
            "-F takes its operand whole, bar included"
        );
        assert_eq!(
            strings_of(&[], &[br"a\|b"]),
            some(&[b"a", b"b"]),
            "a BRE alternation"
        );
        assert_eq!(
            strings_of(&["-E"], &[b"a|"]),
            some(&[b"a"]),
            "the empty alternative adds no string"
        );
        assert!(
            engine_for(&["-E"], &[b"a|"]).lits.as_ref().unwrap().empty,
            "but the set is then found at every position, as that pattern matches anywhere"
        );
        for (opts, p) in [
            (&["-E"][..], &b"a|b[c]"[..]),
            (&["-E"][..], b"a|b.*"),
            (&["-E"][..], b"a.c"),
            (&[][..], b"[ab]"),
            (&[][..], b"a*"),
            (&["-i"][..], b"a|b"),
            (&["-w"][..], b"a|b"),
            (&["-x"][..], b"ab"),
        ] {
            assert_eq!(strings_of(opts, &[p]), None, "{opts:?} {p:?}");
        }
    }

    /// The set answers with the leftmost string, and at one position with the shortest: it
    /// is the same preference `Scan::best` has for two patterns starting together.
    #[test]
    fn the_string_set_answers_for_the_leftmost_and_shortest_string() {
        let set = LitSet::new(vec![
            b"ab".to_vec().into(),
            b"abc".to_vec().into(),
            b"zz".to_vec().into(),
        ])
        .expect("a set of three strings");
        assert_eq!(set.find(b"--abc--zz--", 0), Some((2, 4)), "ab before abc");
        assert_eq!(
            set.find(b"--abc--zz--", 4),
            Some((7, 9)),
            "the next string, past the first"
        );
        assert_eq!(set.find(b"--abc--zz--", 9), None, "nothing left to find");
        assert_eq!(
            set.find(b"axyc", 0),
            None,
            "a first byte with no string behind it"
        );
        let any = LitSet::new(vec![b"x".to_vec().into(), Vec::new().into()]).expect("set");
        assert_eq!(
            any.find(b"qr", 1),
            Some((1, 1)),
            "an empty string is found at every position"
        );
    }

    /// The two ways of searching the same run — the string set in front of the judge, and
    /// the judge alone — must select the same lines. Several plain patterns is the case
    /// `grep-2` lost; `-i`, `-w` and `-x` are in the list because they are refused the set,
    /// and `a|` because its set is empty of strings.
    #[test]
    fn several_plain_strings_select_the_same_lines_whichever_way_they_are_searched() {
        let cases: &[(&[&str], &[&[u8]])] = &[
            (&["-E"], &[b"a|b"]),
            (&["-E"], &[b"ab|xyz"]),
            (&["-E"], &[b"a|"]),
            (&["-F"], &[b"a", b"bc"]),
            (&["-F"], &[b"A", b"bc"]),
            (&["-F", "-i"], &[b"a", b"bc"]),
            (&["-w"], &[b"a|b"]),
            (&["-x"], &[b"a|b"]),
            (&[], &[b"a\\|b"]),
        ];
        let texts: &[&[u8]] = &[
            b"a\nb",
            b"ax\nby\nq",
            b"ab\nxyz\nabxyz",
            b"q\na\nbc\n\nA",
            b"abc\n\xc3\xa9a",
            b"a",
        ];
        for (opts, pats) in cases {
            let e = engine_for(opts, pats);
            for t in texts {
                assert_eq!(
                    select(&e, t, false),
                    select(&e, t, true),
                    "{opts:?} {pats:?} over {t:?}"
                );
            }
        }
    }
}
