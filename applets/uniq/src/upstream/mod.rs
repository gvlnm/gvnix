// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// Code copied from `vendor/uutils-coreutils/src/uu/uniq/src/uniq.rs` (MIT) @
// `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` and adapted to the gvnix contract: no process
// I/O, no `uucore`, and no state hidden in a struct — the applet's `run` and its text
// formatter both ask these functions. The approach per item (verbatim / I/O-adapted / fresh
// + reason) is recorded in `applets/uniq/UPSTREAM.md`; every copied item carries its own
// `// upstream:` marker below, and anything that does not come from upstream carries a
// `// gvnix:` marker with its reason.

/// How a group of lines is separated from the next one.
// upstream: src/uu/uniq/src/uniq.rs (`enum Delimiters`), verbatim. GNU spells the same set
// in two tables — `--all-repeated[=none|prepend|separate]` (uniq.c:92-97) and
// `--group[=separate|prepend|append|both]` (uniq.c:123-128) — and which names each of
// those options accepts is `args.rs`'s argmatch, not this type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delimiters {
    Append,
    Prepend,
    Separate,
    Both,
    None,
}

/// What comparing two lines looks at: how many fields and characters to skip, how many
/// characters to compare, and whether case matters. GNU keeps the same in file-scope
/// variables (`skip_fields`, `skip_chars`, `check_chars`, `ignore_case`, uniq.c:46-72);
/// here `parse()` resolves them the way `uniq.c`'s option loop does, and the comparison
/// takes them explicitly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub skip_fields: usize,
    pub skip_chars: usize,
    /// `None` is "compare the rest of the line": GNU's `check_chars = SIZE_MAX`.
    // gvnix: an `Option` rather than the sentinel, so no comparison can overflow it.
    pub compare_at_most: Option<usize>,
    pub ignore_case: bool,
}

/// Where a line's key starts and ends, as upstream caches it per held line
/// (`struct LineMeta`, src/uu/uniq/src/uniq.rs).
#[derive(Clone, Copy, Debug, Default)]
pub struct Meta {
    pub key_start: usize,
    pub key_end: usize,
}

/// The key range of a line, written into a `Meta` (upstream's `build_meta`).
// upstream: src/uu/uniq/src/uniq.rs (`build_meta`, `key_bounds`, `skip_fields_offset`,
// `key_end_index`), adapted as marked in `key_range` below.
pub fn build_meta(k: &Keys, line: &[u8], meta: &mut Meta) {
    let (start, end) = key_range(k, line);
    meta.key_start = start;
    meta.key_end = end
}

impl Meta {
    pub fn zero() -> Meta {
        Meta {
            key_start: 0,
            key_end: 0,
        }
    }
}

/// The byte range of one line's key: `skip_fields` fields, then `skip_chars` further,
/// and at most `compare_at_most` bytes after that.
pub fn key_range(k: &Keys, line: &[u8]) -> (usize, usize) {
    let base = skip_fields_offset(k, line);
    let start = (base + k.skip_chars).min(line.len());
    // GNU counts BYTES here (`find_field`, uniq.c:255-279, adds `MIN (skip_chars, size -
    // i)` to a `char *`; `different`, uniq.c:283-288, truncates both lengths to
    // `check_chars` bytes), so there is no character counting and no locale question:
    // upstream's `char_prefix_len` and its `is_c_locale` flag are deliberately not used
    // (UPSTREAM.md; the measured pair is in NOTES.md).
    let end = match k.compare_at_most {
        None => line.len(),
        Some(limit) => start + limit.min(line.len() - start),
    };
    (start, end)
}

/// The offset of the field to compare: `skip_fields` fields, then the rest of the line.
// upstream: src/uu/uniq/src/uniq.rs (`skip_fields_offset`), kept except for the blank
// test, which is GNU's (marked on `field_sep` below).
pub fn skip_fields_offset(k: &Keys, line: &[u8]) -> usize {
    let mut idx = 0;
    for _ in 0..k.skip_fields {
        while idx < line.len() && field_sep(line[idx]) {
            idx += 1;
        }
        if idx >= line.len() {
            return line.len();
        }
        while idx < line.len() && !field_sep(line[idx]) {
            idx += 1;
        }
        if idx >= line.len() {
            return line.len();
        }
    }
    idx
}

