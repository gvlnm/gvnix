//! `printf`'s `%q`: the same quoting GNU 9.4 gets from
//! `quotearg_style (shell_escape_quoting_style, *argv)` (`src/printf.c:525-533`).
//!
//! Fresh code. The core's `quote::shell_escape` follows upstream's algorithm, which differs
//! from coreutils 9.4 when a single quote sits next to a character that has to be written
//! in a `$'…'` segment (NOTES.md, "Known differences from GNU"). This module reproduces
//! the reference's segment model instead: it walks the string keeping track of which quote
//! it is currently inside, and switches with the shortest legal fragment. Checked against
//! the reference with `cargo xtask gnu-diff printf` (the `%q` cases there).

/// What has to happen to one character for it to appear in the output.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    /// Prints as itself.
    Plain,
    /// A `'`: outside a single-quoted segment it is `\`, inside one it closes and reopens.
    Quote,
    /// Shell-special: needs quoting, but is ordinary inside single quotes.
    Special,
    /// Not printable, or not part of a valid character: only a `$'…'` segment can carry it.
    Escape,
}

fn need(c: char) -> Need {
    if c == '\'' {
        Need::Quote
    } else if c.is_control() {
        Need::Escape
    } else if matches!(
        c,
        ' ' | '!'
            | '"'
            | '$'
            | '&'
            | '('
            | ')'
            | '*'
            | ':'
            | ';'
            | '<'
            | '='
            | '>'
            | '?'
            | '['
            | '\\'
            | '^'
            | '`'
            | '|'
    ) {
        Need::Special
    } else {
        Need::Plain
    }
}

/// A piece of the argument: a character, or one byte of an invalid sequence.
enum Piece {
    Ch(char),
    Byte(u8),
}

fn pieces(b: &[u8]) -> Vec<Piece> {
    let mut out = Vec::new();
    for chunk in b.utf8_chunks() {
        out.extend(chunk.valid().chars().map(Piece::Ch));
        out.extend(chunk.invalid().iter().map(|&x| Piece::Byte(x)));
    }
    out
}

/// The character class of a piece.
fn piece_need(p: &Piece) -> Need {
    match p {
        Piece::Ch(c) => need(*c),
        Piece::Byte(_) => Need::Escape,
    }
}

/// Whether the argument needs quoting at all: an empty string, a leading `#` or `~`, a
/// whole argument of `{` or `}`, and any Special/Quote/Escape character do (coreutils'
/// `shell_quoting_special_beginners`).
fn needs_quoting(ps: &[Piece]) -> bool {
    if ps.is_empty() {
        return true;
    }
    if let Some(Piece::Ch(c)) = ps.first()
        && matches!(c, '#' | '~')
    {
        return true;
    }
    match ps {
        [Piece::Ch('{')] | [Piece::Ch('}')] => return true,
        _ => {}
    }
    ps.iter().any(|p| !matches!(piece_need(p), Need::Plain))
}

/// The double-quoted form, which coreutils prefers when the only thing that needs quoting
/// is a `'` and nothing else would have to be escaped (`printf %q "it's"` → `"it's"`).
///
/// A `#`, `~`, `{` or `}` anywhere but the first position rules it out: measured against
/// the reference, `printf %q "'#"` gives `''\''#'` while `#a'` gives `"#a'"`.
fn double_quotable(ps: &[Piece]) -> bool {
    if ps.iter().enumerate().any(|(i, p)| {
        matches!(p, Piece::Ch('#' | '~' | '{' | '}'))
            && (i > 0 || matches!(p, Piece::Ch('{' | '}')))
    }) {
        return false;
    }
    ps.iter().any(|p| piece_need(p) == Need::Quote)
        && ps.iter().all(|p| !matches!(p, Piece::Byte(_)))
        && ps.iter().all(|p| match piece_need(p) {
            Need::Plain | Need::Quote => true,
            Need::Special => !matches!(
                p,
                Piece::Ch(
                    '!' | '"'
                        | '$'
                        | '&'
                        | '('
                        | ')'
                        | '*'
                        | ';'
                        | '<'
                        | '='
                        | '>'
                        | '?'
                        | '['
                        | '\\'
                        | '^'
                        | '`'
                        | '|'
                )
            ),
            Need::Escape => false,
        })
}

/// The one shape in which the reference opens an *empty* `'…'` segment before the text
/// (ruled by Claude's third review round, 2026-11-10: match it — both answers round-trip, so
/// byte-exactness applies). Measured over every argument of `{a, ', \002, space, $, #, ~, é,
/// an invalid byte}` up to four characters: it happens when the first character is one a
/// `'…'` segment can carry as itself (a printable or a shell-special — not a control, which is
/// the approved-deviation class, and not the `'` itself), a `'` follows it, and the argument
/// ends in a `$'…'` segment. `printf %q "a'\002"` → `'''a'\'''$'\002'`; without the trailing
/// control (`a'\002b`) or with the quote first (`'a\002`) there is no empty segment.
fn leading_empty_segment(ps: &[Piece]) -> bool {
    match ps.first().map(piece_need) {
        Some(Need::Plain | Need::Special) => {}
        _ => return false,
    }
    ps.last().map(piece_need) == Some(Need::Escape)
        && ps[1..].iter().any(|p| piece_need(p) == Need::Quote)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    /// not inside any quoting
    Outside,
    /// inside `'…'`
    Single,
    /// inside `$'…'`
    Dollar,
}

