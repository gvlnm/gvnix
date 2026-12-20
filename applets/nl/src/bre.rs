//! A POSIX **basic** regular expression, as glibc's `regcomp` reads one.
//!
//! Fresh code (08 §1.1 approach 4, recorded in `UPSTREAM.md`): upstream's
//! `NumberingStyle::TryFrom` hands the `pBRE` text straight to `regex`, which is not what
//! GNU does. Measured with `cargo xtask gnu-run nl -- -b '<style>'`:
//!
//! | style | pinned GNU | `regex` without a translator |
//! |---|---|---|
//! | `p*x` | matches the line `*x` (a leading `*` is a literal) | compile error |
//! | `p\(a\)*` | matches every line (a group, starred) | `\(` is a literal `(` |
//! | `pa\{2\}` | matches `aa` only | `{2}` is a literal |
//! | `px\|y` | matches `x` or `y` (GNU's BRE alternation) | `|` is a literal in BRE |
//! | `p[[:alpha:]]` | matches `a` | `p[a-\]]`, `p[]]`, `p[!a]` differ |
//! | `p\{x\}` | `Invalid content of \{\}` | an invalid repetition, silently |
//!
//! The pinned reference compiles with
//! `RE_SYNTAX_POSIX_BASIC & !RE_CONTEXT_INVALID_DUP & !RE_NO_EMPTY_RANGES`
//! (`nl.c`'s `build_def_syntax`), in `C.UTF-8`, which is the syntax translated here:
//! `*`, `\+`, `\?`, `.`, `\(…\)`, `\|`, `\{m,n\}`, `^`, `$`, `` \` ``, `\'`, `\<`, `\>`,
//! back-references, bracket expressions with `[:class:]`, `[.el.]` and `[=el=]`, and
//! GNU's escapes `\w \W \s \S \b \B`. A repetition with nothing to repeat is ordinary
//! text (that is what `!RE_CONTEXT_INVALID_DUP` buys: `-b 'p\+'` looks for a `+`), and an
//! empty bracket range like `[z-a]` is valid and matches nothing
//! (`!RE_NO_EMPTY_RANGES`).
//!
//! **Two engines over one parse tree.** Most patterns are handed to `regex` as a
//! translation, which runs in time linear in the line. A pattern containing a
//! back-reference cannot be translated — `regex` has no back-references, and re-using the
//! referenced group's *pattern* is only exact when that group can match one text (the
//! review measured `^\(.\)y\1$` on `xyx`/`xyy`: GNU numbers one line, the translation
//! numbers both). For those the matcher in this file walks the tree with backtracking and
//! tries every way a group can match. `nl` only asks whether a line matches, so
//! leftmost-first versus leftmost-longest does not matter to either engine.
//!
//! Two bounds keep a hostile pattern from costing more than a line (08 §2), and both are
//! listed in `NOTES.md`: a pattern nested deeper than `MAX_NESTING` groups is refused
//! (glibc itself segfaults around 20 000, and a Rust stack overflow is an abort, not an
//! error), and one line's search is limited to `SEARCH_STEPS` machine steps over a stack of
//! at most `MAX_FRAMES` frames. **Neither may change an answer silently**: past either one
//! the line's answer is unknown, and the caller reports `nl.c`'s own message for a failed
//! `re_search` — `error in regular expression search` — instead of "no match". The matcher
//! keeps its own backtrack stack (`Frame`), so a starred group over a long line costs heap,
//! not Rust stack: `MAX_FRAMES` bounds memory, and nothing in the matcher recurses per
//! repetition.
//!
//! The error text is glibc's `regerror` string, because that is what GNU `nl` prints
//! (`nl: Unmatched ( or \(`, `nl: Invalid range end`, `nl: Regular expression too big`).

use gvnix_applet_api::prelude::regex;

/// glibc's `regerror` texts that `nl` can produce. Measured against the pinned binary.
const E_BADPAT: &str = "Invalid regular expression";
const E_TRAILING_BACKSLASH: &str = "Trailing backslash";
const E_UNMATCHED_PAREN: &str = "Unmatched ( or \\(";
const E_UNMATCHED_CLOSE: &str = "Unmatched ) or \\)";
const E_UNMATCHED_BRACE: &str = "Unmatched \\{";
const E_BAD_BRACE_CONTENT: &str = "Invalid content of \\{\\}";
const E_UNMATCHED_BRACKET: &str = "Unmatched [, [^, [:, [., or [=";
const E_BAD_CLASS_NAME: &str = "Invalid character class name";
const E_INVALID_RANGE_END: &str = "Invalid range end";
const E_INVALID_COLLATING: &str = "Invalid collation character";
const E_BAD_BACKREF: &str = "Invalid back reference";
const E_TOO_BIG: &str = "Regular expression too big";

/// glibc's `RE_DUP_MAX`. A bound above it is not an invalid interval but a pattern too
/// big for the engine (`-b 'pa\{32768\}'` → `Regular expression too big`; measured).
const RE_DUP_MAX: u32 = 32767;

/// How deeply `\(` may nest. The reference handles 1000 and segfaults (SIGSEGV) around
/// 20 000; our parser, translation and matcher all recurse per level, and an applet must
/// not abort the process, so the limit is ours to set (`../NOTES.md`).
const MAX_NESTING: usize = 200;

/// Above this nesting the pattern is matched from the tree rather than translated: the
/// crate's own compiler recurses per group and is not what decides what a valid BRE is.
const TRANSLATE_MAX_NESTING: usize = 50;

/// How many steps one line's search may take, and how deep its frame stack may get.
/// Neither may change an answer: past either one the search reports `SearchLimit` and `nl`
/// prints `nl.c`'s own message for a failed `re_search`, exit 1.
///
/// The numbers are measured, in `../NOTES.md` ("Styles and POSIX BRE"). Cost per step in
/// the release binary: 181.1 M steps in 0.73 s and 261.5 M in 2.02 s, so ~5 ns a step and
/// this step budget is ~0.1 s of search for one line. What the reference can do in about a
/// second costs far fewer steps than this: its slowest shape that finishes inside a second
/// (three `\(.*\)` groups plus their references on an 81-character line) costs 580 000
/// steps here, and on the next size up the reference passes 10 s where we need 4.3 M.
/// Every back-reference pattern the review measured needs at most 42 000 steps.
///
/// `MAX_FRAMES` is the memory bound, and a frame is only 56 bytes (`sizes_of_the_matcher`
/// measures the three tables): at 100 000 frames the stack, the continuation chain and the
/// capture undo log together stay near 10 MiB, inside the 64 MiB G9 allows a
/// `bounded_memory` applet to grow by, on top of the line itself.
const SEARCH_STEPS: u64 = 20_000_000;
const MAX_FRAMES: usize = 100_000;

/// glibc resolves a class name through the locale's character classification, and the
/// reference runs in a UTF-8 locale, so `[[:alpha:]]` covers `é` there. The crate's own
/// `[:alpha:]` is ASCII-only, hence this table. `graph` and `print` are approximated:
/// inside a bracket a class is a union, so "printable and not a space" can only be
/// written as one of its halves. `word` and `space` are the classes behind `\w`/`\s`.
fn class_translation(name: &str) -> Option<&'static str> {
    Some(match name {
        "alnum" => "\\p{Alphanumeric}",
        "alpha" => "\\p{Alphabetic}",
        "blank" => "\\t\\p{Zs}",
        "cntrl" => "\\p{Control}",
        "digit" => "\\p{Nd}",
        "graph" => "\\P{White_Space}",
        "lower" => "\\p{Lowercase}",
        "print" => "\\P{Control}",
        "punct" => "\\p{Punctuation}",
        "space" => "\\p{White_Space}",
        "upper" => "\\p{Uppercase}",
        "xdigit" => "0-9A-Fa-f",
        "word" => "\\w",
        "spacec" => "\\s",
        _ => return None,
    })
}

/// One decoded character of the pattern, or one byte that is not valid UTF-8. The pinned
/// reference compiles patterns in a multibyte locale (`.` matches a character, `.{2}` two
/// of them), so a valid UTF-8 pattern is read as characters and each invalid byte stays a
/// byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Ch(char),
    Byte(u8),
}

impl Item {
    /// The character this item classifies as: a non-UTF-8 byte classifies as itself, which
    /// is what glibc makes of an invalid byte in a `char`-typed string.
    fn as_char(self) -> char {
        match self {
            Item::Ch(c) => c,
            Item::Byte(b) => char::from(b),
        }
    }
}

// ---------------------------------------------------------------- the parse tree

#[derive(Clone, Debug)]
enum Node {
    /// Matches nothing at all; only an empty group produces one.
    Empty,
    Ch(Item),
    /// `.` — one character (or one invalid byte).
    Any,
    Set(Set),
    Anch(Anch),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        min: u32,
        max: Option<u32>,
        node: Box<Node>,
    },
    Group {
        n: usize,
        node: Box<Node>,
    },
    /// `\1` … `\9`.
    BackRef(usize),
}

#[derive(Clone, Copy, Debug)]
enum Anch {
    /// `^` at the start of a branch.
    LineStart,
    /// `$` at the end of a branch.
    LineEnd,
    /// `` \` `` and `\'`: the ends of the buffer, always anchors.
    BufStart,
    BufEnd,
    /// `\<`, `\>`: a word begins or ends here.
    WordStart,
    WordEnd,
    /// `\b`, `\B`.
    WordBoundary,
    NotWordBoundary,
}

#[derive(Clone, Debug)]
struct Set {
    negated: bool,
    elems: Vec<SetElem>,
}

#[derive(Clone, Copy, Debug)]
enum SetElem {
    Ch(Item),
    /// `x-y`. An inverted range is kept: with `!RE_NO_EMPTY_RANGES` it is valid and
    /// matches nothing (`-b 'p[z-a]'` numbers nothing at all).
    Range(Item, Item),
    /// `[:alpha:]` and friends, and the classes behind `\w`, `\W`, `\s`, `\S`.
    Class(&'static str),
}

impl Set {
    /// A one-element set, as `\w` and friends are represented.
    fn class(name: &'static str, negated: bool) -> Node {
        Node::Set(Set {
            negated,
            elems: vec![SetElem::Class(name)],
        })
    }