/// A field separator, exactly GNU's `field_sep` (`src/system.h:159-163`): `isblank (ch)
/// || ch == '\n'` — a blank is a space or a TAB, and with `-z` a newline inside the
/// record separates fields too.
// gvnix: upstream tests `u8.is_ascii_whitespace`, which also takes `\r`, `\v` and `\f`,
// and that IS a behaviour difference: measured with the reference, `printf 'a b c\na\vb
// c\n' | uniq -f2` prints BOTH lines (GNU ends the second field at the space, so the
// keys ` c` and `vb c` differ), while upstream's blank rule would compare `\vc` with
// ` c` and print one. Spec card pitfall 2 repeats GNU's wording ("a run of blanks
// (usually spaces and/or TABs)"), so the reference's rule is the one ported: see
// UPSTREAM.md, "Upstream bugs found".
fn field_sep(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\n'
}

/// Whether two lines belong to the same group: equal-length keys with equal bytes,
/// ignoring ASCII case when `-i`.
// upstream: src/uu/uniq/src/uniq.rs (`keys_are_equal`), verbatim except that the caller
// passes the `Keys` (upstream keeps them in its `Uniq` struct) and the last `return`, which
// G2's clippy run drops (mechanical, no behaviour). The length test first is
// GNU's (`different`, uniq.c:281-296: `oldlen != newlen || memcmp`), and `-i` is
// GNU's `memcasecmp` (`lib/memcasecmp.c:29-45`), which folds with `toupper` byte by
// byte: in the locales the reference runs in, `toupper` maps ASCII letters only, which
// is `eq_ignore_ascii_case`.
pub fn keys_are_equal(ignore_case: bool, a: &[u8], am: &Meta, b: &[u8], bm: &Meta) -> bool {
    let (x, y) = (&a[am.key_start..am.key_end], &b[bm.key_start..bm.key_end]);
    if x.len() != y.len() {
        return false;
    }
    if ignore_case {
        return x.eq_ignore_ascii_case(y);
    }
    x == y
}

/// Whether a group separator goes before the line about to be printed: only for a
/// separator mode, only before the first line of a group, and (unlike `Prepend`/`Both`)
/// never before the first group printed.
// upstream: src/uu/uniq/src/uniq.rs (`should_print_delimiter`), verbatim with its
// comments (the leading `return` dropped for G2's clippy run, mechanical). It is GNU's rule for both option families — `--all-repeated[=prepend|separate]`
// (uniq.c:431-445, its `first_delimiter` flag) and `--group[=prepend|…]` (uniq.c:344-360,
// its `first_group_printed` flag) — and `Append` is `Separate` plus the one delimiter
// GNU adds after the last group (uniq.c:364-366).
pub fn should_print_delimiter(
    d: Delimiters,
    first_line_of_group: bool,
    first_line_printed: bool,
) -> bool {
    // if no delimiter option is selected then no other checks needed
    d != Delimiters::None
    // print delimiter only before the first line of a group, not between lines of a group
    // (`group_count == 1` in upstream, which is what `first_line_of_group` answers)
        && first_line_of_group
    // if at least one line has been output before current group then print delimiter
        && (
            first_line_printed
            // or if we need to prepend delimiter then print it even at the start of the output
            || d == Delimiters::Prepend
            // the 'both' delimit mode should prepend and append delimiters
            || d == Delimiters::Both
        )
}

/// Whether a trailing delimiter closes the output (`Append`, `Both`, and only when
/// something was printed at all).
// gvnix: split out of upstream's `write_uniq` tail (src/uu/uniq/src/uniq.rs, the
// `if (self.delimiters == Delimiters::Append || …) { writer.write_all(&[line_terminator])`
// block) so `run` and the text formatter ask one question. GNU's condition is the same in
// both of its branches (uniq.c:364-366, uniq.c:464-466).
pub fn prints_trailing_delimiter(d: Delimiters, first_line_printed: bool) -> bool {
    (d == Delimiters::Append || d == Delimiters::Both) && first_line_printed
}

