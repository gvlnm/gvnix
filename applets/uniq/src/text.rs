use crate::args::UniqArgs;
use crate::schema::{SEP, UNIQ};
use crate::upstream::Delimiters;
use crate::upstream::{build_count_prefix, prints_trailing_delimiter};
use gvnix_applet_api::prelude::*;
use std::io;

/// The line terminator of a run: NUL with `-z`, a newline otherwise (spec card §2).
pub fn terminator(a: &UniqArgs) -> u8 {
    if a.zero { 0 } else { b'\n' }
}

/// GNU's text of a run: the lines it prints, the group separators around them, and the
/// `-c` prefixes. This is the ONE renderer that `run`'s text fast path (04 §9.1) and
/// `UniqText` (04 §9) call — the bytes are built into one buffer and handed over, which
/// is what keeps the two paths byte-identical (G4 and G7 run every case twice,
/// `GVNIX_TEST_FORCE_ROWS=1`, for exactly that).
///
/// It is a writer, not a decider: the caller says whether a line is separated. That is not
/// a choice — in GNU the question is answered about the lines READ, not about the lines
/// printed (a group starts at every line that differs from the line before it,
/// `check_file`: uniq.c:375-379 for `--group`, uniq.c:431-443 for `--all-repeated`), and
/// a formatter handed the lines of `a a b a a` cannot tell them from the lines of
/// `a a a a`: four equal lines either way, a separator between the first pair and none
/// between the second. `run` is reading the input, so `run` decides (`run.rs::Sep`); the
/// byte path passes the answer to [`Renderer::emit`] and the row path receives it as a
/// side row (`schema::SEP`). What stays here is the one bit that is genuinely about the
/// output: whether anything has been printed, which decides the trailing separator
/// (`--group=append|both`).
pub struct Renderer {
    delimiters: Delimiters,
    /// `-c` prints the prefix. The text shows what the FLAGS select, never a field that
    /// only exists because a query named it (spec card §4.3, as `applets/uname` does).
    count: bool,
    term: u8,
    printed: bool,
}

impl Renderer {
    pub fn new(a: &UniqArgs) -> Renderer {
        Renderer {
            delimiters: a.delimiters,
            count: a.count,
            term: terminator(a),
            printed: false,
        }
    }

    /// Appends one output line — the separator the caller asked for, the `-c` prefix, the
    /// line, and its terminator, which GNU always writes because `linebuffer.c:48-57`
    /// appends the delimiter to a final line that had none (spec card §7 pitfall 1).
    ///
    /// `sep` is whether a group separator goes before this line, and it is the caller's
    /// answer, not a question asked here (see the struct's note). The single writer of
    /// output bytes for both paths (04 §9.1).
    pub fn emit(&mut self, out: &mut Vec<u8>, line: &[u8], count: u64, sep: bool) {
        if sep {
            out.push(self.term);
        }
        if self.count {
            let mut buf: [u8; 32] = [0; 32];
            out.extend_from_slice(build_count_prefix(count as usize, &mut buf));
        }
        out.extend_from_slice(line);
        out.push(self.term);
        self.printed = true;
    }

    /// The trailing delimiter that closes `--group=append` and `--group=both`
    /// (uniq.c:364-366, the same tail as upstream's `write_uniq`).
    pub fn finish(&mut self, out: &mut Vec<u8>) {
        if prints_trailing_delimiter(self.delimiters, self.printed) {
            out.push(self.term);
        }
    }
}

/// `uniq`'s GNU rendering of its rows (04 §9): no header, one line per row.
pub struct UniqText {
    r: Renderer,
    /// A separator the run asked for and the next row has not taken yet. It arrives as a
    /// side row (`schema::SEP`), never as a field of the data row.
    sep: bool,
}

impl UniqText {
    pub fn new(a: &UniqArgs) -> UniqText {
        UniqText {
            r: Renderer::new(a),
            sep: false,
        }
    }
}