    fn matches(&self, it: Item) -> bool {
        let hit = self.elems.iter().any(|e| e.contains(it));
        if self.negated { !hit } else { hit }
    }
}

impl SetElem {
    fn contains(self, it: Item) -> bool {
        match self {
            SetElem::Ch(x) => x == it,
            SetElem::Range(lo, hi) => {
                char_order(lo) <= char_order(it) && char_order(it) <= char_order(hi)
            }
            SetElem::Class(name) => in_class(name, it),
        }
    }
}

/// The class names this file knows, in one list so the matcher and the translation cannot
/// drift apart.
const CLASS_NAMES: [&str; 14] = [
    "alnum", "alpha", "blank", "cntrl", "digit", "graph", "lower", "print", "punct", "space",
    "upper", "xdigit", "word", "spacec",
];

/// Whether `it` is in the named class. The answer comes from the **same** `regex` text the
/// translation emits (one anchored regex per class, built once), so the two engines cannot
/// disagree about what `[[:alpha:]]` or `\w` covers in the reference's locale.
fn in_class(name: &str, it: Item) -> bool {
    static CACHE: std::sync::OnceLock<Vec<Option<regex::bytes::Regex>>> =
        std::sync::OnceLock::new();
    let Some(idx) = CLASS_NAMES.iter().position(|n| *n == name) else {
        return false;
    };
    let table = CACHE.get_or_init(|| {
        CLASS_NAMES
            .iter()
            .map(|n| {
                class_translation(n)
                    .and_then(|t| regex::bytes::Regex::new(&format!("^(?:[{t}])$")).ok())
            })
            .collect()
    });
    let Some(re) = table[idx].as_ref() else {
        return false;
    };
    let mut buf = [0u8; 4];
    let n = item_bytes(it, &mut buf);
    re.is_match(&buf[..n])
}

/// The bytes of one item, written into `buf`; returns how many.
fn item_bytes(it: Item, buf: &mut [u8; 4]) -> usize {
    match it {
        Item::Ch(c) => c.encode_utf8(buf).len(),
        Item::Byte(b) => {
            buf[0] = b;
            1
        }
    }
}

// ---------------------------------------------------------------- the compiled pattern

/// A compiled BRE. `nl` uses only `is_match`, on one line at a time.
#[derive(Clone, Debug)]
pub struct Bre {
    /// The `regex` translation: every pattern without a back-reference.
    fast: Option<regex::bytes::Regex>,
    /// The tree: only the patterns the translation cannot express.
    tree: Option<Box<Node>>,
    n_groups: usize,
}

impl Bre {
    /// Whether the pattern matches this line. `Err` means the search hit one of this
    /// file's two bounds: the line's answer is unknown, not "no".
    pub fn is_match(&self, line: &[u8]) -> Result<bool, SearchLimit> {
        if let Some(re) = &self.fast {
            return Ok(re.is_match(line));
        }
        let subject = decode(line);
        let Some(node) = &self.tree else {
            return Ok(true);
        };
        search(node, self.n_groups, &subject)
    }
}

/// Compiles `pattern` as a POSIX BRE. `Err` carries glibc's message.
pub fn compile(pattern: &[u8]) -> Result<Bre, String> {
    let parsed = parse(pattern)?;
    // The translation is the fast route and the tree the exact one; a back-reference has
    // no translation, and a deeply nested pattern is not worth the crate's own recursion.
    if has_backref(&parsed) || tree_depth(&parsed) > TRANSLATE_MAX_NESTING {
        let n_groups = count_groups(&parsed);
        Ok(Bre {
            fast: None,
            tree: Some(Box::new(parsed)),
            n_groups,
        })
    } else {
        let text = render(&parsed);
        match regex::bytes::Regex::new(&text) {
            Ok(re) => Ok(Bre {
                fast: Some(re),
                tree: None,
                n_groups: 0,
            }),
            // the crate refusing its own output is never the reference's error: match the
            // tree instead of reporting `Invalid regular expression`
            Err(_) => {
                let n_groups = count_groups(&parsed);
                Ok(Bre {
                    fast: None,
                    tree: Some(Box::new(parsed)),
                    n_groups,
                })
            }
        }
    }
}

/// The tree a pattern produces (kept separate so the tests can look at either stage).
fn parse(pattern: &[u8]) -> Result<Node, String> {
    let src = decode(pattern);
    let mut p = Parser {
        items: &src,
        pos: 0,
        closed: 0,
        opened: 0,
        depth: 0,
    };
    let node = p.alt()?;
    if p.pos < src.len() {
        // the only way to stop early is a `\)` with no `\(`
        return Err(E_UNMATCHED_CLOSE.to_string());
    }
    Ok(node)
}

struct Parser<'a> {
    items: &'a [Item],
    pos: usize,
    /// Which groups may be referenced here: those whose `\)` has been read. A group that is
    /// still open is not on this list (measured: `\(a\1\)` and `\(a\(b\)\1\)` are both
    /// `Invalid back reference`), and neither is one closed by another alternative.
    closed: u32,
    /// The groups whose `\(` has been read, which is what numbers them.
    opened: usize,
    /// Open `\(` frames, for `MAX_NESTING`.
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<Item> {
        self.items.get(self.pos).copied()
    }

    fn at(&self, k: usize) -> Option<Item> {
        self.items.get(self.pos + k).copied()
    }

    fn bump(&mut self) -> Option<Item> {
        let it = self.peek();
        if it.is_some() {
            self.pos += 1;
        }
        it
    }

    /// Reads an alternation: one or more branches separated by `\|`.
    fn alt(&mut self) -> Result<Node, String> {
        // Which groups a branch may refer back to is what was closed *before the
        // alternation*, not what a sibling closed: `\(a\)\|\1` and `\(a\)\1\|\1` are both
        // `Invalid back reference` (measured). But when the alternation has **ended**, the
        // groups closed in any of its branches are visible again — glibc's `parse_reg_exp`
        // keeps the union across the branches, so `^\(\(a\)\|b\)\2$` and `\(a\|\(b\)\)\2`
        // compile (measured: they number `aa` and `bb`). A reference to a group whose branch
        // was not taken is then simply unset, and an unset reference fails to match; it is
        // not an error.
        let before = self.closed;
        let mut completed = before;
        let mut branches = Vec::new();
        loop {
            self.closed = before;
            branches.push(self.concat()?);
            completed |= self.closed;
            if matches!(
                (self.peek(), self.at(1)),
                (Some(Item::Ch('\\')), Some(Item::Ch('|')))
            ) {
                self.pos += 2;
            } else {
                break;
            }
        }
        self.closed = completed;
        if branches.len() == 1 {
            Ok(branches.remove(0))
        } else {
            Ok(Node::Alt(branches))
        }
    }

    /// Reads one branch: a sequence of pieces, ending at `\|`, `\)` or the end.
    fn concat(&mut self) -> Result<Node, String> {
        let mut pieces: Vec<Node> = Vec::new();
        while let Some(it) = self.peek() {
            if it == Item::Ch('\\') {
                match self.at(1) {
                    Some(Item::Ch('|')) | Some(Item::Ch(')')) => break,
                    None => return Err(E_TRAILING_BACKSLASH.to_string()),
                    _ => {
                        self.escape(&mut pieces)?;
                        continue;
                    }
                }
            }
            match it {
                Item::Ch('.') => {
                    self.pos += 1;
                    pieces.push(Node::Any);
                }
                Item::Ch('*') => {
                    self.pos += 1;
                    // `*` repeats the previous atom; with nothing to repeat it is ordinary
                    // text (glibc: `-b 'p*x'` looks for the line `*x`)
                    match last_repeatable(&mut pieces) {
                        Some(node) => push_repeat(&mut pieces, node, 0, None),
                        None => pieces.push(Node::Ch(Item::Ch('*'))),
                    }
                }
                Item::Ch('^') => {
                    self.pos += 1;
                    if pieces.is_empty() {
                        pieces.push(Node::Anch(Anch::LineStart));
                    } else {
                        pieces.push(Node::Ch(Item::Ch('^')));
                    }
                }
                Item::Ch('$') => {
                    self.pos += 1;
                    if self.at_branch_end() {
                        pieces.push(Node::Anch(Anch::LineEnd));
                    } else {
                        pieces.push(Node::Ch(Item::Ch('$')));
                    }
                }
                Item::Ch('[') => {
                    self.pos += 1;
                    pieces.push(Node::Set(self.bracket()?));
                }
                Item::Ch(c) => {
                    self.pos += 1;
                    pieces.push(Node::Ch(Item::Ch(c)));
                }
                Item::Byte(b) => {
                    self.pos += 1;
                    pieces.push(Node::Ch(Item::Byte(b)));
                }
            }
        }
        Ok(concat(pieces))
    }

    /// `$` anchors when it ends the RE, a subexpression, or an alternative.
    fn at_branch_end(&self) -> bool {
        match self.peek() {
            None => true,
            Some(Item::Ch('\\')) => matches!(self.at(1), Some(Item::Ch(')') | Item::Ch('|'))),
            _ => false,
        }
    }

    /// Reads a `\`-escape: an operator, an anchor, a back-reference, or a quoted byte.
    fn escape(&mut self, pieces: &mut Vec<Node>) -> Result<(), String> {
        self.pos += 1; // the backslash
        let Some(it) = self.peek() else {
            return Err(E_TRAILING_BACKSLASH.to_string());
        };
        self.pos += 1;
        let Item::Ch(c) = it else {
            // `\<byte>`: glibc has no escape for a non-UTF-8 byte
            return Err(E_TRAILING_BACKSLASH.to_string());
        };
        match c {
            '(' => {
                self.depth += 1;
                if self.depth > MAX_NESTING {
                    return Err(E_BADPAT.to_string());
                }
                // a group is numbered where it opens, but it may only be *referenced*
                // once it has closed (measured: `\(a\1\)` and `\(a\(b\)\1\)` are both
                // `Invalid back reference`)
                self.opened += 1;
                let n = self.opened;
                let inner = self.alt()?;
                if !matches!(
                    (self.peek(), self.at(1)),
                    (Some(Item::Ch('\\')), Some(Item::Ch(')')))
                ) {
                    return Err(E_UNMATCHED_PAREN.to_string());
                }
                self.pos += 2;
                self.depth -= 1;
                // only `\1` … `\9` can name a group, so the set of referable ones is
                // small; a group numbered past that is recorded as unreferenceable
                if n < u32::BITS as usize {
                    self.closed |= 1 << n;
                }
                pieces.push(Node::Group {
                    n,
                    node: Box::new(inner),
                });
            }
            ')' => {
                // a `\)` that closes nothing: the branch it is in returns to `parse`,
                // which reports it
                return Err(E_UNMATCHED_CLOSE.to_string());
            }
            // `\|` never reaches here: `concat` stops at it and `alt` reads it
            '{' => self.interval(pieces)?,
            '+' | '?' => {
                let (min, max) = if c == '+' { (1, None) } else { (0, Some(1)) };
                match last_repeatable(pieces) {
                    Some(node) => push_repeat(pieces, node, min, max),
                    // nothing to repeat: `\+` and `\?` are the characters themselves (the
                    // reference does not set RE_CONTEXT_INVALID_DUP)
                    None => pieces.push(Node::Ch(Item::Ch(c))),
                }
            }
            '*' | '.' | '[' | ']' | '^' | '$' | '\\' | '}' => {
                pieces.push(Node::Ch(Item::Ch(c)));
            }
            '`' => pieces.push(Node::Anch(Anch::BufStart)),
            '\'' => pieces.push(Node::Anch(Anch::BufEnd)),
            '<' => pieces.push(Node::Anch(Anch::WordStart)),
            '>' => pieces.push(Node::Anch(Anch::WordEnd)),
            'b' => pieces.push(Node::Anch(Anch::WordBoundary)),
            'B' => pieces.push(Node::Anch(Anch::NotWordBoundary)),
            'w' => pieces.push(Set::class("word", false)),
            'W' => pieces.push(Set::class("word", true)),
            's' => pieces.push(Set::class("spacec", false)),
            'S' => pieces.push(Set::class("spacec", true)),
            d if d.is_ascii_digit() && d != '0' => {
                let n = (d as u8 - b'0') as usize;
                if self.closed & (1 << n) == 0 {
                    return Err(E_BAD_BACKREF.to_string());
                }
                pieces.push(Node::BackRef(n));
            }
            other => {
                // glibc: a backslash before an ordinary character quotes it (`\d` is `d`,
                // `\0` is `0`)
                pieces.push(Node::Ch(Item::Ch(other)));
            }
        }
        Ok(())
    }