/// Which lines of a group a run prints: GNU's three flags `output_unique`,
/// `output_first_repeated`, `output_later_repeated` (uniq.c:74-79), which its `writeline`
/// consults as `linecount == 0 ? output_unique : !match ? output_first_repeated
/// : output_later_repeated` (uniq.c:303-307).
// gvnix: fresh, because the names are the reference's; the decision is the same as
// upstream's `(group_count == 1 && !self.repeats_only) || (group_count > 1 &&
// !self.uniques_only)` (its group-end test) plus the unconditional emission inside a
// group when `all_repeated`. `run` asks it in two places (spec card pitfalls 3 and 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Which {
    /// Print a group that had one line only. Default on; off with `-d`, `-D`,
    /// `--all-repeated`.
    pub unique: bool,
    /// Print the first line of a group with several. Default on; off with `-u`.
    pub first_repeated: bool,
    /// Print the second and later lines of a group. Default off; on with `-D`,
    /// `--all-repeated`, `--group`.
    pub later_repeated: bool,
}

/// GNU's starting state (`output_unique = output_first_repeated = true`,
/// `output_later_repeated = false`, uniq.c:497-505).
pub const DEFAULT_WHICH: Which = Which {
    unique: true,
    first_repeated: true,
    later_repeated: false,
};

/// Whether the line that ends a group is printed: a group of one line by `unique`,
/// the first line of a longer group by `first_repeated` (the reference reaches this
/// branch with `match_count == 0` and `match_count > 0` respectively, uniq.c:447-455).
pub fn prints_group_end(w: &Which, group_count: usize) -> bool {
    if group_count == 1 {
        w.unique
    } else {
        w.first_repeated
    }
}

