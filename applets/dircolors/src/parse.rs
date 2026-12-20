// Derived from GNU coreutils 9.4 src/dircolors.c, Copyright (C) Free Software
// Foundation, Inc., GPL-3.0-or-later.
//!
//! The parser of `parse_line`, `dc_parse_stream`, `append_quoted` and the
//! `slack_codes`/`ls_codes` tables (gvnix is GPL-3.0-or-later since 2026-12-07, 08 §2),
//! with the TERM matching of `fnmatch` from [`crate::glob`] (an iterative backtracker of
//! `fnmatch` semantics, not a port of `lib/fnmatch_loop.c`).
//!
//! Upstream (uutils `uu/dircolors`) tokenises with `split` on whitespace and consults
//! uucore's `colors.rs` tables; GNU tokenises with C `isspace`/`strchr` semantics and
//! its own keyword table, and the reference's output wins (spec card §7), so the
//! algorithm here is GNU's. `UPSTREAM.md` records this per function.

use gvnix_applet_api::{QuoteStyle, error_text, quote_name};

use crate::glob::fnmatch;

/// GNU's keyword table (`dircolors.c:52-68`), compared case-insensitively
/// (`c_strcasecmp`): the keyword maps to the `ls_codes` entry at the same index.
const SLACK_CODES: &[(&str, &str)] = &[
    ("NORMAL", "no"),
    ("NORM", "no"),
    ("FILE", "fi"),
    ("RESET", "rs"),
    ("DIR", "di"),
    ("LNK", "ln"),
    ("LINK", "ln"),
    ("SYMLINK", "ln"),
    ("ORPHAN", "or"),
    ("MISSING", "mi"),
    ("FIFO", "pi"),
    ("PIPE", "pi"),
    ("SOCK", "so"),
    ("BLK", "bd"),
    ("BLOCK", "bd"),
    ("CHR", "cd"),
    ("CHAR", "cd"),
    ("DOOR", "do"),
    ("EXEC", "ex"),
    ("LEFT", "lc"),
    ("LEFTCODE", "lc"),
    ("RIGHT", "rc"),
    ("RIGHTCODE", "rc"),
    ("END", "ec"),
    ("ENDCODE", "ec"),
    ("SUID", "su"),
    ("SETUID", "su"),
    ("SGID", "sg"),
    ("SETGID", "sg"),
    ("STICKY", "st"),
    ("OTHER_WRITABLE", "ow"),
    ("OWR", "ow"),
    ("STICKY_OTHER_WRITABLE", "tw"),
    ("OWT", "tw"),
    ("CAPABILITY", "ca"),
    ("MULTIHARDLINK", "mh"),
    ("CLRTOEOL", "cl"),
];

/// GNU's `parse_line` (`dircolors.c:145-190`), on bytes with C `isspace` semantics.
///
/// Returns `Some(keyword)` for a real line, `None` for a blank or comment line (skipped
/// without error), and `(keyword, None)` for a line with no second token — GNU's
/// "invalid line;  missing second token" case. A line GNU reads with `getline` is a C
/// string to `parse_line`, so everything from the first NUL on is invisible.
pub fn parse_line(line: &[u8]) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    // C-string view: stop at the first NUL.
    let line = match line.iter().position(|&b| b == 0) {
        Some(n) => &line[..n],
        None => line,
    };
    let mut p = 0;
    while p < line.len() && is_space(line[p]) {
        p += 1;
    }
    // Blank lines and shell-style comments are ignored.
    if p >= line.len() || line[p] == b'#' {
        return None;
    }
    let keyword_start = p;
    while p < line.len() && !is_space(line[p]) {
        p += 1;
    }
    let keyword = line[keyword_start..p].to_vec();
    if p >= line.len() {
        return Some((keyword, None));
    }
    // Skip the whitespace between the two tokens.
    while p < line.len() && is_space(line[p]) {
        p += 1;
    }
    if p >= line.len() || line[p] == b'#' {
        return Some((keyword, None));
    }
    // The argument runs to a `#` comment, and its trailing whitespace is trimmed.
    let arg_start = p;
    while p < line.len() && line[p] != b'#' {
        p += 1;
    }
    while p > arg_start && is_space(line[p - 1]) {
        p -= 1;
    }
    Some((keyword, Some(line[arg_start..p].to_vec())))
}