    /// `\{m\}`, `\{m,\}`, `\{,n\}`, `\{m,n\}` applied to the previous atom.
    ///
    /// With nothing to repeat the whole thing is ordinary text, and so is the `\{` itself
    /// (measured: `-b 'p\{2\}'` looks for `{2}`, `-b 'p\{'` for `{`, `-b 'p\{x'` for
    /// `{x`). With an atom, glibc's errors apply: an unclosed `\{` is `Unmatched \{`, a
    /// malformed bound is `Invalid content of \{\}`, and a bound above `RE_DUP_MAX` is
    /// `Regular expression too big`.
    fn interval(&mut self, pieces: &mut Vec<Node>) -> Result<(), String> {
        let after = self.pos; // just past `\{`
        let atom = last_repeatable(pieces);
        let Some(close) = find_brace(self.items, after) else {
            if atom.is_some() {
                return Err(E_UNMATCHED_BRACE.to_string());
            }
            pieces.push(Node::Ch(Item::Ch('{')));
            return Ok(());
        };
        let spec = &self.items[after..close];
        match interval_bounds(spec) {
            Bounds::Bad => {
                if atom.is_some() {
                    return Err(E_BAD_BRACE_CONTENT.to_string());
                }
                pieces.push(Node::Ch(Item::Ch('{')));
                Ok(())
            }
            Bounds::TooBig if atom.is_some() => Err(E_TOO_BIG.to_string()),
            Bounds::TooBig => {
                pieces.push(Node::Ch(Item::Ch('{')));
                Ok(())
            }
            Bounds::Ok(min, max) => {
                let Some(atom) = atom else {
                    pieces.push(Node::Ch(Item::Ch('{')));
                    return Ok(());
                };
                if max.is_some_and(|m| m < min) {
                    // measured: `a\{2,1\}` is `Invalid content of \{\}`
                    return Err(E_BAD_BRACE_CONTENT.to_string());
                }
                self.pos = close + 2; // past the `\}`
                push_repeat(pieces, atom, min, max);
                Ok(())
            }
        }
    }

    /// Reads a bracket expression (already past `[`) and returns its set. Inside a bracket
    /// glibc takes a backslash literally (POSIX), so `[a\]b]` is the set `a`, `\`, closed
    /// by that `]`, followed by the text `b]`.
    fn bracket(&mut self) -> Result<Set, String> {
        let negated = match self.peek() {
            Some(Item::Ch('^')) | Some(Item::Ch('!')) => {
                self.pos += 1;
                true
            }
            _ => false,
        };
        let mut elems: Vec<SetElem> = Vec::new();
        let mut first = true;
        loop {
            let Some(it) = self.peek() else {
                // glibc tells the two apart: a `[` that ends the RE is a bad pattern, an
                // unterminated one is an unmatched bracket (`-b 'p['` vs `-b 'p[a'`)
                if elems.is_empty() && first {
                    return Err(E_BADPAT.to_string());
                }
                return Err(E_UNMATCHED_BRACKET.to_string());
            };
            if !first && matches!(it, Item::Ch(']')) {
                self.pos += 1;
                break;
            }
            first = false;
            let lo = self.bracket_elem()?;
            // a range `x-y`, but not when the `-` is the last thing before `]`
            let dash_range = matches!(self.peek(), Some(Item::Ch('-')))
                && matches!(self.at(1), Some(hi) if hi != Item::Ch(']'));
            if dash_range {
                self.pos += 1; // the `-`
                let hi = self.bracket_elem()?;
                match (lo, hi) {
                    (SetElem::Ch(lo), SetElem::Ch(hi)) => elems.push(SetElem::Range(lo, hi)),
                    // a class cannot be an endpoint of a range (measured: `[a-[:alpha:]]`
                    // and `[[:alpha:]-z]` are both `Invalid range end`)
                    _ => return Err(E_INVALID_RANGE_END.to_string()),
                }
            } else {
                elems.push(lo);
            }
        }
        if elems.is_empty() {
            // `[]` / `[^]`: glibc reports an unmatched bracket
            return Err(Self::err(E_UNMATCHED_BRACKET));
        }
        Ok(Set { negated, elems })
    }

    /// One element of a bracket: a named class, a collating element, an equivalence class,
    /// or a single character (a backslash counts as one, POSIX).
    fn bracket_elem(&mut self) -> Result<SetElem, String> {
        if let Some(Item::Ch('[')) = self.peek()
            && let Some(kind) = self.peek_tag()
        {
            let name = self.take_tag(kind);
            return match kind {
                ':' => match class_name(&name) {
                    Some(named) => Ok(SetElem::Class(named)),
                    None => Err(Self::err(E_BAD_CLASS_NAME)),
                },
                // A collating element or equivalence class is one character in the
                // reference's locale, and then it is exactly that character (measured:
                // `[[.a.]-z]` is the range `a-z`, `[=a=]` does not match `é`). More than
                // one character is `Invalid collation character`.
                _ => {
                    let chars: Vec<char> = name.chars().collect();
                    match chars.as_slice() {
                        [] => Err(Self::err(E_UNMATCHED_BRACKET)),
                        [c] => Ok(SetElem::Ch(Item::Ch(*c))),
                        _ => Err(Self::err(E_INVALID_COLLATING)),
                    }
                }
            };
        }
        match self.bump() {
            Some(Item::Ch(c)) => Ok(SetElem::Ch(Item::Ch(c))),
            Some(Item::Byte(b)) => Ok(SetElem::Ch(Item::Byte(b))),
            None => Err(Self::err(E_UNMATCHED_BRACKET)),
        }
    }

    /// `[:`, `[.` or `[=` — a class name or collating element inside a bracket.
    fn peek_tag(&self) -> Option<char> {
        match self.at(1) {
            Some(Item::Ch(c @ (':' | '.' | '='))) => Some(c),
            _ => None,
        }
    }

    /// Reads the name of a `[:name:]`, `[.el.]` or `[=el=]` tag: called with `pos` on the
    /// `[`, it steps over the opening bracket and its `kind` character and stops after the
    /// matching `kind]`.
    fn take_tag(&mut self, kind: char) -> String {
        self.pos += 2; // `[` and the `:` / `.` / `=` that opens the tag
        let mut out = String::new();
        while let Some(it) = self.peek() {
            if let (Item::Ch(c), Some(Item::Ch(']'))) = (it, self.at(1)) {
                self.pos += 2;
                if c == kind {
                    return out;
                }
                out.push(c);
                continue;
            }
            match it {
                Item::Ch(c) => out.push(c),
                Item::Byte(b) => out.push(char::from(b)),
            }
            self.pos += 1;
        }
        out
    }

    fn err(e: &str) -> String {
        e.to_string()
    }
}

/// The bounds of an interval's contents, as glibc reads them: `\{,\}` is `{0,}` (a
/// missing bound is 0 or unbounded), anything that is not digits and at most one comma is
/// not an interval at all, and a number above `RE_DUP_MAX` is too big.
enum Bounds {
    Bad,
    TooBig,
    Ok(u32, Option<u32>),
}

fn interval_bounds(spec: &[Item]) -> Bounds {
    let mut lo: u32 = 0;
    let mut hi: Option<u32> = None;
    let mut comma = false;
    for it in spec {
        let Item::Ch(c) = it else {
            return Bounds::Bad;
        };
        match c {
            ',' if !comma => comma = true,
            d if d.is_ascii_digit() => {
                let digit = *d as u32 - '0' as u32;
                // saturating, so a digit string of any length costs time and no memory
                let add = |v: &mut u32| *v = v.saturating_mul(10).saturating_add(digit);
                if comma {
                    add(hi.get_or_insert(0));
                } else {
                    add(&mut lo);
                }
                if lo > RE_DUP_MAX || hi.is_some_and(|h| h > RE_DUP_MAX) {
                    return Bounds::TooBig;
                }
            }
            _ => return Bounds::Bad,
        }
    }
    if comma {
        // `\{m,\}` is unbounded above; `\{,n\}` starts at 0 (GNU's extension); `\{,\}` is
        // `{0,}`, which is what the reference treats as an interval (measured).
        Bounds::Ok(lo, hi)
    } else if spec.is_empty() {
        Bounds::Bad
    } else {
        Bounds::Ok(lo, Some(lo))
    }
}

/// The atom a repetition operator would apply to: the last piece, unless there is none or
/// it is an anchor (`^*` looks for a `*`, and `\{2\}` after an anchor is the text `{2}`).
fn last_repeatable(pieces: &mut Vec<Node>) -> Option<Node> {
    match pieces.last() {
        None | Some(Node::Anch(_)) => None,
        _ => pieces.pop(),
    }
}

fn push_repeat(pieces: &mut Vec<Node>, node: Node, min: u32, max: Option<u32>) {
    pieces.push(Node::Repeat {
        min,
        max,
        node: Box::new(node),
    });
}

fn concat(mut pieces: Vec<Node>) -> Node {
    match pieces.len() {
        0 => Node::Empty,
        1 => pieces.remove(0),
        _ => Node::Concat(pieces),
    }
}

fn has_backref(node: &Node) -> bool {
    match node {
        Node::BackRef(_) => true,
        Node::Group { node, .. } | Node::Repeat { node, .. } => has_backref(node),
        Node::Concat(parts) | Node::Alt(parts) => parts.iter().any(has_backref),
        _ => false,
    }
}

fn count_groups(node: &Node) -> usize {
    match node {
        Node::Group { node, .. } => count_groups(node) + 1,
        Node::Repeat { node, .. } => count_groups(node),
        Node::Concat(parts) | Node::Alt(parts) => parts.iter().map(count_groups).sum(),
        _ => 0,
    }
}

