//! Code copied from uutils' `join` (MIT). Each item carries an `// upstream:` marker with
//! its source; a line that answers like GNU coreutils 9.4 and not like upstream carries
//! `// gvnix:`, and the reason is recorded in `UPSTREAM.md`.

use gvnix_applet_api::prelude::memchr;
use std::cmp::{Ordering, min};

/// How fields are separated: `Blanks` is the default (leading blanks ignored, any run of
/// blanks separates), `Byte(b)` exactly one occurrence of the byte `b`, `Line` none at all
/// (the whole line is one field — GNU's `-t ''`, which sets `tab = '\n'` and so skips both
/// branches of `xfields`, `src/join.c:270-272`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Blanks,
    Byte(u8),
    Line,
}

// upstream: vendor/uutils-coreutils/src/uu/join/src/join.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`OneByteSep::field_ranges`, `WhitespaceSep::field_ranges`, `LineSep::field_ranges`; the
// `Separator` trait and its generic `field_ranges` are collapsed into one function because
// upstream's fourth implementation, `MultiByteSep`, has no counterpart in the reference:
// `-t` refuses a separator of more than one byte, `src/join.c:558-562`).
/// Appends the field ranges of one line, as GNU's `xfields` (`src/join.c:272-308`), with
/// the terminator excluded (the reference's `lim` is `buffer + length - 1`, and
/// `readlinebuffer_delim` always puts the delimiter there). The ranges go into a buffer
/// the caller owns, because a `Vec` per line is an allocation per line (G10) where the
/// reference appends into the line's own array.
#[inline]
pub fn push_field_ranges(sp: Split, line: &[u8], out: &mut Vec<(u32, u32)>) {
    // `char *ptr = line->buf.buffer; char const *lim = ptr + line->buf.length - 1;
    //  if (ptr == lim) return;` (`src/join.c:274-278`): an empty line has **no fields
    // at all**, whichever separator the run uses. The return comes before both branches,
    // so it is written once here rather than repeated per `Split`; a `-t` run that
    // reached the `memchr` loop with it would answer one empty field instead, and that
    // difference shows in every unpairable or paired empty line, in `-o auto` (the field
    // count of an empty first line) and with `-e`.
    if line.is_empty() {
        return;
    }
    match sp {
        Split::Line => {
            // `-t ''` sets `tab` to `'\n'`, which takes neither branch (`:280`, `:286`),
            // and the fall-through `extract_field (line, ptr, lim - ptr)` (`:307`) makes
            // the whole line one field.
            out.push((0u32, line.len() as u32));
        }
        Split::Byte(b) => {
            // `for (; (sep = memchr (ptr, tab, lim - ptr)) != nullptr; ptr = sep + 1)`
            // then the final `extract_field` (`src/join.c:280-285`, `:307`): every byte
            // equal to the separator ends a field, so a trailing separator leaves an
            // empty last field.
            let mut start: usize = 0;
            loop {
                match memchr::memchr(b, &line[start..]) {
                    None => {
                        break;
                    }
                    Some(i) => {
                        out.push(((start as u32), ((start + i) as u32)));
                        start += i + 1;
                    }
                }
            }
            out.push(((start as u32), (line.len() as u32)));
        }
        Split::Blanks => {
            // `field_sep` is `isblank (ch) || ch == '\n'` (`src/system.h:161-165`): only
            // three bytes at or below a space separate fields, so one comparison rejects
            // the bytes that are field content. The walk is `xfields`' own: skip the
            // leading run (`src/join.c:289-291`), take a field to the next separator
            // (`:293-300`), skip the next run, and the fall-through to `extract_field`
            // (`:307`) records one empty last field for a line ending in a separator;
            // a line of only separators has no field at all. Short spans are scanned
            // directly: the lines `join` splits are far shorter than the setup a
            // vectorised search pays (measured on the card's benchmark, G10).
            let is_sep = |c: u8| c <= b' ' && (c == b' ' || c == b'\t' || c == b'\n');
            let len = line.len();
            let non_sep = |from: usize| -> usize {
                for (j, c) in line[from..].iter().enumerate() {
                    if !is_sep(*c) {
                        return from + j;
                    }
                }
                len
            };
            let field_end = |from: usize| -> usize {
                if len - from >= 96 {
                    return match memchr::memchr3(b' ', b'\t', b'\n', &line[from..]) {
                        Some(i) => from + i,
                        None => len,
                    };
                }
                for (j, c) in line[from..].iter().enumerate() {
                    if is_sep(*c) {
                        return from + j;
                    }
                }
                len
            };
            let mut p = non_sep(0);
            if p == len {
                // `while (field_sep (*ptr)) if (++ptr == lim) return;` (`:289-291`)
                return;
            }
            loop {
                let e = field_end(p);
                out.push(((p as u32), (e as u32)));
                if e == len {
                    // `if (sep == lim) return;` (`src/join.c:299-300`)
                    return;
                }
                p = non_sep(e + 1);
                if p == len {
                    // the fall-through to `extract_field (line, ptr, lim - ptr)`
                    // (`src/join.c:303`): a line ending in a blank has an empty last field.
                    out.push(((len as u32), (len as u32)));
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
/// The same as a function that answers with the list: the unit tests read the field
/// ranges of one line this way.
pub fn field_ranges(sp: Split, line: &[u8]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::<(u32, u32)>::new();
    push_field_ranges(sp, line, &mut out);
    out
}

// upstream: vendor/uutils-coreutils/src/uu/join/src/join.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`CaseInsensitiveSlice::cmp`), rewritten to GNU's `memcasecmp` + `keycmp` tail
// (`lib/memcasecmp.c:36-48`, `src/join.c:218-231`).
/// `-i`: compare two keys ignoring case. The reference folds each byte with `toupper`
/// (`lib/memcasecmp.c:44-46`, whose comment says it is so that `join -i` matches `sort -f`)
/// and compares only the first `min(len1, len2)` bytes, then the lengths
/// (`src/join.c:218-231`); upstream folds to *lower* case, which orders `a` against `[`
/// the other way round. See UPSTREAM.md, "Upstream bugs found".
pub fn cmp_folded(a: &[u8], b: &[u8]) -> Ordering {
    let up = |c: u8| -> u8 {
        if c.is_ascii_lowercase() {
            return c - 32;
        }
        c
    };
    let n = min(a.len(), b.len());
    for i in 0..n {
        let u1 = up(a[i]);
        let u2 = up(b[i]);
        if u1 != u2 {
            return if u1 < u2 {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
    }
    // `return (len1 > len2) - (len1 < len2);` (`src/join.c:229-231`)
    if a.len() != b.len() {
        return if a.len() < b.len() {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }
    Ordering::Equal
}

/// `keycmp`'s empty-key rule (`src/join.c:190-217`): a field that is missing **or**
/// zero-length is `beg = nullptr, len = 0`, and an empty key compares less than any
/// non-empty one, equal to another empty one.
pub fn key_edge(a: &[u8], b: &[u8]) -> Option<Ordering> {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Some(Ordering::Equal),
        (true, false) => Some(Ordering::Less),
        (false, true) => Some(Ordering::Greater),
        (false, false) => None,
    }
}

#[cfg(test)]
mod tests {
    // G3, requirement 4: the field splitter and the key comparison, tested
    // directly. Their shape is `xfields`/`keycmp` (`src/join.c:183-305`), and
    // `tests/golden/text.yaml` pins the same answers through the whole stage.
    use super::*;

    #[test]
    fn blanks_are_not_fields_of_their_own() {
        // `xfields` with `tab < 0` (`src/join.c:274-303`): leading blanks are
        // skipped, a run of blanks separates, a line of only blanks has no field
        // at all, and a line ending in a blank has an empty last field.
        assert_eq!(
            field_ranges(Split::Blanks, b"  a  b  "),
            [(2, 3), (5, 6), (8, 8)]
        );
        assert_eq!(field_ranges(Split::Blanks, b""), []);
        assert_eq!(field_ranges(Split::Blanks, b"   "), []);
        assert_eq!(field_ranges(Split::Blanks, b"\t\n \t"), []);
        // A newline inside a line (possible only with `-z`) separates like a
        // blank does: `field_sep` is `isblank (ch) || ch == '\n'`
        // (`src/system.h:161-165`).
        assert_eq!(
            field_ranges(Split::Blanks, b"a\nb c"),
            [(0, 1), (2, 3), (4, 5)]
        );
    }

    #[test]
    fn a_byte_separator_ends_a_field_at_every_occurrence() {
        // `src/join.c:271-273`: the field is the text before each `memchr` hit,
        // and the final `extract_field` at `:303` makes a trailing separator
        // leave an empty last field.
        assert_eq!(
            field_ranges(Split::Byte(b','), b"a,,b"),
            [(0, 1), (2, 2), (3, 4)]
        );
        assert_eq!(field_ranges(Split::Byte(b','), b"a,"), [(0, 1), (2, 2)]);
        // An empty line has no field even with `-t`: `xfields` returns at `:277-278`,
        // before the `memchr` loop.
        assert_eq!(field_ranges(Split::Byte(b','), b""), []);
        assert_eq!(field_ranges(Split::Byte(b','), b",a"), [(0, 0), (1, 2)]);
    }

    #[test]
    fn an_empty_separator_gives_one_field_per_line() {
        // `-t ''` sets the separator to `'\n'`, so both branches of `xfields`
        // are skipped and the whole line is one field (`src/join.c:270-272`,
        // `:303`); an empty line has none.
        assert_eq!(field_ranges(Split::Line, b"a b"), [(0, 3)]);
        assert_eq!(field_ranges(Split::Line, b""), []);
    }

    #[test]
    fn the_case_fold_is_upper_and_stops_at_the_shorter_key() {
        // `memcasecmp` folds with `toupper` (`lib/memcasecmp.c:44-46`) and
        // `keycmp` compares only `min(len1, len2)` bytes, then the lengths
        // (`src/join.c:218-231`). Folding up is what makes `join -i` agree with
        // `sort -f`: `a` is below `[`, not above it.
        assert_eq!(cmp_folded(b"a", b"["), Ordering::Less);
        assert_eq!(cmp_folded(b"ABC", b"abc"), Ordering::Equal);
        assert_eq!(cmp_folded(b"ab", b"abc"), Ordering::Less);
        assert_eq!(cmp_folded(b"b", b"A"), Ordering::Greater);
    }

    #[test]
    fn an_empty_key_is_below_every_other_and_equal_to_itself() {
        // `keycmp`'s first branch (`src/join.c:190-217`): a field that is missing
        // or zero-length is the same empty key.
        assert_eq!(key_edge(b"", b""), Some(Ordering::Equal));
        assert_eq!(key_edge(b"", b"x"), Some(Ordering::Less));
        assert_eq!(key_edge(b"x", b""), Some(Ordering::Greater));
        assert_eq!(key_edge(b"x", b"y"), None);
    }
}