/// C `isspace` in the locales a config file can meet: the six ASCII blanks. Bytes
/// `>= 0x80` are not spaces (measured: `DIR\xa001;34` is "missing second token").
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// GNU's `c_strcasecmp`, on ASCII.
fn ci_eq(a: &[u8], b: &str) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.bytes())
            .all(|(&x, y)| x.eq_ignore_ascii_case(&y))
}

/// The parser state (`dircolors.c:276`): which lines apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Before any `TERM`/`COLORTERM` line: everything applies.
    Global,
    /// A `TERM`/`COLORTERM` line did not match: entries are skipped, and an unknown
    /// keyword is *not* reported.
    TermNo,
    /// A `TERM`/`COLORTERM` line matched: entries apply, unknown keywords are reported.
    /// Another entry moves to [`State::TermYes`], and a later `TERM` line can still
    /// cancel this section.
    TermSure,
    /// An entry was applied inside a matched section: same as [`State::TermSure`], and a
    /// later `TERM` line can still cancel it.
    TermYes,
}

/// Where one applied entry's `key=value` bytes live in [`ParseOutcome`]'s single blob:
/// one buffer for the whole applied set, as GNU's single growing `LS_COLORS` string, so
/// a big config does not cost a pair of `Vec`s per entry (review round 1: 139 MB RSS on
/// a 1M-line config against GNU's 30 MB).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntrySpan {
    /// The key's offset and length in the blob.
    pub key: (u32, u32),
    /// The value's length; the value sits at `key.0 + key.1 + 1` (the `=` between).
    pub value_len: u32,
}

/// What the parse produces (`dircolors.c:316-374`): the applied entries, and whether
/// the run ends with status 1 (`ok = false`). Diagnostics are *streamed* to
/// [`parse_config`]'s callback as their line is read, as GNU prints them while parsing
/// — a config of nothing but bad lines must not grow memory (`bounded_memory`).
pub struct ParseOutcome {
    blob: Vec<u8>,
    spans: Vec<EntrySpan>,
    /// `false` when any line was bad: GNU then prints no `LS_COLORS` at all.
    pub ok: bool,
}

impl ParseOutcome {
    /// The applied entries, in order.
    pub fn len(&self) -> usize {
        self.spans.len()
    }

    /// Whether no entry applied.
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Entry `i`'s key bytes.
    pub fn key(&self, i: usize) -> &[u8] {
        let (off, len) = self.spans[i].key;
        &self.blob[off as usize..off as usize + len as usize]
    }

    /// Entry `i`'s value bytes, as they came from the config (unescaped).
    pub fn value(&self, i: usize) -> &[u8] {
        let (koff, klen) = self.spans[i].key;
        let voff = koff + klen + 1;
        &self.blob[voff as usize..voff as usize + self.spans[i].value_len as usize]
    }

    /// Entry `i`'s whole `key=value` region — what the `line` field carries.
    pub fn line(&self, i: usize) -> &[u8] {
        let (koff, klen) = self.spans[i].key;
        let end = koff + klen + 1 + self.spans[i].value_len;
        &self.blob[koff as usize..end as usize]
    }

    /// Entry `i` as `(key, value)`.
    #[cfg(test)]
    fn entry(&self, i: usize) -> (&[u8], &[u8]) {
        (self.key(i), self.value(i))
    }