/// GNU's `-c` prefix: the count right-aligned in seven columns and a following space; a
/// count wider than seven prints in full, still followed by one space.
// upstream: src/uu/uniq/src/uniq.rs (`build_count_prefix`, `COUNT_PREFIX_WIDTH`,
// `COUNT_PREFIX_BUF_SIZE`), verbatim. GNU's is `printf ("%7" PRIuMAX " ", linecount +
// 1)` (uniq.c:309-310).
pub fn build_count_prefix(count: usize, buf: &mut [u8; 32]) -> &[u8] {
    let mut digits_buf: [u8; 20] = [0; 20];
    let mut value = count;
    let mut idx = digits_buf.len();

    if value == 0 {
        idx -= 1;
        digits_buf[idx] = b'0';
    } else {
        while value > 0 {
            idx -= 1;
            digits_buf[idx] = b'0' + (value % 10) as u8;
            value /= 10;
        }
    }

    let digits = &digits_buf[idx..];
    let width = 7;

    if digits.len() <= width {
        let pad = width - digits.len();
        buf[..pad].fill(b' ');
        buf[pad..pad + digits.len()].copy_from_slice(digits);
        buf[width] = b' ';
        &buf[..=width]
    } else {
        buf[..digits.len()].copy_from_slice(digits);
        buf[digits.len()] = b' ';
        &buf[..=digits.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key range of a line, as `key_range` answers it for one `-f` skip: the offset
    /// lands between the skipped field and the next one, so the separator is part of the
    /// key (GNU's `find_field`, uniq.c:255-279, returns the pointer after the field).
    #[test]
    fn skip_one_field_starts_at_the_separator() {
        let k = Keys {
            skip_fields: 1,
            skip_chars: 0,
            compare_at_most: None,
            ignore_case: false,
        };
        assert_eq!(key_range(&k, b"a b c"), (1, 5));
        // TAB is a blank as well (`isblank`, system.h:159-163).
        assert_eq!(key_range(&k, b"a\tb"), (1, 3));
        // A run of blanks counts as ONE separator, and leading blanks are skipped as
        // field one: `uniq -f1` on "  a" compares "a".
        assert_eq!(key_range(&k, b"  a b"), (3, 5));
        // A line with fewer fields than asked for has an empty key at its end (GNU
        // returns the end of the line, and `different` then compares nothing).
        assert_eq!(key_range(&k, b""), (0, 0));
        assert_eq!(key_range(&k, b"a"), (1, 1));
        assert_eq!(key_range(&k, b"a b"), (1, 3));
        assert_eq!(key_range(&k, b"a   "), (1, 4));
    }

    /// With `-z`, a newline INSIDE the record separates fields: `field_sep` is
    /// `isblank (ch) || ch == '\n'` whatever the delimiter is (system.h:159-163).
    #[test]
    fn a_newline_separates_fields_under_dash_z() {
        let k = Keys {
            skip_fields: 1,
            skip_chars: 0,
            compare_at_most: None,
            ignore_case: false,
        };
        assert_eq!(key_range(&k, b"a\nb"), (1, 3));
        assert_eq!(build_meta_of(&k, b"a\nb"), (1, 3));
        // `\v`, `\f` and `\r` are NOT blanks (upstream tests `is_ascii_whitespace`,
        // which takes them): the whole line is ONE field, so the key is empty.
        for b in [0x0b, 0x0c, 0x0d] {
            let line: Vec<u8> = vec![b'a', b as u8, b'b'];
            assert_eq!(
                key_range(&k, line.as_slice()),
                (3, 3),
                "byte {b:?} is not a blank"
            );
        }
    }

    fn build_meta_of(k: &Keys, line: &[u8]) -> (usize, usize) {
        let mut m = Meta::zero();
        build_meta(k, line, &mut m);
        (m.key_start, m.key_end)
    }

    /// `-s` adds characters after the fields ("fields are skipped before chars", uniq.c
    /// after_help), and both saturate at the end of the line rather than wrapping.
    #[test]
    fn skip_fields_then_skip_chars_then_check_chars() {
        let k = Keys {
            skip_fields: 1,
            skip_chars: 1,
            compare_at_most: Some(2),
            ignore_case: false,
        };
        // "a bcd e": the key would start at 1, one char further is 2, two bytes is 4.
        assert_eq!(key_range(&k, b"a bcd e"), (2, 4));
        // Past the end: an empty key, never a range that runs over it.
        assert_eq!(key_range(&k, b"ab"), (2, 2));
        assert_eq!(key_range(&k, b"a b"), (2, 3));
        // SIZE_MAX from a huge `-w` keeps the whole rest of the line.
        let big = Keys {
            skip_fields: 0,
            skip_chars: 0,
            compare_at_most: Some(usize::MAX),
            ignore_case: false,
        };
        assert_eq!(key_range(&big, b"abc"), (0, 3));
    }

    /// Two lines are in one group when their keys have the same length and the same bytes
    /// (uniq.c:281-296 `different`: the length test first, then `memcmp`).
    #[test]
    fn keys_compare_by_bytes_after_the_length_test() {
        let k = Keys {
            skip_fields: 0,
            skip_chars: 0,
            compare_at_most: None,
            ignore_case: false,
        };
        let am = build_meta_of(&k, b"abc");
        assert_eq!(am, (0, 3));
        assert!(keys_are_equal(
            false,
            b"abc",
            &Meta {
                key_start: 0,
                key_end: 3
            },
            b"abc",
            &Meta {
                key_start: 0,
                key_end: 3
            }
        ));
        assert!(!keys_are_equal(
            false,
            b"abc",
            &Meta {
                key_start: 0,
                key_end: 3
            },
            b"abd",
            &Meta {
                key_start: 0,
                key_end: 3
            }
        ));
        // Equal bytes at different positions in the line: only the key is compared.
        assert!(keys_are_equal(
            false,
            b"zzabc",
            &Meta {
                key_start: 2,
                key_end: 5
            },
            b"abc",
            &Meta {
                key_start: 0,
                key_end: 3
            }
        ));
        // Same key, different total length: still one group (`-w` and the key bounds are
        // what decides, not the line).
        assert!(keys_are_equal(
            false,
            b"abc!!",
            &Meta {
                key_start: 0,
                key_end: 3
            },
            b"abc?",
            &Meta {
                key_start: 0,
                key_end: 3
            }
        ));
    }

    /// `-i` is GNU's `memcasecmp` (lib/memcasecmp.c:29-45): `toupper` byte by byte, which
    /// in the reference's locales folds ASCII letters only. Invalid UTF-8 and multi-byte
    /// characters compare as bytes.
    #[test]
    fn ignore_case_folds_ascii_only() {
        assert!(keys_are_equal(
            true,
            b"AbC",
            &Meta {
                key_start: 0,
                key_end: 3
            },
            b"aBc",
            &Meta {
                key_start: 0,
                key_end: 3
            }
        ));
        assert!(!keys_are_equal(
            false,
            b"AbC",
            &Meta {
                key_start: 0,
                key_end: 3
            },
            b"aBc",
            &Meta {
                key_start: 0,
                key_end: 3
            }
        ));
        // "Á" (0xc3 0x81) is not folded with either byte: the same bytes match, different
        // bytes do not, with or without `-i`.
        assert!(keys_are_equal(
            true,
            b"\xc3\x81",
            &Meta {
                key_start: 0,
                key_end: 2
            },
            b"\xc3\x81",
            &Meta {
                key_start: 0,
                key_end: 2
            }
        ));
        assert!(!keys_are_equal(
            true,
            b"\xc3\x81",
            &Meta {
                key_start: 0,
                key_end: 2
            },
            b"\xc3\xa1",
            &Meta {
                key_start: 0,
                key_end: 2
            }
        ));
    }

    /// GNU's `-c` prefix is `printf "%7ju "` (uniq.c:309-310): right-aligned in seven
    /// columns plus one space; a count wider than seven is printed in full.
    #[test]
    fn the_count_prefix_is_seven_wide() {
        let p = |n: usize| {
            let mut b: [u8; 32] = [0; 32];
            build_count_prefix(n, &mut b).to_vec()
        };
        assert_eq!(p(1), b"      1 ");
        assert_eq!(p(1234567), b"1234567 ");
        assert_eq!(p(12345678), b"12345678 ");
        assert_eq!(p(0), b"      0 ");
        assert_eq!(p(usize::MAX), b"18446744073709551615 ");
    }

    /// The separator table (upstream's `should_print_delimiter`, which is GNU's rule for
    /// both option families): only for a separator mode, only before the first line of a
    /// group, and never before the FIRST group unless the mode prepends.
    #[test]
    fn the_separator_table() {
        for d in [
            Delimiters::Append,
            Delimiters::Separate,
            Delimiters::Prepend,
            Delimiters::Both,
            Delimiters::None,
        ] {
            for group in [true, false] {
                for printed in [true, false] {
                    let want = d != Delimiters::None
                        && group
                        && (printed || d == Delimiters::Prepend || d == Delimiters::Both);
                    assert_eq!(
                        should_print_delimiter(d, group, printed),
                        want,
                        "{d:?} group={group} printed={printed}"
                    );
                }
            }
        }
    }

    /// The trailing delimiter closes `append`/`both` only, and only when anything was
    /// printed at all (uniq.c:364-366).
    #[test]
    fn the_trailing_delimiter_table() {
        for d in [Delimiters::Append, Delimiters::Both] {
            assert!(prints_trailing_delimiter(d, true), "{:?}", d);
            assert!(!prints_trailing_delimiter(d, false), "{:?}", d);
        }
        for d in [Delimiters::Prepend, Delimiters::Separate, Delimiters::None] {
            assert!(!prints_trailing_delimiter(d, true), "{:?}", d);
        }
    }

    /// Which lines of a group print (uniq.c:318-324 `writeline`).
    #[test]
    fn the_group_end_asks_the_right_flag() {
        assert!(prints_group_end(&DEFAULT_WHICH, 1));
        assert!(prints_group_end(&DEFAULT_WHICH, 3));
        // `-u`: a group's first line is not printed.
        let u = Which {
            unique: true,
            first_repeated: false,
            later_repeated: false,
        };
        assert!(prints_group_end(&u, 1));
        assert!(!prints_group_end(&u, 2));
        // `-d`: a lone line is not printed.
        let d = Which {
            unique: false,
            first_repeated: true,
            later_repeated: false,
        };
        assert!(!prints_group_end(&d, 1));
        assert!(prints_group_end(&d, 2));
    }
}