impl TextFormatter for UniqText {
    /// The row's line, through the SAME renderer the byte path uses (04 §9.1: never a
    /// second implementation). A `count` the row does not carry reads as zero: `-c`
    /// keeps the field in the mask, so that case is only reachable when a query narrowed
    /// the row away from this formatter anyway.
    ///
    /// A side row of `schema::SEP` is not data: it is `run`'s answer to where a group
    /// separator goes, carried in order with the rows because the rows themselves cannot
    /// say (`Renderer`'s note, `schema::SEP`).
    fn row(&mut self, r: &RowRef, w: &mut TextWriter) -> io::Result<()> {
        if r.schema().id == SEP.id {
            if matches!(r.values().first(), Some(Value::Bool(true))) {
                self.sep = true;
            }
            return Ok(());
        }
        let line = r.get(UNIQ::LINE).as_bytes().unwrap_or_default();
        let n = r.get(UNIQ::COUNT).as_u64().unwrap_or(0);
        let sep = std::mem::take(&mut self.sep);
        let mut buf: Vec<u8> = Vec::new();
        self.r.emit(&mut buf, line, n, sep);
        w.write_all(&buf)
    }

    fn footer(&mut self, w: &mut TextWriter) -> io::Result<()> {
        let mut buf: Vec<u8> = Vec::new();
        self.r.finish(&mut buf);
        w.write_all(&buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::{DEFAULT_WHICH, Delimiters, Keys, Which};

    /// The arguments of a run: `Renderer` reads `keys`, `delimiters`, `count` and `zero`
    /// only, because the TEXT is what the FLAGS select — never a field a query named
    /// (spec card §4.3, as `applets/uname` does).
    fn mk(delimiters: Delimiters, count: bool, zero: bool, which: Which) -> UniqArgs {
        UniqArgs {
            which,
            delimiters,
            keys: Keys {
                skip_fields: 0,
                skip_chars: 0,
                compare_at_most: None,
                ignore_case: false,
            },
            count,
            zero,
            operands: Vec::new(),
            display: None,
        }
    }

    /// The bytes a run renders: the same `Renderer` the text fast path of `run` writes
    /// through and `UniqText` calls (04 §9.1 — one implementation, so G4's `[rows path]`
    /// runs cannot drift from the byte path). `lines` are the lines the run decided to
    /// print, in order, each with the separator the RUN asked for before it and the group
    /// size it hands the renderer (`matches + 1`): this is a writer's test, so the group
    /// question is answered by the caller here exactly as `run.rs::Sep` answers it.
    fn render(a: &UniqArgs, lines: &[(&str, bool)], count: usize) -> String {
        let mut r = Renderer::new(a);
        let mut out: Vec<u8> = Vec::new();
        for (line, sep) in lines {
            r.emit(&mut out, line.as_bytes(), count as u64, *sep);
        }
        r.finish(&mut out);
        String::from_utf8(out).expect("the rendering of ASCII lines is UTF-8")
    }

    const ALL: Which = Which {
        unique: true,
        first_repeated: true,
        later_repeated: true,
    };
    const REPEATED: Which = Which {
        unique: false,
        first_repeated: true,
        later_repeated: true,
    };

    /// The same lines with no separator asked for before any of them.
    fn plain<'a>(lines: &[&'a str]) -> Vec<(&'a str, bool)> {
        lines.iter().map(|l| (*l, false)).collect()
    }

    #[test]
    fn the_default_merges_adjacent_lines_only() {
        // spec card §1 and pitfall 3: `a b a` stays three lines
        assert_eq!(
            render(
                &mk(Delimiters::None, false, false, DEFAULT_WHICH),
                &plain(&["a", "b", "a"]),
                1
            ),
            "a\nb\na\n"
        );
    }

    #[test]
    fn every_line_gets_its_terminator() {
        // linebuffer appends a delimiter the input's last line never had (spec card §7)
        assert_eq!(
            render(
                &mk(Delimiters::None, false, false, DEFAULT_WHICH),
                &plain(&["x"]),
                1
            ),
            "x\n"
        );
    }