/// How deeply the tree nests, which is what the two recursive routes are priced by.
fn tree_depth(node: &Node) -> usize {
    match node {
        Node::Group { node, .. } | Node::Repeat { node, .. } => tree_depth(node) + 1,
        Node::Concat(parts) | Node::Alt(parts) => parts.iter().map(tree_depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// The name of a `[:name:]` class as one of ours, so the rest of the code only ever sees
/// a `&'static str` from `CLASS_NAMES`.
fn class_name(name: &str) -> Option<&'static str> {
    CLASS_NAMES.iter().find(|n| **n == name).copied()
}

/// Runs the tree matcher over one line at a chosen budget, and reports the answer, the
/// steps it cost, and the deepest its frame stack got. This is how `SEARCH_STEPS` and
/// `MAX_FRAMES` were picked and how `../NOTES.md` quotes them; `None` for a pattern that
/// does not take the tree path (no back-reference: the `regex` translation has no budget
/// of ours).
#[cfg(test)]
fn measured(pattern: &str, line: &[u8], budget: u64) -> Option<(bool, u64, usize)> {
    let node = parse(pattern.as_bytes()).ok()?;
    if !has_backref(&node) {
        return None;
    }
    let subject = decode(line);
    let mut m = Matcher::new(&subject, count_groups(&node), budget);
    let ok = m.match_any(&node).ok()?;
    Some((ok, budget - m.steps, m.peak))
}

/// The tree matcher, forced, for any pattern — including one with no back-reference, which
/// `compile` would hand to the translation instead. That is what lets the two engines be
/// cross-checked against each other (`../NOTES.md`); `None` for a pattern that is not
/// valid BRE syntax, and for one whose search runs out of budget.
#[cfg(test)]
fn tree_is_match(pattern: &str, line: &[u8]) -> Option<bool> {
    let node = parse(pattern.as_bytes()).ok()?;
    let subject = decode(line);
    search(&node, count_groups(&node), &subject).ok()
}

/// The text each group was bound to at the moment the tree matcher accepted `line`, in
/// group order — the **witness** that an answer is a reading of the pattern and not an
/// accident of the search. Used to write down the assignments in `../NOTES.md`, where the
/// reference misses a match that exists. Empty for a line it does not match; a group that
/// did not take part prints as `<unset>`.
#[cfg(test)]
fn witness(pattern: &str, line: &[u8]) -> Option<Vec<String>> {
    let node = parse(pattern.as_bytes()).ok()?;
    let subject = decode(line);
    let n = count_groups(&node);
    let mut m = Matcher::new(&subject, n, SEARCH_STEPS);
    if !m.match_any(&node).ok()? {
        return Some(Vec::new());
    }
    Some(
        (0..n)
            .map(|slot| match m.captured(slot) {
                None => "<unset>".to_string(),
                Some((from, to)) => subject[from..to]
                    .iter()
                    .map(|it| {
                        let mut buf = [0u8; 4];
                        let len = item_bytes(*it, &mut buf);
                        String::from_utf8_lossy(&buf[..len]).into_owned()
                    })
                    .collect(),
            })
            .collect(),
    )
}

/// The index of the `\` of the first `\}` at or after `from`.
fn find_brace(items: &[Item], from: usize) -> Option<usize> {
    (from..items.len())
        .find(|&k| items[k] == Item::Ch('\\') && items.get(k + 1) == Some(&Item::Ch('}')))
}

/// The order glibc compares bracket endpoints in; a non-UTF-8 byte sorts as its byte.
fn char_order(it: Item) -> u32 {
    match it {
        Item::Ch(c) => c as u32,
        Item::Byte(b) => u32::from(b),
    }
}

/// Decodes a pattern, or a line, into characters, keeping each byte that is not valid
/// UTF-8 apart.
fn decode(text: &[u8]) -> Vec<Item> {
    let mut out = Vec::with_capacity(text.len());
    for chunk in text.utf8_chunks() {
        for c in chunk.valid().chars() {
            out.push(Item::Ch(c));
        }
        for b in chunk.invalid() {
            out.push(Item::Byte(*b));
        }
    }
    out
}

// ---------------------------------------------------------------- the translation

/// A set that can match nothing at all, e.g. the `[z-a]` the reference allows here.
const NEVER: &str = "(?-u:[^\\x00-\\xff])";
/// A set that matches every character: `[^z-a]`.
const EVERY: &str = "(?s:.)";

/// The `regex` text for a tree without back-references. The bracket, escape and anchor
/// forms are the ones the first version of this file produced; the golden and differential
/// suites are what keep them honest.
fn render(node: &Node) -> String {
    match node {
        Node::Empty => String::new(),
        Node::Ch(it) => literal_text(*it),
        Node::Any => ".".to_string(),
        Node::Set(s) => render_set(s),
        Node::Anch(a) => render_anchor(*a).to_string(),
        Node::Concat(parts) => parts.iter().map(render).collect(),
        Node::Alt(branches) => format!(
            "(?:{})",
            branches.iter().map(render).collect::<Vec<_>>().join("|")
        ),
        Node::Repeat { min, max, node } => {
            let atom = render(node);
            let body = if starts_as_atom(&atom) {
                atom
            } else {
                format!("(?:{atom})")
            };
            let quantifier = match (min, max) {
                (0, None) => "*".to_string(),
                (1, None) => "+".to_string(),
                (0, Some(1)) => "?".to_string(),
                (m, None) => format!("{{{m},}}"),
                (m, Some(n)) if n == m => format!("{{{m}}}"),
                (m, Some(n)) => format!("{{{m},{n}}}"),
            };
            format!("{body}{quantifier}")
        }
        Node::Group { node, .. } => format!("({})", render(node)),
        // `compile` only translates a tree it has checked for back-references, so this is
        // not reached; a never-matching atom keeps the function total rather than panicking
        // (04 §7 forbids `unreachable!` in applet code).
        Node::BackRef(_) => NEVER.to_string(),
    }
}

fn render_anchor(a: Anch) -> &'static str {
    match a {
        // `^`/`$` anchor the branch they stand at and `` \` ``/`\'` the buffer; `nl` matches
        // one line at a time, so both are the ends of the input.
        Anch::LineStart | Anch::BufStart => "\\A",
        Anch::LineEnd | Anch::BufEnd => "\\z",
        // The reference's word operators are the two halves of a boundary, not the boundary
        // itself (`-b 'pb\<'` does not match `ab c`); the crate says which half.
        Anch::WordStart => "\\b{start}",
        Anch::WordEnd => "\\b{end}",
        Anch::WordBoundary => "\\b",
        Anch::NotWordBoundary => "\\B",
    }
}

fn render_set(s: &Set) -> String {
    let mut body = String::new();
    for e in &s.elems {
        match *e {
            SetElem::Ch(it) => push_class_char(&mut body, it),
            SetElem::Range(lo, hi) if char_order(lo) <= char_order(hi) => {
                push_class_char(&mut body, lo);
                body.push('-');
                push_class_char(&mut body, hi);
            }
            // an inverted range is valid and matches nothing (module header), so it drops
            // out of the union
            SetElem::Range(..) => {}
            SetElem::Class(name) => {
                if let Some(text) = class_translation(name) {
                    body.push_str(text);
                }
            }
        }
    }
    match (body.is_empty(), s.negated) {
        (true, false) => NEVER.to_string(),
        (true, true) => EVERY.to_string(),
        (false, false) => format!("[{body}]"),
        (false, true) => format!("[^{body}]"),
    }
}

/// True when the crate can put a repetition straight after this atom text.
fn starts_as_atom(text: &str) -> bool {
    text.starts_with('(') || text.starts_with('[')
}

fn literal_text(it: Item) -> String {
    match it {
        Item::Ch(c) if regex_special(c) => format!("\\{c}"),
        Item::Ch(c) => c.to_string(),
        // an invalid UTF-8 byte in the pattern matches that byte (byte mode for one byte)
        Item::Byte(b) => format!("(?-u:\\x{b:02X})"),
    }
}

fn regex_special(c: char) -> bool {
    matches!(
        c,
        '.' | '[' | ']' | '{' | '}' | '(' | ')' | '*' | '+' | '?' | '^' | '$' | '|' | '\\'
    )
}

fn push_class_char(out: &mut String, it: Item) {
    match it {
        Item::Ch(c) => match c {
            // inside a crate class these need quoting; `[` needs none but is quoted anyway
            // to keep the output readable
            '\\' | ']' | '-' | '[' => out.push_str(&format!("\\{c}")),
            other => out.push(other),
        },
        Item::Byte(b) => out.push_str(&format!("(?-u:\\x{b:02X})")),
    }
}

// ---------------------------------------------------------------- the matcher

/// A link in the "what comes next" chain: an index into `Matcher::chain`, `STOP` meaning
/// the pattern itself is finished.
type Chain = usize;
const STOP: Chain = usize::MAX;

#[derive(Clone, Copy)]
enum Link<'a> {
    /// Then match these nodes.
    Rest { nodes: &'a [Node], next: Chain },
    /// Group `n` ended here; remember it, and put back what it replaced on the way out.
    Cap { n: usize, start: usize, next: Chain },
    /// Match `node` at least `min_left` and at most `max_left` more times, then `next`.
    /// `entered_at` is where the previous repetition started, so a body that matches empty
    /// cannot run forever (`\(a*\)*`).
    Rep {
        node: &'a Node,
        min_left: u32,
        max_left: Option<u32>,
        entered_at: usize,
        next: Chain,
    },
}

/// Why one line's search ended without an answer. The caller must not read this as "the
/// line does not match": the answer is unknown, and `nl` says so with the message `nl.c`
/// uses for a `re_search` that fails (`../NOTES.md`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchLimit {
    /// The line took more than `SEARCH_STEPS` steps.
    Steps,
    /// The search needed more than `MAX_FRAMES` frames — more memory than this file may
    /// hold for one line.
    Frames,
}

/// Does the pattern match anywhere in `subject`? Every start position is tried, and a group
/// may take any of its possible texts — that is what a back-reference means, and it is why
/// this file does not translate `\1` into the group's own pattern.
fn search(root: &Node, n_groups: usize, subject: &[Item]) -> Result<bool, SearchLimit> {
    Matcher::new(subject, n_groups, SEARCH_STEPS).match_any(root)
}

/// A half-done piece of the search: match `nodes[i..]` at `pos`, then run the chain `cont`.
/// `chain_mark`/`undo_mark` say where the two side tables stood when this frame was pushed;
/// dropping the frame takes them back to there, which is what the recursive version did
/// with its own call stack.
#[derive(Clone, Copy)]
struct Goal<'a> {
    nodes: &'a [Node],
    i: usize,
    pos: usize,
    cont: Chain,
    chain_mark: usize,
    undo_mark: usize,
}

/// One entry of the machine's stack — the stack on the heap that keeps the matcher from
/// costing Rust stack per repetition. `Join` replaces a frame that turned into alternatives:
/// it matches nothing itself, it is popped once all of them have failed and undone their
/// work, and it is what drops the links that frame added.
#[derive(Clone, Copy)]
enum Frame<'a> {
    Work(Goal<'a>),
    Join { chain_mark: usize, undo_mark: usize },
}

/// What one step of the machine decided.
enum Action {
    /// The pattern matched.
    Match,
    /// This branch is impossible; drop the frame.
    Fail,
    /// The frame became alternatives, which are now above it on the stack.
    Branch,
    /// The line is out of steps.
    Limit,
}

/// A node list with nothing in it, for a frame that only has a continuation to run.
const NOTHING: &[Node] = &[];

struct Matcher<'a> {
    subject: &'a [Item],
    bounds: Vec<Option<(usize, usize)>>,
    /// The continuation chain, append-only during one descent and taken back when a frame
    /// is dropped, so its size follows the frame stack rather than the line.
    chain: Vec<Link<'a>>,
    /// Captures to put back when a frame is dropped: `(slot, the bound it replaced)`.
    undo: Vec<(usize, Option<(usize, usize)>)>,
    frames: Vec<Frame<'a>>,
    /// The deepest `frames` has got, which is what `MAX_FRAMES` bounds and the tests of
    /// the bounds report.
    peak: usize,
    steps: u64,
}

impl<'a> Matcher<'a> {
    fn new(subject: &'a [Item], n_groups: usize, steps: u64) -> Self {
        Matcher {
            subject,
            bounds: vec![None; n_groups],
            chain: Vec::new(),
            undo: Vec::new(),
            frames: Vec::new(),
            peak: 0,
            steps,
        }
    }

    /// Tries every start position. The stack is empty and both side tables are back at
    /// their marks when this reports "no", so the next start position starts clean.
    fn match_any(&mut self, root: &'a Node) -> Result<bool, SearchLimit> {
        for start in 0..=self.subject.len() {
            self.push(std::slice::from_ref(root), start, STOP);
            match self.run() {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(limit) => return Err(limit),
            }
        }
        Ok(false)
    }