    fn push(&mut self, key: &[u8], value: &[u8]) {
        let koff = self.blob.len() as u32;
        self.blob.extend_from_slice(key);
        self.blob.push(b'=');
        self.blob.extend_from_slice(value);
        self.spans.push(EntrySpan {
            key: (koff, key.len() as u32),
            value_len: value.len() as u32,
        });
    }
}

/// `dc_parse_stream` (`dircolors.c:263-380`): one config stream — the built-in database,
/// a file, or stdin — with `name` the file name its diagnostics quote (`-` for stdin;
/// GNU's `<internal>` marker is what the built-in database's own diagnostics would say).
///
/// `term`/`colorterm` are `$TERM`/`$COLORTERM` as GNU sees them (`dircolors.c:281-288`:
/// `TERM` unset or empty is `none`; `COLORTERM` unset is empty, which matches no pattern
/// — including the database's default `?*`). `lines` yields the stream's lines as GNU's
/// `getline` would: `\n`-delimited, trailing content kept, and `Err` when the read
/// itself failed (GNU: `"%s: read error"`, stop, `ok = false`). Every diagnostic goes
/// to `on_error` as its line is read: GNU prints its diagnostics while parsing.
pub fn parse_config(
    term: &[u8],
    colorterm: &[u8],
    name: &str,
    lines: impl Iterator<Item = std::io::Result<Vec<u8>>>,
    mut on_error: impl FnMut(String),
) -> ParseOutcome {
    let mut state = State::Global;
    let mut outcome = ParseOutcome {
        blob: Vec::new(),
        spans: Vec::new(),
        ok: true,
    };
    let mut line_number: u64 = 0;

    for line in lines {
        line_number += 1;
        let line = match line {
            Ok(l) => l,
            // `dircolors.c:296-305`: `error (0, errno, _("%s: read error"), quotef (filename))`.
            Err(e) => {
                on_error(format!(
                    "{}: read error: {}",
                    quote_file(name),
                    error_text(&e)
                ));
                outcome.ok = false;
                break;
            }
        };
        let pair = match parse_line(&line) {
            Some(pair) => pair,
            // a blank or `#` line: nothing to do
            None => continue,
        };
        let Some(arg) = pair.1 else {
            // `dircolors.c:318-325`: the error names the line and keeps going.
            on_error(format!(
                "{}:{line_number}: invalid line;  missing second token",
                quote_file(name)
            ));
            outcome.ok = false;
            continue;
        };
        let keyword = pair.0;

        let mut unrecognized = false;
        if ci_eq(&keyword, "TERM") || ci_eq(&keyword, "COLORTERM") {
            let against = if ci_eq(&keyword, "TERM") {
                term
            } else {
                colorterm
            };
            // `dircolors.c:327-336`: `fnmatch (arg, term, 0)`; a later TERM line can
            // still cancel a matched section (`state != ST_TERMSURE`).
            if state != State::TermSure {
                state = if fnmatch(&arg, against) {
                    State::TermSure
                } else {
                    State::TermNo
                };
            }
        } else {
            if state == State::TermSure {
                state = State::TermYes;
            }
            if state != State::TermNo {
                if keyword.first() == Some(&b'.') {
                    // An extension entry: its key is `*.ext`.
                    let mut key = b"*".to_vec();
                    key.extend_from_slice(&keyword);
                    outcome.push(&key, &arg);
                } else if keyword.first() == Some(&b'*') {
                    outcome.push(&keyword, &arg);
                } else if ci_eq(&keyword, "OPTIONS")
                    || ci_eq(&keyword, "COLOR")
                    || ci_eq(&keyword, "EIGHTBIT")
                {
                    // `dircolors.c:354-357`: ignored.
                } else if let Some((_, code)) =
                    SLACK_CODES.iter().find(|(kw, _)| ci_eq(&keyword, kw))
                {
                    outcome.push(code.as_bytes(), &arg);
                } else {
                    unrecognized = true;
                }
            } else {
                unrecognized = true;
            }
        }

        if unrecognized && matches!(state, State::TermSure | State::TermYes) {
            // `dircolors.c:361-370`: reported only inside an applying section. (The
            // message is a `String`, so a keyword that is not UTF-8 prints its
            // replacement characters here, where GNU prints the raw bytes — NOTES.md.)
            on_error(format!(
                "{}:{line_number}: unrecognized keyword {}",
                quote_file(name),
                String::from_utf8_lossy(&keyword)
            ));
            outcome.ok = false;
        }
    }

    outcome
}