    #[test]
    fn the_count_prefix_precedes_the_line() {
        // `printf "%7ju "` (uniq.c:309-310); a count wider than seven prints in full
        let a = mk(Delimiters::None, true, false, DEFAULT_WHICH);
        assert_eq!(render(&a, &plain(&["a"]), 3), "      3 a\n");
        assert_eq!(render(&a, &plain(&["a"]), 12345678), "12345678 a\n");
        assert_eq!(render(&a, &plain(&["a"]), 0), "      0 a\n");
    }

    #[test]
    fn the_all_repeated_separators() {
        // `--all-repeated[=none|prepend|separate]`: `none` is what the short `-D` asks for
        let no_sep = &[
            (("c"), false),
            (("c"), false),
            (("g"), false),
            (("g"), false),
        ][..];
        assert_eq!(
            render(&mk(Delimiters::None, false, false, REPEATED), no_sep, 2),
            "c\nc\ng\ng\n"
        );
        // the separator before the second group's first line is what the run asks for
        let sep = &[
            (("c"), false),
            (("c"), false),
            (("g"), true),
            (("g"), false),
        ][..];
        assert_eq!(
            render(&mk(Delimiters::Separate, false, false, REPEATED), sep, 2),
            "c\nc\n\ng\ng\n"
        );
        let pre = &[(("c"), true), (("c"), false), (("g"), true), (("g"), false)][..];
        assert_eq!(
            render(&mk(Delimiters::Prepend, false, false, REPEATED), pre, 2),
            "\nc\nc\n\ng\ng\n"
        );
    }

    #[test]
    fn separated_groups_of_equal_lines() {
        // the review's input, `a a b a a` with `--all-repeated=separate`: the four lines
        // are equal, so only the input says the third one starts a new group and gets the
        // separator. The renderer is told, and writes GNU's bytes; `a a a a` (no separator
        // asked for) is the same four lines and gets none.
        let a = mk(Delimiters::Separate, false, false, REPEATED);
        assert_eq!(
            render(
                &a,
                &[("a", false), ("a", false), ("a", true), ("a", false)],
                2
            ),
            "a\na\n\na\na\n"
        );
        assert_eq!(render(&a, &plain(&["a", "a", "a", "a"]), 2), "a\na\na\na\n");
    }

    #[test]
    fn the_group_separators_and_the_tail() {
        // `--group[=separate|prepend|append|both]`, and the one delimiter GNU adds after
        // the last group (uniq.c:364-366) — only when anything was printed at all.
        let sep = &[("a", false), ("b", true)][..];
        assert_eq!(
            render(&mk(Delimiters::Separate, false, false, ALL), sep, 1),
            "a\n\nb\n"
        );
        let pre = &[("a", true), ("b", true)][..];
        assert_eq!(
            render(&mk(Delimiters::Prepend, false, false, ALL), pre, 1),
            "\na\n\nb\n"
        );
        assert_eq!(
            render(&mk(Delimiters::Append, false, false, ALL), sep, 1),
            "a\n\nb\n\n"
        );
        assert_eq!(
            render(&mk(Delimiters::Both, false, false, ALL), pre, 1),
            "\na\n\nb\n\n"
        );
        // nothing printed: no trailing delimiter
        assert_eq!(
            render(
                &mk(Delimiters::Both, false, false, DEFAULT_WHICH),
                &plain(&[]),
                1
            ),
            ""
        );
    }

    #[test]
    fn the_zero_terminated_rendering() {
        // `-z` makes NUL the record separator, so the group separators are NUL as well
        let a = mk(Delimiters::Separate, false, true, ALL);
        let out = {
            let mut r = Renderer::new(&a);
            let mut out: Vec<u8> = Vec::new();
            for (line, sep) in [("a", false), ("b", true)] {
                r.emit(&mut out, line.as_bytes(), 1, sep);
            }
            r.finish(&mut out);
            out
        };
        assert_eq!(out, b"a\0\0b\0");
    }

    #[test]
    fn the_terminator_of_a_run() {
        assert_eq!(
            terminator(&mk(Delimiters::None, false, false, DEFAULT_WHICH)),
            0x0a
        );
        assert_eq!(
            terminator(&mk(Delimiters::None, false, true, DEFAULT_WHICH)),
            0
        );
    }
}