    /// Pops frames until the stack is empty (no match from any goal on it) or a limit says
    /// otherwise.
    fn run(&mut self) -> Result<bool, SearchLimit> {
        while !self.frames.is_empty() {
            if self.frames.len() > MAX_FRAMES {
                return Err(SearchLimit::Frames);
            }
            let top = self.frames.len() - 1;
            match self.frames[top] {
                Frame::Join {
                    chain_mark,
                    undo_mark,
                } => {
                    self.rollback(chain_mark, undo_mark);
                    self.frames.pop();
                }
                Frame::Work(mut g) => match self.step(&mut g) {
                    Action::Match => return Ok(true),
                    Action::Limit => return Err(SearchLimit::Steps),
                    Action::Fail => {
                        self.rollback(g.chain_mark, g.undo_mark);
                        self.frames.pop();
                    }
                    Action::Branch => {
                        self.frames[top] = Frame::Join {
                            chain_mark: g.chain_mark,
                            undo_mark: g.undo_mark,
                        };
                    }
                },
            }
        }
        Ok(false)
    }

    /// Pushes a goal starting now, so it takes the tables' current marks as its own.
    fn push(&mut self, nodes: &'a [Node], pos: usize, cont: Chain) {
        self.frames.push(Frame::Work(Goal {
            nodes,
            i: 0,
            pos,
            cont,
            chain_mark: self.chain.len(),
            undo_mark: self.undo.len(),
        }));
        self.peak = self.peak.max(self.frames.len());
    }

    fn link(&mut self, l: Link<'a>) -> Chain {
        self.chain.push(l);
        self.chain.len() - 1
    }

    /// Undoes what a frame added: the continuation links it made and the captures it set.
    fn rollback(&mut self, chain_mark: usize, undo_mark: usize) {
        self.chain.truncate(chain_mark);
        // `undo_mark` is a length this vector had, so the records above it are there; the
        // `break` only keeps that a comment rather than a panic (04 §7).
        while self.undo.len() > undo_mark {
            match self.undo.pop() {
                Some((slot, prev)) => self.bounds[slot] = prev,
                None => break,
            }
        }
    }

    /// Advances one frame as far as it goes without a choice — a plain piece, or a
    /// continuation that only says "then match this" — and reports what it decided. Every
    /// node visit and every chain link costs one step, so the budget counts the work.
    fn step(&mut self, g: &mut Goal<'a>) -> Action {
        loop {
            if self.steps == 0 {
                return Action::Limit;
            }
            self.steps -= 1;
            if g.i >= g.nodes.len() {
                if g.cont == STOP {
                    return Action::Match;
                }
                match self.chain[g.cont] {
                    Link::Rest { nodes, next } => {
                        g.nodes = nodes;
                        g.i = 0;
                        g.cont = next;
                        continue;
                    }
                    Link::Cap { n, start, next } => {
                        // group numbers are 1-based, as they are in the pattern and in
                        // glibc's error text, and `bounds` is indexed by them
                        let slot = n - 1;
                        self.undo.push((slot, self.bounds[slot]));
                        self.bounds[slot] = Some((start, g.pos));
                        g.nodes = NOTHING;
                        g.i = 0;
                        g.cont = next;
                        continue;
                    }
                    Link::Rep {
                        node,
                        min_left,
                        max_left,
                        entered_at,
                        next,
                    } => {
                        // Greedy: "one more copy" is pushed last, so it runs first, and
                        // "stop here" is the fallback. `nl` only asks yes or no, so what
                        // matters is that both are tried. A body that matched nothing does
                        // not get to repeat forever (`\(a*\)*`) — but only once the minimum
                        // is met: `^\(b*\)\{2\}\1$` on the empty line needs two *empty*
                        // iterations, so while `min_left` is above zero an empty iteration
                        // is allowed and simply costs one of the remaining required ones.
                        if min_left == 0 {
                            self.push(NOTHING, g.pos, next);
                        }
                        if max_left.is_none_or(|m| m > 0) && (g.pos != entered_at || min_left > 0) {
                            let again = self.link(Link::Rep {
                                node,
                                min_left: min_left.saturating_sub(1),
                                max_left: max_left.map(|m| m - 1),
                                entered_at: g.pos,
                                next,
                            });
                            self.push(std::slice::from_ref(node), g.pos, again);
                        }
                        return Action::Branch;
                    }
                }
            }
            match &g.nodes[g.i] {
                Node::Empty => g.i += 1,
                Node::Ch(it) => {
                    if self.item_at(g.pos) != Some(*it) {
                        return Action::Fail;
                    }
                    g.pos += 1;
                    g.i += 1;
                }
                Node::Any => {
                    if self.item_at(g.pos).is_none() {
                        return Action::Fail;
                    }
                    g.pos += 1;
                    g.i += 1;
                }
                Node::Set(s) => match self.item_at(g.pos) {
                    Some(it) if s.matches(it) => {
                        g.pos += 1;
                        g.i += 1;
                    }
                    _ => return Action::Fail,
                },
                Node::Anch(a) => {
                    if !self.anchor(*a, g.pos) {
                        return Action::Fail;
                    }
                    g.i += 1;
                }
                Node::BackRef(n) => {
                    let Some((from, to)) = self.bounds.get(*n - 1).copied().flatten() else {
                        return Action::Fail;
                    };
                    let len = to - from;
                    if self.subject.get(g.pos..g.pos + len) != Some(&self.subject[from..to]) {
                        return Action::Fail;
                    }
                    g.pos += len;
                    g.i += 1;
                }
                // A sequence, a group and an interval have one way in, so this frame takes
                // their place and chains the rest of this list onto what follows. Only a
                // branch — an alternative, or the repeat/stop choice — needs new frames.
                Node::Concat(parts) => {
                    let next = self.link(Link::Rest {
                        nodes: &g.nodes[g.i + 1..],
                        next: g.cont,
                    });
                    g.nodes = parts;
                    g.i = 0;
                    g.cont = next;
                }
                Node::Alt(branches) => {
                    let next = self.link(Link::Rest {
                        nodes: &g.nodes[g.i + 1..],
                        next: g.cont,
                    });
                    // last pushed runs first, so the branches are tried in order
                    for branch in branches.iter().rev() {
                        self.push(std::slice::from_ref(branch), g.pos, next);
                    }
                    return Action::Branch;
                }
                Node::Group { n, node } => {
                    let after = self.link(Link::Rest {
                        nodes: &g.nodes[g.i + 1..],
                        next: g.cont,
                    });
                    let cap = self.link(Link::Cap {
                        n: *n,
                        start: g.pos,
                        next: after,
                    });
                    g.nodes = std::slice::from_ref(node);
                    g.i = 0;
                    g.cont = cap;
                }
                Node::Repeat { min, max, node } => {
                    // As with the other shapes that take a step, what follows the
                    // repetition **in this node list** goes on the chain first: a
                    // repetition that has finished continues from there, and skipping that
                    // link drops everything after a `*`, `+` or `\{m,n\}` — which is what
                    // made `^\(a\)*\1$` match `b`, because the `\1$` was never reached.
                    let after = self.link(Link::Rest {
                        nodes: &g.nodes[g.i + 1..],
                        next: g.cont,
                    });
                    let rep = self.link(Link::Rep {
                        node,
                        min_left: *min,
                        max_left: *max,
                        entered_at: usize::MAX,
                        next: after,
                    });
                    g.nodes = NOTHING;
                    g.i = 0;
                    g.cont = rep;
                }
            }
        }
    }

    /// The captures this frame set and must put back when it is dropped: `(slot, the bound
    /// it replaced)`.
    #[cfg(test)]
    fn captured(&self, slot: usize) -> Option<(usize, usize)> {
        self.bounds[slot]
    }

    fn item_at(&self, pos: usize) -> Option<Item> {
        self.subject.get(pos).copied()
    }

    fn anchor(&self, a: Anch, pos: usize) -> bool {
        let word_before = pos > 0 && is_word(self.subject[pos - 1]);
        let word_after = self.item_at(pos).is_some_and(is_word);
        match a {
            Anch::LineStart | Anch::BufStart => pos == 0,
            Anch::LineEnd | Anch::BufEnd => pos == self.subject.len(),
            Anch::WordStart => word_after && !word_before,
            Anch::WordEnd => word_before && !word_after,
            Anch::WordBoundary => word_before != word_after,
            Anch::NotWordBoundary => word_before == word_after,
        }
    }
}