/// The quoted form of `b`, as bytes ready for the output.
pub fn shell_quoted(b: &[u8]) -> Vec<u8> {
    let ps = pieces(b);
    if !needs_quoting(&ps) {
        return b.to_vec();
    }
    if double_quotable(&ps) {
        let mut out = Vec::with_capacity(b.len() + 2);
        out.push(b'"');
        out.extend_from_slice(b);
        out.push(b'"');
        return out;
    }
    let mut out = Vec::with_capacity(b.len() + 8);
    let mut at = At::Outside;
    // the reference's empty leading segment, where it emits one (see `leading_empty_segment`)
    if leading_empty_segment(&ps) {
        out.extend_from_slice(b"''");
    }
    // coreutils opens a single-quoted segment first, even when the first character then
    // forces it shut again — which is why an argument that begins with a control character
    // quotes as ''$'\001'.
    open(&mut out, &mut at, At::Single);
    for p in &ps {
        match piece_need(p) {
            Need::Plain | Need::Special => {
                open(&mut out, &mut at, At::Single);
                match p {
                    Piece::Ch(c) => {
                        // inside `'…'` every character is literal, backslash included
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                    }
                    Piece::Byte(x) => out.push(*x),
                }
            }
            // A `'` ends the segment it is in and starts the next one; outside any
            // segment it is simply escaped, and the segment after it is opened right
            // away, which is what leaves the trailing `''` in `printf %q $'\001'`.
            Need::Quote => match at {
                At::Single => out.extend_from_slice(b"'\\''"),
                At::Dollar => {
                    out.push(b'\'');
                    out.extend_from_slice(b"\\'");
                    out.push(b'\'');
                    at = At::Single;
                }
                At::Outside => {
                    out.extend_from_slice(b"\\'");
                    out.push(b'\'');
                    at = At::Single;
                }
            },
            Need::Escape => {
                if at == At::Dollar {
                    escape_into(&mut out, p);
                } else {
                    close(&mut out, &mut at);
                    out.extend_from_slice(b"$'");
                    at = At::Dollar;
                    escape_into(&mut out, p);
                }
            }
        }
    }
    match at {
        // an argument that ends outside quotes still closes a segment: `''`
        At::Outside => out.extend_from_slice(b"''"),
        At::Single | At::Dollar => out.push(b'\''),
    }
    out
}

fn open(out: &mut Vec<u8>, at: &mut At, to: At) {
    if *at == to {
        return;
    }
    close(out, at);
    if to == At::Dollar {
        out.push(b'$');
    }
    out.push(b'\'');
    *at = to;
}

fn close(out: &mut Vec<u8>, at: &mut At) {
    match at {
        At::Outside => {}
        At::Single | At::Dollar => {
            out.push(b'\'');
            *at = At::Outside;
        }
    }
}

/// The `$'…'` spelling of one character or invalid byte, as glibc's `%q` writes it.
fn escape_into(out: &mut Vec<u8>, p: &Piece) {
    let c = match p {
        Piece::Byte(x) => u32::from(*x),
        Piece::Ch(c) => {
            // a non-ASCII character is escaped byte by byte, as quotearg does
            let mut buf = [0u8; 4];
            let bytes: Vec<u8> = c.encode_utf8(&mut buf).as_bytes().to_vec();
            if *c as u32 > 0x7f {
                for b in bytes {
                    escape_byte(out, u32::from(b));
                }
                return;
            }
            u32::from(*c)
        }
    };
    escape_byte(out, c);
}