/// The file name a parse diagnostic quotes: GNU's `quotef`, which leaves an ordinary
/// name (including `-`, stdin) unquoted.
fn quote_file(name: &str) -> String {
    quote_name(std::ffi::OsStr::new(name), QuoteStyle::ShellEscape)
}

/// GNU's `append_quoted` (`dircolors.c:94-131`), in shell syntax: `'` → `'\''`; `\` and
/// `^` toggle the escape state; `:` and `=` take a backslash while it is set (which is
/// after every ordinary byte). `--print-ls-colors` appends its bytes untouched — that
/// is the display path, which does not escape ([`crate::text`]).
pub fn append_shell_quoted(out: &mut Vec<u8>, s: &[u8]) {
    let mut need_backslash = true;
    for &c in s {
        match c {
            b'\'' => {
                // GNU appends `'`, `\`, `'` and then `*str` itself: `'}\''`.
                out.extend_from_slice(b"'\\'");
                need_backslash = true;
            }
            b'\\' | b'^' => {
                need_backslash = !need_backslash;
            }
            b':' | b'=' => {
                if need_backslash {
                    out.push(b'\\');
                }
                need_backslash = true;
            }
            _ => {
                need_backslash = true;
            }
        }
        out.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(line: &[u8]) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        parse_line(line)
    }

    /// GNU's tokenising (`parse_line`): comments, blanks, the two tokens, the `#`-cut
    /// argument and its trimmed tail (spec card measurements, 2026-12-07).
    #[test]
    fn lines_tokenise_the_way_parse_line_does() {
        assert_eq!(pair(b""), None);
        assert_eq!(pair(b"   \t "), None, "blank");
        assert_eq!(pair(b" # c"), None, "comment");
        assert_eq!(
            pair(b"\tDIR 01;34"),
            Some((b"DIR".to_vec(), Some(b"01;34".to_vec())))
        );
        assert_eq!(
            pair(b"DIR 01;34#comment").unwrap().1.as_deref(),
            Some(&b"01;34"[..])
        );
        assert_eq!(
            pair(b"DIR 01;34 # c").unwrap().1.as_deref(),
            Some(&b"01;34"[..])
        );
        assert_eq!(
            pair(b"DIR 01;34  ").unwrap().1.as_deref(),
            Some(&b"01;34"[..])
        );
        assert_eq!(
            pair(b"DIR\t01;34").unwrap().1.as_deref(),
            Some(&b"01;34"[..])
        );
        assert_eq!(
            pair(b"DIR\x0b01;34").unwrap().1.as_deref(),
            Some(&b"01;34"[..])
        );
        assert_eq!(
            pair(b"DIR\r01;34").unwrap().1.as_deref(),
            Some(&b"01;34"[..])
        );
        // `#` is an argument byte only after the value started: in the keyword it stays.
        assert_eq!(pair(b"a#b 01").unwrap().0, b"a#b".to_vec());
        // No second token, or a `#`/blank right after it: the "missing second token" line.
        assert_eq!(pair(b"DIR"), Some((b"DIR".to_vec(), None)));
        assert_eq!(pair(b"DIR   "), Some((b"DIR".to_vec(), None)));
        assert_eq!(pair(b"DIR #"), Some((b"DIR".to_vec(), None)));
        assert_eq!(pair(b"DIR#c"), Some((b"DIR#c".to_vec(), None)));
        // A non-ASCII byte is not a space: it stays part of the keyword, so the line
        // has no second token (measured: "invalid line;  missing second token").
        assert_eq!(
            pair("DIR\u{a0}01;34".as_bytes()),
            Some(("DIR\u{a0}01;34".as_bytes().to_vec(), None))
        );
        // A C string ends at its first NUL.
        assert_eq!(
            pair(b"DIR\x01;34"),
            Some((b"DIR\x01;34".to_vec(), None)),
            "0x01 is not a space either"
        );
        // A C string ends at its first NUL.
        assert_eq!(pair(b"DIR\x00;34"), Some((b"DIR".to_vec(), None)));
    }

    /// The state machine: entries before a non-matching `TERM` apply; an unknown keyword
    /// is reported only in an applying section (spec card §7 pitfalls 2 and 5).
    #[test]
    fn sections_apply_and_report_the_way_gnu_does() {
        // Diagnostics stream out as the lines are read (GNU prints them while parsing).
        let run = |lines: &[&[u8]], term: &[u8]| {
            let mut errors = Vec::new();
            let o = parse_config(term, b"", "-", lines.iter().map(|l| Ok(l.to_vec())), |e| {
                errors.push(e)
            });
            (o, errors)
        };
        fn entries(o: &ParseOutcome) -> Vec<(&[u8], &[u8])> {
            (0..o.len()).map(|i| o.entry(i)).collect()
        }
        // TERM unset → `none`: the built-in `TERM ?*` line does not match.
        let (o, _) = run(&[b"DIR 01;34", b"TERM nomatch", b"BOGUS 01"], b"");
        assert!(o.ok);
        assert_eq!(entries(&o), vec![(b"di".as_slice(), b"01;34".as_slice())]);
        // A matching TERM starts a section: an unknown keyword is an error, on its line.
        let (o, errors) = run(&[b"TERM *", b"DIR 01;34", b"BOGUS 01"], b"");
        assert!(!o.ok);
        assert_eq!(errors, vec!["-:3: unrecognized keyword BOGUS"]);
        // Outside any section an unknown keyword is skipped silently (TERM not matching).
        let (o, errors) = run(&[b"TERM nomatch", b"BOGUS 01"], b"");
        assert!(o.ok && errors.is_empty());
        // A later TERM line cancels a matched section.
        let (o, _) = run(
            &[b"TERM *", b"DIR 01;34", b"TERM nomatch", b"DIR 01;32"],
            b"",
        );
        assert_eq!(entries(&o), vec![(b"di".as_slice(), b"01;34".as_slice())]);
    }

    /// GNU's shell quoting of one entry (`append_quoted`), measured against 9.4.
    #[test]
    fn shell_quoting_follows_append_quoted() {
        let q = |s: &[u8]| {
            let mut out = Vec::new();
            append_shell_quoted(&mut out, s);
            String::from_utf8(out).unwrap()
        };
        assert_eq!(q(b"01;34"), "01;34");
        assert_eq!(q(b"echo Hello;:"), "echo Hello;\\:");
        assert_eq!(q(b"'echo Hello;:'"), "'\\''echo Hello;\\:'\\''");
        assert_eq!(q(b"a\\:b"), "a\\:b", "a backslash stops the escape");
        assert_eq!(q(b"a=b"), "a\\=b", "`=' is escaped too");
    }

    /// `--print-ls-colors` output is not escaped: the bytes go through (`dircolors.c:98`).
    #[test]
    fn display_output_is_not_escaped() {
        // The display path is in `crate::text`; here only the shared rule: GNU escapes
        // only in shell syntax, so the raw bytes must survive the parse untouched.
        let o = parse_config(
            b"",
            b"",
            "-",
            [Ok(b"DIR a\\:b".to_vec())].into_iter(),
            |_| {},
        );
        assert_eq!(o.value(0), b"a\\:b");
        assert_eq!(o.line(0), b"di=a\\:b");
    }
}