/// What the reference treats as a word character: the locale's `isalnum`, plus `_`.
fn is_word(it: Item) -> bool {
    let c = it.as_char();
    c.is_alphanumeric() || c == '_'
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Patterns are written as raw strings below, so a `\1` in a test is the two characters
    /// `\1` in a pattern, exactly what `-b 'p\1'` hands the engine.
    fn m(pattern: &str, line: &str) -> bool {
        match compile(pattern.as_bytes()) {
            Ok(re) => re
                .is_match(line.as_bytes())
                .expect("within the matcher's bounds"),
            Err(e) => panic!("compile {pattern}: {e}"),
        }
    }

    /// The same, for the tests about the two bounds: the answer, or the bound reached.
    fn answer(pattern: &str, line: &str) -> Result<bool, SearchLimit> {
        match compile(pattern.as_bytes()) {
            Ok(re) => re.is_match(line.as_bytes()),
            Err(e) => panic!("compile {pattern}: {e}"),
        }
    }

    fn err(pattern: &str) -> String {
        compile(pattern.as_bytes()).err().unwrap_or_default()
    }

    /// Each expectation below is what the pinned GNU does with `-b pPATTERN` (checked with
    /// `cargo xtask gnu-run nl`), so the engine is checked against the real thing.
    #[test]
    fn plain_text_and_anchors() {
        assert!(m("", "anything"));
        assert!(m("a", "aaa"));
        assert!(!m("a", ""));
        assert!(m("^abc", "abc"));
        assert!(!m("^abc", "xabc"));
        assert!(m("c$", "abc"));
        // `^` and `$` are ordinary characters away from the ends (POSIX BRE)
        assert!(m("a^b", "a^b"));
        assert!(m("a$b", "a$b"));
        assert!(m("^a*$", ""));
        assert!(!m("^a*$", "b"));
    }

    #[test]
    fn dot_and_star_follow_glibc() {
        assert!(m("a.c", "abc"));
        // a leading `*` is a literal star: `-b 'p*x'` matches the line `*x`
        assert!(m("*x", "*x"));
        assert!(!m("*x", "x"));
        // `*` after an anchor is literal too (glibc: `-b 'p^*'` matched nothing on `a`)
        assert!(m("^*", "*"));
        assert!(m("ab*", "a"));
        assert!(m("ab*", "abbb"));
        // an escaped star is a literal one
        assert!(m(r"a\*", "a*"));
        assert!(!m(r"a\*", "aa"));
        // a group can be starred
        assert!(m(r"\(ab\)*c", "ababc"));
        assert!(m(r"\(ab\)*c", "c"));
        // and a repetition can be repeated: the reference does not set
        // RE_CONTEXT_INVALID_DUP, so `a**` is allowed
        assert!(m("a**b", "aaab"));
        // a repetition whose body can match empty does not run forever
        assert!(m(r"\(a*\)*b", "b"));
        assert!(m(r"\(a*\)*b", "aaab"));
    }

    /// `\+` and `\?` are the interval operators of RE_SYNTAX_POSIX_BASIC; with nothing to
    /// repeat they are the characters themselves. Measured with `-b 'pa\+'` and friends.
    #[test]
    fn plus_and_question_are_operators() {
        for line in ["ab", "aab", "abcabc", "a.b"] {
            assert!(m(r"a\+", line), "{line}");
        }
        assert!(!m(r"a\+", "+"));
        assert!(!m(r"a\+", "b"));
        // `a\?b` is "an `a`, or not, and then `b`": any line holding a `b` matches
        for line in ["ab", "b", "aab", "aXb"] {
            assert!(m(r"a\?b", line), "{line}");
        }
        assert!(!m(r"a\?b", "Q"));
        // nothing to repeat: `\+` and `\?` are ordinary characters
        assert!(m(r"\+", "+"));
        assert!(!m(r"\+", "x"));
        assert!(m(r"\?", "?"));
        assert!(!m(r"\?", "x"));
        // after an anchor as well
        assert!(m(r"^\+", "+"));
        assert!(m(r"$\?", "?"));
    }

    /// `` \` `` and `\'` anchor the buffer, and `\<`, `\>` are word **start** and word
    /// **end** — not either half of a boundary. Measured: `-b 'pb\<'` matches neither
    /// `ab c` nor `b x`, while `-b 'pb\b'` matches `ab c`.
    #[test]
    fn buffer_and_word_anchors() {
        assert!(m(r"\`a", "ab"));
        assert!(!m(r"\`a", "xab"));
        assert!(m(r"a\'", "xa"));
        assert!(m(r"a\'", "a"));
        assert!(!m(r"a\'", "ab"));
        assert!(m(r"\<b", "ab b"));
        assert!(!m(r"\<b", "ab"));
        assert!(!m(r"b\<", "ab c"));
        assert!(!m(r"b\<", "b x"));
        assert!(m(r"b\>", "ab c"));
        assert!(m(r"a\>", "xa b"));
        // `>` then `a` asks for a word ending before a word character, which cannot happen
        // — measured, the reference numbers neither `xa` nor `a b` with `-b 'p\>a'`.
        assert!(!m(r"\>a", "xa"));
        assert!(!m(r"\>a", "a b"));
        // `\b` and `\B` are the whole boundary
        assert!(m(r"\bx", "a x"));
        assert!(!m(r"\bx", "ax"));
        assert!(m(r"x\b", "x a"));
        assert!(!m(r"x\b", "xy"));
        assert!(m(r"a\Bb", "ab"));
        assert!(!m(r"a\Bb", "a b"));
    }

    #[test]
    fn groups_intervals_and_alternation() {
        assert!(m(r"\(a\)b", "ab"));
        assert!(m("(a)b", "(a)b")); // unescaped parens are literal in BRE
        assert!(m(r"a\{2\}", "aa"));
        // a BRE is searched for, not matched in full: `a\{2\}` is found inside `aaab`
        assert!(m(r"a\{2\}", "aaab"));
        assert!(!m(r"^a\{2\}$", "aaab"));
        assert!(m(r"a\{2,3\}", "aaa"));
        assert!(m(r"a\{2,\}", "aaaa"));
        assert!(m(r"a\{,2\}", "a")); // GNU's extension
        assert!(m(r"a\{,\}", "x")); // `\{,\}` is `{0,}`, which matches every line
        assert!(m("a{2}", "a{2}")); // an unescaped `{` is a character
        assert!(m(r"x\|y", "y"));
        assert!(!m(r"x\|y", "z"));
        assert!(m(r"\(x\|y\)z", "xz"));
        assert!(m(r"\(\)", "")); // an empty group matches everywhere
    }

    /// What a `\{` means depends on whether there is something to repeat, and every way out
    /// of an interval has its own glibc message. Measured pair by pair.
    #[test]
    fn intervals_have_glibcs_errors() {
        // nothing to repeat: the brace is a character, and so is whatever follows it
        assert!(m(r"\{", "a{2"));
        assert!(m(r"\{2\}", "{2}"));
        assert!(!m(r"\{2\}", "aa"));
        assert!(m(r"\{x\}", "a{x}"));
        assert!(m(r"\{x", "{x"));
        assert!(m(r"\{,\}", "{,}"));
        assert!(!m(r"\{32768\}", "aa"));
        // with an atom, the same shapes are glibc's errors
        assert_eq!(err(r"a\{"), E_UNMATCHED_BRACE);
        assert_eq!(err(r"a\{x"), E_UNMATCHED_BRACE);
        assert_eq!(err(r"a\{x\}"), E_BAD_BRACE_CONTENT);
        assert_eq!(err(r"a\{\}"), E_BAD_BRACE_CONTENT);
        assert_eq!(err(r"a\{,x\}"), E_BAD_BRACE_CONTENT);
        assert_eq!(err(r"a\{2,1\}"), E_BAD_BRACE_CONTENT);
        // RE_DUP_MAX is 32767, and above it the pattern is "too big"
        assert_eq!(err(r"a\{32768\}"), E_TOO_BIG);
        assert_eq!(err(r"a\{0,32768\}"), E_TOO_BIG);
        assert_eq!(err(r"a\{999999999999999\}"), E_TOO_BIG);
        // a bound at the maximum is an ordinary interval (a big one: the engine walks
        // 32767 of them, which is why this test checks the boundary errors and matches a
        // smaller instance of the same shape)
        assert!(m(r"a\{300\}", &"a".repeat(301)));
        assert!(!m(r"a\{300\}", &"a".repeat(299)));
    }

    /// A back-reference is the text its group matched, not the pattern of that group. These
    /// two are the cases the translation got wrong (`../NOTES.md`, `../UPSTREAM.md`).
    #[test]
    fn back_references_match_the_text_not_the_pattern() {
        assert!(m(r"^\(.\)y\1$", "xyx"));
        assert!(!m(r"^\(.\)y\1$", "xyy"));
        assert!(m(r"^\(a*\)b\1$", "aabaa"));
        assert!(!m(r"^\(a*\)b\1$", "aaba"));
        // group 1 could match `a` or `b`, but one match of it has one text
        assert!(m(r"\(a\|b\)\1", "aa"));
        assert!(!m(r"\(a\|b\)\1", "ab"));
        assert!(m(r"\(ab\)\1", "abab"));
        assert!(!m(r"\(ab\)\1", "abac"));
        assert!(m(r"\(a\)\(b\)\2\1", "abba"));
        assert!(!m(r"\(a\)\(b\)\2\1", "abab"));
        // a group may match empty, and then so may its reference
        assert!(m(r"\(\)x\1", "x"));
        assert!(m(r"\(a*\)x\1", "aax"));
        // `.` is one character, so `\(.\)y\1` needs the same character twice
        assert!(m(r"\(.\)y\1", "1y1"));
        assert!(!m(r"\(.\)y\1", "1y2"));
        // a back-reference can be starred, and a group can be referenced twice
        assert!(m(r"\(a\)\1\1", "aaa"));
        assert!(!m(r"\(a\)\1\1", "aa"));
        // a `\(.*\)` that has to cover the whole line: only a doubled line matches
        assert!(m(r"^\(.*\)\1$", "aaaa"));
        assert!(!m(r"^\(.*\)\1$", "aaab"));
        assert!(m(r"^\(.*\)\1$", "abab"));
        assert!(!m(r"^\(.*\)\1$", "ababa"));
    }

    #[test]
    fn back_reference_errors_are_glibcs() {
        assert_eq!(err(r"\9"), E_BAD_BACKREF);
        assert_eq!(err(r"\1\(a\)"), E_BAD_BACKREF);
        // a reference into another alternative, into the group itself, or before it closed
        assert_eq!(err(r"\(a\)\|\1"), E_BAD_BACKREF);
        assert_eq!(err(r"\(a\)\1\|\1"), E_BAD_BACKREF);
        assert_eq!(err(r"\(a\)\|\1\1"), E_BAD_BACKREF);
        assert_eq!(err(r"x\(\(a\)\1\)y\|\2"), E_BAD_BACKREF);
        assert_eq!(err(r"\(a\1\)"), E_BAD_BACKREF);
        assert_eq!(err(r"\(a\(b\)\1\)"), E_BAD_BACKREF);
        assert_eq!(err(r"\(a\)\2"), E_BAD_BACKREF);
        // `\0` is not a reference: it is the character `0`
        assert!(m(r"a\0", "a0"));
        assert!(!m(r"a\0", "a"));
    }

    /// Which groups a reference may name, across an alternation: inside a branch it is what
    /// was closed before the alternation (so `\(a\)\|\1` stays `Invalid back reference`),
    /// but once the alternation has ended glibc keeps the **union** of the groups closed in
    /// its branches (`parse_reg_exp`), and a reference to a group whose branch was not taken
    /// is unset — which fails to match, it is not an error. Every expected set here is what
    /// `nl 9.4` numbers for `aa bb ab b` (the third review round's probes).
    #[test]
    fn a_reference_after_a_closed_alternation_is_valid() {
        let lines = ["aa", "bb", "ab", "b"];
        // group 2 closed in the first branch of `\(a\)\|b`; the reference is after it
        assert_eq!(numbered(r"^\(\(a\)\|b\)\2$", &lines), ["aa"]);
        // the same group, and the alternation itself starred
        assert_eq!(numbered(r"^\(\(a\)\|b\)*\2$", &lines), ["aa"]);
        // group 2 closed in the *second* branch: `bb` is the only line where it took part
        assert_eq!(numbered(r"\(a\|\(b\)\)\2", &lines), ["bb"]);
        // inside another branch of an alternation, it is still glibc's error
        assert_eq!(err(r"\(\(a\)\|b\)\|\2"), E_BAD_BACKREF);
        // and a reference whose group did not take part (the other branch ran) is a plain
        // non-match, not an error: `b` and `bb` match group 1 and leave group 2 unset,
        // which is why only `aa` is numbered above
        assert!(!m(r"^\(\(a\)\|b\)\2$", "b"));
        assert!(!m(r"^\(\(a\)\|b\)\2$", "bb"));
        assert!(m(r"^\(\(a\)\|b\)\2$", "aa"));
    }

    /// An interval that requires repetitions must be able to meet its minimum with **empty**
    /// iterations: on the empty line `^\(b*\)\{2\}\1$` and `^\(a\?\)\{2\}\1$` match, in
    /// POSIX and in the reference (fourth review round). The guard that stops a nullable
    /// body looping forever may only apply once the minimum is met — and it still
    /// terminates, because each empty iteration costs one of the required ones.
    #[test]
    fn an_interval_meets_its_minimum_with_empty_iterations() {
        let empty = [""];
        assert_eq!(numbered(r"^\(b*\)\{2\}\1$", &empty), [""]);
        assert_eq!(numbered(r"^\(a\?\)\{2\}\1$", &empty), [""]);
        assert_eq!(numbered(r"^\(a*\)\{2\}$", &empty), [""]);
        // 500 empty iterations are still one walk, not a search: measured against the
        // reference, which also matches the empty line and refuses `a` here.
        assert_eq!(numbered(r"^\(b*\)\{500\}\1$", &empty), [""]);
        assert_eq!(numbered(r"^\(b*\)\{500\}\1$", &["a"]), Vec::<&str>::new());
        // and the lines the interval cannot put together stay unmatched
        assert!(!m(r"^\(b*\)\{2\}\1$", "a"));
        assert!(!m(r"^\(b*\)\{2\}\1$", "ab"));
    }

    /// The ten-line corpus the third review round measured its probes on. Every expected
    /// set below is what the reference's `nl 9.4` numbers for that pattern (host `nl`, the
    /// same version as the pinned container), and `nl-bre-backref-after-repeat` and the
    /// `tests/gnu-diff.yaml` rows carry the same probes end to end.
    const TEN_LINES: [&str; 10] = [
        "ab", "xx", "aab", "abcabc", "+x", "a.b", "'ab c'", "b", "*a", "a{2}",
    ];

    /// Which of `lines` the style `pPATTERN` would number.
    fn numbered<'a>(pattern: &str, lines: &[&'a str]) -> Vec<&'a str> {
        lines
            .iter()
            .copied()
            .filter(|line| m(pattern, line))
            .collect()
    }

    /// A back-reference to a group that did not take part **fails**. It does not match the
    /// empty string, and it does not let the search continue: `\(a\)*` over zero
    /// repetitions leaves group 1 unset, so `\(a\)*\1` cannot match a line at all. The
    /// heap rewrite of round 2 broke exactly this — a repetition's continuation was not
    /// chained, so `^\(a\)*\1$` reached the end of the pattern after the star and called it
    /// a match on `b`. (../NOTES.md, "What the third review round fixed".)
    #[test]
    fn a_reference_to_a_group_that_took_no_part_fails() {
        assert_eq!(numbered(r"^\(a\)*\1$", &["b", "ab", "aa"]), ["aa"]);
        assert!(numbered(r"\(a\)*\1", &["b"]).is_empty());
        assert_eq!(numbered(r"\(a\)*\1", &TEN_LINES), ["aab"]);
        assert!(numbered(r"\(\(a\)b\)*\2", &TEN_LINES).is_empty());
        // an interval of zero: the group never takes part
        assert!(numbered(r"\(x\)\{0\}\1", &TEN_LINES).is_empty());
    }

    /// What follows a repetition must still be matched. These are the round-3 probes: each
    /// one has something after a `*`, a `\{m,n\}`, or a starred reference, and each answer
    /// is the reference's.
    #[test]
    fn a_repetition_continues_with_what_follows_it() {
        // `\([ab]\)\1*c`: one of a/b, then copies of that same character, then a `c` — so
        // `bc` inside `abcabc` matches and `ab` does not.
        assert_eq!(numbered(r"^\([ab]\)\1*c$", &["ab", "ac"]), ["ac"]);
        assert_eq!(numbered(r"\([ab]\)\1*c", &TEN_LINES), ["abcabc"]);
        // `\(a\|b\)\{2\}\1`: two single-character copies and then a third one — nothing
        // here has three of a/b in a row.
        assert!(numbered(r"\(a\|b\)\{2\}\1", &TEN_LINES).is_empty());
        // `\(a\)\{1,\}\1`: one or more `a` and then that same text again.
        assert_eq!(numbered(r"\(a\)\{1,\}\1", &TEN_LINES), ["aab"]);
        // the four the review reported as still agreeing, so the fix did not move them
        // (`^\(a\)\1*b$` is the one where the reference's text is repeated by hand: `ab`
        // and `aab`, measured)
        assert_eq!(numbered(r"^\(a\)\1*b$", &TEN_LINES), ["ab", "aab"]);
        assert!(numbered(r"^\(a\)\{1,\}c", &TEN_LINES).is_empty());
        assert!(numbered(r"^\(a\)*c", &TEN_LINES).is_empty());
        assert_eq!(numbered(r"^\(a\)\{2\}", &TEN_LINES), ["aab"]);
    }

    /// All strings over `{a,b}` up to length 5 — 63 of them, small enough to enumerate and
    /// long enough to tell a skipped subpattern from a matched one.
    fn short_lines() -> Vec<String> {
        let mut out = vec![String::new()];
        let mut round = vec![String::new()];
        for _ in 0..5 {
            let mut next = Vec::new();
            for prefix in &round {
                for c in ['a', 'b'] {
                    let s = format!("{prefix}{c}");
                    next.push(s.clone());
                    out.push(s);
                }
            }
            round = next;
        }
        out
    }

    /// A pattern with no back-reference has two routes here: the `regex` translation and
    /// the tree matcher. They must agree on every answer, which is how a machine-level
    /// mistake (a continuation dropped, a capture left set, a frame popped in the wrong
    /// order) shows up without the reference in the loop. The round-3 regression is one:
    /// with the Rep link pointing at the wrong continuation, `a*b` matched `a`.
    #[test]
    fn the_two_engines_agree_on_every_pattern_they_can_both_answer() {
        let units = ["a", "b", ".", "[ab]", "[^a]", r"\.", r"\w", "a{0}"];
        let quants = [
            "", "*", "+", "?", r"\{2\}", r"\{1,2\}", r"\{0,2\}", r"\{1,\}",
        ];
        let mut patterns: Vec<String> = Vec::new();
        for u in units {
            for q in quants {
                // a quantified atom; the same, grouped and anchored; and the family the
                // regression lived in: something after the quantified part
                patterns.push(format!("{u}{q}"));
                patterns.push(format!(r"^\({u}\){q}$"));
                patterns.push(format!(r"\({u}\){q}{u}"));
                patterns.push(format!(r"{u}{q}b"));
                for v in &units[..4] {
                    patterns.push(format!("{u}{q}{v}"));
                    patterns.push(format!(r"^\({u}\){q}{v}$"));
                    patterns.push(format!(r"\({u}\|{v}\){q}{v}"));
                }
            }
        }
        let lines = short_lines();
        let mut answers = 0usize;
        let mut usable = 0usize;
        for pattern in &patterns {
            let Ok(bre) = compile(pattern.as_bytes()) else {
                continue; // not valid BRE syntax: glibc's error, checked by other tests
            };
            assert!(
                !has_backref(&parse(pattern.as_bytes()).expect("already compiled")),
                "{pattern} would not take the translation route"
            );
            usable += 1;
            for line in &lines {
                let translated = bre
                    .is_match(line.as_bytes())
                    .expect("within the matcher's bounds");
                let tree = tree_is_match(pattern, line.as_bytes()).expect("the same pattern");
                assert_eq!(
                    translated, tree,
                    "pattern `{pattern}` line `{line}`: translation says {translated}, the matcher says {tree}"
                );
                answers += 1;
            }
        }
        println!(
            "CROSS-CHECK {usable} patterns x {} lines = {answers} answers",
            lines.len()
        );
        assert!(usable >= 300, "{usable} patterns is not a cross-check");
        assert!(answers >= 20_000, "{answers} answers");
    }

    #[test]
    fn bracket_expressions() {
        assert!(m("[ac]", "c"));
        assert!(!m("[ac]", "b"));
        assert!(m("[^ac]", "b"));
        assert!(m("[!ac]", "b")); // glibc's obsolete negation
        assert!(m("[]]", "]")); // a `]` first is literal
        assert!(m("[^]]", "a"));
        assert!(m("[]a[]", "]"));
        assert!(m("[-a]", "-"));
        assert!(m("[a-]", "-"));
        assert!(m("[a-z]", "q"));
        assert!(m("[[:digit:]]", "7"));
        assert!(m("[[:alpha:]]", "é")); // the reference compiles in a multibyte locale
        // a backslash inside a bracket is a literal backslash (POSIX)
        assert!(m(r"[a\]", "a"));
        assert!(!m(r"[a\]b]", "b"));
        // A collating element or equivalence class of one character is that character, and
        // it can be the endpoint of a range — exact in the reference's C.UTF-8.
        assert!(m("[[.a.]]", "a"));
        assert!(m("[[=a=]]", "a"));
        assert!(!m("[[=a=]]", "é"));
        assert!(m("[[.a.]-z]", "c"));
        assert!(!m("[[.a.]-z]", "-"));
        assert_eq!(err("[[:foo:]]"), E_BAD_CLASS_NAME);
        assert_eq!(err("[a"), E_UNMATCHED_BRACKET);
        // a `[` that ends the RE is glibc's catch-all, an unterminated one its own
        assert_eq!(err("["), E_BADPAT);
    }

    /// Without RE_NO_EMPTY_RANGES an empty range is a valid set that matches nothing, and a
    /// class cannot be the endpoint of a range.
    #[test]
    fn empty_ranges_and_range_ends() {
        for line in ["a", "z", "-", ""] {
            assert!(!m("[z-a]", line), "{line}");
        }
        for line in ["a", "z", "-"] {
            assert!(m("[^z-a]", line), "{line}");
        }
        assert!(!m("[z-a][z-a]", "aa"));
        assert_eq!(err("[[:alpha:]-z]"), E_INVALID_RANGE_END);
        assert_eq!(err("[a-[:alpha:]]"), E_INVALID_RANGE_END);
        // a `-` first or last is still a plain dash
        assert!(m("[z-a-]", "-"));
        // a collating element of more than one character is not a character
        assert_eq!(err("[[.ab.]]"), E_INVALID_COLLATING);
    }

    #[test]
    fn escapes_are_glibcs() {
        assert!(m(r"a\.", "a."));
        assert!(!m(r"a\.", "ab"));
        assert!(m(r"\\", "\\"));
        // glibc quotes an ordinary character: `\d` is the letter d, `\w` is a word class
        assert!(m(r"\d", "d"));
        assert!(m(r"\w", "a"));
        assert!(!m(r"\w", "-"));
        assert!(m(r"\<x\>", "hello x"));
        assert!(!m(r"\<x\>", "helloz"));
        assert_eq!(err(r"a\"), E_TRAILING_BACKSLASH);
        assert_eq!(err(r"\*\("), E_UNMATCHED_PAREN);
    }

    /// `\)` with nothing to close is glibc's other parenthesis message, and inside a pattern
    /// `\)` is always the closer — it never quotes the character.
    #[test]
    fn unmatched_paren_says_which_one() {
        assert_eq!(err(r"\)"), E_UNMATCHED_CLOSE);
        assert_eq!(err(r"a\)"), E_UNMATCHED_CLOSE);
        assert_eq!(err(r"a\)b"), E_UNMATCHED_CLOSE);
        assert_eq!(err(r"\(a"), E_UNMATCHED_PAREN);
        assert_eq!(err(r"a\("), E_UNMATCHED_PAREN);
        assert_eq!(err(r"\(a\)x\)"), E_UNMATCHED_CLOSE);
        assert!(m("(a)", "(a)")); // unescaped parens are ordinary characters
    }

    #[test]
    fn invalid_utf8_in_the_pattern_still_compiles() {
        let re = compile(b"\xff".as_slice()).expect("compiles");
        assert!(re.is_match(b"\xff").expect("within the bounds"));
        assert!(!re.is_match(b"x").expect("within the bounds"));
        let re = compile(b"[\xff]").expect("compiles");
        assert!(re.is_match(b"\xffa").expect("within the bounds"));
    }

    /// The two bounds that keep one line's cost bounded (module header, `../NOTES.md`).
    #[test]
    fn a_pattern_nested_past_the_bound_is_refused() {
        // measured: the reference compiles 1000 nested groups and segfaults at 20 000; we
        // refuse them sooner, with glibc's catch-all (`../NOTES.md`)
        let deep = [r"\(".repeat(50), "a".to_string(), r"\)".repeat(50)].join("");
        assert!(m(&deep, "a"));
        let too_deep = [
            r"\(".repeat(MAX_NESTING + 1),
            "a".to_string(),
            r"\)".repeat(MAX_NESTING + 1),
        ]
        .join("");
        assert_eq!(err(&too_deep), E_BADPAT);
    }

    /// A search that runs out of steps is an **error**, not a non-match: the answer is
    /// unknown, and `nl` reports it with `nl.c`'s own words for a failed `re_search`
    /// (../NOTES.md, "Styles and POSIX BRE"). The shape here is eight `\(.*\)` groups and
    /// their references on a 40-character line: 22.6 M steps measured, past the budget, and
    /// reached in about a tenth of a second of release-mode search rather than by spinning.
    #[test]
    fn the_search_bound_is_reached_instead_of_hanging() {
        let pattern = format!(
            "^{}{}$",
            r"\(.*\)".repeat(8),
            (1..=8).map(|k| format!("\\{k}")).collect::<String>()
        );
        let start = std::time::Instant::now();
        assert_eq!(answer(&pattern, &"a".repeat(40)), Err(SearchLimit::Steps));
        let took = start.elapsed();
        assert!(took < std::time::Duration::from_secs(10), "took {took:?}");
    }

    /// The frame bound is a memory bound and is reported the same way: a `\(.*\)` costs two
    /// frames per character of the line, so a 60 000-character line needs 120 001 of them.
    /// The same pattern still answers correctly at 40 000 (80 003 frames, 140 012 steps).
    #[test]
    fn the_frame_bound_is_reached_too() {
        assert!(m(r"^\(.*\)\1$", &"ab".repeat(20_000)));
        assert_eq!(
            answer(r"^\(.*\)\1$", &"ab".repeat(30_000)),
            Err(SearchLimit::Frames)
        );
    }

    /// Nothing in the matcher costs Rust stack per repetition, so a line length cannot
    /// reach a stack limit: `MAX_FRAMES` bounds memory, and the pattern's nesting is bounded
    /// where it is parsed. These are the probes from the review, plus the same shapes an
    /// order of magnitude past the 1000-frame recursion limit this matcher used to have.
    #[test]
    fn a_star_over_a_long_line_costs_heap_not_stack() {
        // the review's three: the reference numbers all of them in 0.00 s, 0.00 s and
        // 0.70 s; we used to leave them unnumbered
        let half: String = (0..1000)
            .map(|i| "abcdefghij".chars().nth(i % 10).expect("in range"))
            .collect();
        assert!(m(r"^\(.*\)\1$", &format!("{half}{half}")));
        assert!(m(r"^\(\(a\)*\)\1$", &"a".repeat(1000)));
        assert!(m(r"^\(a\|b\)*\1$", &"a".repeat(1000)));
        // what the reference needs seconds for, and a line far past the old depth limit
        for n in [3000usize, 6000] {
            assert!(m(r"^\(\(a\)*\)\1$", &"a".repeat(n)), "len {n}");
            assert!(m(r"^\(a\|b\)*\1$", &"a".repeat(n)), "len {n}");
        }
        assert!(m(r"^\(.*\)\1$", &"ab".repeat(3000)));
        assert!(m(r"^\(.*\)\1$", &"ab".repeat(20_000)));
        // and the same lines, not doubled: the answer is still "no", not "gave up"
        for n in [1000usize, 3000, 20_000] {
            assert!(
                !m(r"^\(.*\)\1$", &format!("{}x", "ab".repeat(n))),
                "len {n}"
            );
        }
    }

    /// The memory arithmetic behind `MAX_FRAMES`, so the constant cannot drift away from
    /// the size of what it bounds.
    #[test]
    fn the_frame_bound_stays_inside_the_memory_the_gate_allows() {
        let per_frame = std::mem::size_of::<Frame>()
            + 2 * std::mem::size_of::<Link>()
            + std::mem::size_of::<(usize, Option<(usize, usize)>)>();
        assert!(size_of::<Frame>() <= 64, "a frame is a machine word or two");
        assert!(
            MAX_FRAMES * per_frame < 64 << 20,
            "{MAX_FRAMES} frames cost {} KiB",
            MAX_FRAMES * per_frame / 1024
        );
    }

    /// The measurements behind `SEARCH_STEPS`, kept runnable so they can be re-taken:
    /// `cargo test -p applet-nl --lib -- --ignored --nocapture`. Every line is the cost of
    /// one search, and the reference's time for the same input is in ../NOTES.md.
    #[test]
    #[ignore]
    fn the_costs_behind_the_two_bounds() {
        let budget: u64 = 2_000_000_000;
        let groups = |n: usize| r"\(.*\)".repeat(n);
        let refs = |n: usize| (1..=n).map(|k| format!("\\{k}")).collect::<String>();
        let show = |pat: &str, line: &str| {
            let t = std::time::Instant::now();
            match measured(pat, line.as_bytes(), budget) {
                Some((hit, steps, frames)) => println!(
                    "COST {pat} len={} {} steps={steps} frames={frames} {:?}",
                    line.len(),
                    if hit { "match" } else { "no" },
                    t.elapsed()
                ),
                None => println!(
                    "COST {pat} len={} past-the-2e9-budget {:?}",
                    line.len(),
                    t.elapsed()
                ),
            }
        };
        // the review's probes, and the same shapes further than the reference goes
        for n in [2000usize, 6000] {
            let half: String = (0..n / 2)
                .map(|i| "abcdefghij".chars().nth(i % 10).expect("in range"))
                .collect();
            show(r"^\(.*\)\1$", &format!("{half}{half}"));
        }
        for n in [1000usize, 3000, 6000] {
            show(r"^\(\(a\)*\)\1$", &"a".repeat(n));
            show(r"^\(a\|b\)*\1$", &"a".repeat(n));
        }
        // the shapes that do cost a lot: several `\(.*\)` and their references, with no
        // split that can work, so every split has to be tried
        for n in [3usize, 4, 5, 6, 8] {
            let pat = format!("^{}{}$", groups(n), refs(n));
            for len in [41usize, 81, 161, 321] {
                if n * len > 4000 {
                    continue;
                }
                show(&pat, &format!("{}b", "a".repeat(len)));
            }
        }
        println!(
            "SIZES frame={} link={} undo={} budget={SEARCH_STEPS} frames={MAX_FRAMES}",
            std::mem::size_of::<Frame<'static>>(),
            std::mem::size_of::<Link<'static>>(),
            std::mem::size_of::<(usize, Option<(usize, usize)>)>()
        );
    }

    /// The witnesses for the matches the reference misses: the cases
    /// the reviewer's fuzz script (not committed) reported as `gvnix-only` after items 1 and 2
    /// were fixed, plus the four the review named. Run
    /// `cargo test -p applet-nl --lib -- --ignored --nocapture \
    ///  the_witnesses_for_the_matches_glibc_misses` to print the group texts our reading
    /// binds for each; `../NOTES.md` quotes them.
    #[test]
    #[ignore]
    fn the_witnesses_for_the_matches_glibc_misses() {
        let cases: [(&str, &[&str]); 24] = [
            // the review's four
            (r"^\([^a]\|[^a]\{2\}\)\{2\}\1\{2\}$", &["bbbb"]),
            (r"^a\(b\+\)\{1,\}\1\{2\}$", &["abbbb"]),
            (r"^\(b*\)\{2\}\1$", &["b", "bb"]),
            (r"^\(a\?\)\{2\}\1$", &["a", "aa"]),
            // the ones the random comparison left over (seeds 1, 2, 3)
            (r"^b\(\([ab]\?\)\+\2b\)*$", &["bab"]),
            (
                r"^[^a]*\(\(a\{0,1\}a\{0,1\}a\{0,1\}\)\{1,\}\(.\{1,\}[ab]\|[^a]*\2\{1,\}\)*.\)\{0,1\}$",
                &["", "a"],
            ),
            (
                r"^.\{2\}\(.[ab]\+\)\{1,\}\(\(\1a\{0,1\}\|\1\?\)\{1,\}b\?\(\3\3*\)\{1,\}\)$",
                &["aaaa"],
            ),
            (r"a\(b\{1,\}b*\)\{1,\}\1\{2\}$", &["abbbb"]),
            (r"^\([^a]\{0,1\}\)\{1,\}\1$", &["b"]),
            (r"[ab]\+\(\(b*\)\?\2\+\)\+", &["a"]),
            (r"^\(b\{0,1\}.[^a]*\)\{1,\}\1\+[^a]*$", &["abb"]),
            // and the pattern with differences in both directions: the witness below is
            // ours for `ba`; the reference's `bbab` has no assignment at all
            (r"^\(b\{0,1\}\)\+a\1\{2\}$", &["ba", "bbabb"]),
            // the same shape, from seeds 5 to 8 of the comparison
            (
                r"\([ab][^a]\(b*\|[ab]\+a\)\+\)*\(bb\)\(\(\2\{1,\}\2\{1,\}\)*\(\2\{2\}b\{2\}\)*\)\{1,\}",
                &["aabb"],
            ),
            (r"\(aa\?\)\+b\{1,\}\1$", &["aabaa"]),
            (
                r"b\([ab]\+\)*\(\(b\1\{2\}\|.\?\)\{2\}[ab]\?\3\)\{2\}$",
                &["aaab"],
            ),
            (
                r"\(\(a\{0,1\}b\?\|[^a]*\)[ab]\(\2\{1,\}\2\{2\}\)\{1,\}\)\{2\}",
                &["aa"],
            ),
            (r"a\{1,\}\(a\{2\}\|.\{0,1\}\)\{2\}\1\{2\}", &["a"]),
            (r"\(.ab\{0,1\}\|\(.*.\)\)\{1,\}\1\+", &["baba"]),
            (
                r"^\(b\{0,1\}.\{2\}\([^a]\|[ab]\?\)\{2\}\|a*\)\(\2\|b\)\+\3\{0,1\}$",
                &["aa"],
            ),
            (
                r"\(\(.\{0,1\}.*[ab]\{1,\}\|[^a]*\)\{2\}a\{1,\}\)\+\2\+$",
                &["a"],
            ),
            (
                r"^b.\(\(a\{0,1\}\|.\?[^a]\+\)\?\(\2\2\{2\}b\?\|b.\)\+\)\?",
                &["ba"],
            ),
            (r"\(\([^a]\?\)\+\2\{2\}b\)\{2\}[ab]$", &["abba"]),
            (
                r"\(a\{0,1\}a\{0,1\}\|b\?\)\{2\}\(\(.\+\1\+\)\+\)\{1,\}",
                &["a"],
            ),
            (
                r"a\(a\{0,1\}\)\(\(\1\1\?\1\+\|b.\)*[ab]*[ab]\?\)\{2\}$",
                &["a"],
            ),
        ];
        for (pattern, lines) in cases {
            for line in lines {
                println!(
                    "WITNESS {pattern} line=[{line}] groups={:?}",
                    witness(pattern, line.as_bytes()).expect("a valid pattern")
                );
            }
        }
    }
}