fn escape_byte(out: &mut Vec<u8>, c: u32) {
    let short = match c {
        7 => b'a',
        8 => b'b',
        12 => b'f',
        10 => b'n',
        13 => b'r',
        9 => b't',
        11 => b'v',
        _ => 0,
    };
    if short != 0 {
        out.push(b'\\');
        out.push(short);
        return;
    }
    if c == b'\\' as u32 {
        out.extend_from_slice(b"\\\\");
        return;
    }
    // three octal digits, as quotearg's escape_char does for anything else
    out.push(b'\\');
    for shift in [6u32, 3, 0] {
        out.push(b'0' + u8::try_from((c >> shift) & 7).unwrap_or(b'0'));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(s: &[u8]) -> String {
        String::from_utf8(shell_quoted(s)).unwrap()
    }

    /// The `%q` argument class where the reference and this function part company: an argument
    /// that *begins* with a character only `$'…'` can carry, followed by a single quote. The
    /// reference writes the escape's characters inside the `'…'` segment it opened at the start,
    /// which is not reusable shell; we keep the `$'…'` segment, which round-trips. Approved
    /// deviation 1 (NOTES.md, Claude's review of the tip `a9ef70d`, 2026-11-10); the shape the
    /// review named is `001 ' 001`, and the class is the same for any leading control
    /// character. Claude's third round ruled the neighbouring shape the other way: where the
    /// reference only adds an empty `''` segment we now match it, and those two rows are in
    /// `the_ruled_rows_match_the_reference` and in the matrix.
    /// Every string here is what the two binaries answer: `cargo xtask gnu-run printf --
    /// '%q' ARG` for the reference's, `cargo xtask gvnix-run` for ours. Both are written out so
    /// the difference cannot drift or be "fixed" by accident.
    #[test]
    fn the_row_the_matrix_leaves_out_round_trips() {
        // approved deviation 1. The reference's first segment holds the characters
        // backslash, 0, 0, 1, so `eval` gives 7 bytes for a 3-byte argument.
        for (arg, ours, gnu) in [
            (
                b"\x01'\x01" as &[u8],
                r"''$'\001'\'''$'\001'",
                r"'\001'\'''$'\001'",
            ),
            (
                b"\x01'\x02" as &[u8],
                r"''$'\001'\'''$'\002'",
                r"'\001'\'''$'\002'",
            ),
            (
                b"\x02'\x01" as &[u8],
                r"''$'\002'\'''$'\001'",
                r"'\002'\'''$'\001'",
            ),
            (
                b"\x01a'\x02" as &[u8],
                r"''$'\001''a'\'''$'\002'",
                r"'\001''a'\'''$'\002'",
            ),
            // the same class with a control that has a short escape, and with an invalid byte
            (
                b"\t'\x02" as &[u8],
                r"''$'\t'\'''$'\002'",
                r"'\t'\'''$'\002'",
            ),
            (
                b"\xff'\x02" as &[u8],
                r"''$'\377'\'''$'\002'",
                r"'\377'\'''$'\002'",
            ),
        ] {
            assert_eq!(q(arg), ours, "{arg:?}");
            assert_ne!(ours, gnu, "{arg:?} is the difference itself");
        }
        // a quote at the end of the argument, or a printable after one: identical
        assert_eq!(q(b"\x01'"), r"''$'\001'\'''");
        assert_eq!(q(b"a'\x41"), "\"a'A\"");
    }

    /// The two rows Claude's third round ruled we must match: the reference emits an empty `''`
    /// segment before the text, and both answers read back as the argument. They are in the
    /// matrix as `q-empty-leading-segment-*`.
    #[test]
    fn the_ruled_rows_match_the_reference() {
        for (arg, want) in [
            (b"a'\x02" as &[u8], r"'''a'\'''$'\002'"),
            (b"a\x01'\x02" as &[u8], r"'''a'$'\001'\'''$'\002'"),
        ] {
            assert_eq!(q(arg), want, "{arg:?}");
        }
    }

    /// The predicate's edges: without a trailing character that needs escaping, with the quote
    /// first, or with a leading control character, the reference adds no empty segment.
    #[test]
    fn the_empty_leading_segment() {
        for (arg, want) in [
            (b"a'\x02b" as &[u8], r"'a'\'''$'\002''b'"),
            (b"'a\x02" as &[u8], r"''\''a'$'\002'"),
            (b"a\x02" as &[u8], r"'a'$'\002'"),
            (b"\x02'\x02" as &[u8], r"''$'\002'\'''$'\002'"),
        ] {
            assert_eq!(q(arg), want, "{arg:?}");
        }
    }

    /// Every expectation here is `cargo xtask gnu-run printf -- '%q' ARG`.
    #[test]
    fn matches_the_reference() {
        for (input, want) in [
            ("b", "b"),
            ("", "''"),
            ("hi there", "'hi there'"),
            ("$x", "'$x'"),
            (r"a\b", r"'a\b'"),
            ("it's", "\"it's\""),
            ("'", "\"'\""),
            ("''", "\"''\""),
            ("a'", "\"a'\""),
            ("'a", "\"'a\""),
            ("' a", "\"' a\""),
            ("'a'", "\"'a'\""),
            ("\u{1}", "''$'\\001'"),
            ("\u{1}\u{2}", "''$'\\001\\002'"),
            ("\t", "''$'\\t'"),
            ("\n", "''$'\\n'"),
            ("a\nb", "'a'$'\\n''b'"),
            ("\u{1}'", "''$'\\001'\\'''"),
            ("'\u{1}", "''\\'''$'\\001'"),
            ("''\u{1}", "''\\'''\\'''$'\\001'"),
            ("\u{1}''", "''$'\\001'\\'''\\'''"),
            ("'\u{1}'", "''\\'''$'\\001'\\'''"),
            ("\u{1}\u{1}'", "''$'\\001\\001'\\'''"),
            ("'\u{1}\u{1}", "''\\'''$'\\001\\001'"),
            // Claude's third round: the empty leading segment the reference emits. The
            // two rows that used to be an open question (`a ' 002`, `a 001 ' 002`) are
            // ordinary expectations now.
            ("a'\u{2}", r"'''a'\'''$'\002'"),
            ("a\u{1}'\u{2}", r"'''a'$'\001'\'''$'\002'"),
            (r"\'", r"'\'\'''"),
        ] {
            assert_eq!(q(input.as_bytes()), want, "{input:?}");
        }
    }
}
