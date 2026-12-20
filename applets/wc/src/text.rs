//! GNU's text for the rows of `coreutils.wc@1` (04 §9): the counts right-aligned in one
//! shared column width, in the order newline, word, character, byte, maximum line length,
//! then the operand's name.
//!
//! The column width is not a property of the rows. GNU takes it from the *sizes of the
//! inputs* before reading any of them (its `get_input_fstatus` + `compute_number_width`,
//! spec card §7.2) — a fact about the file system that only `run` may ask for, while
//! `text_formatter` is given the arguments and the schema (04 §2). So the arguments carry
//! the cell that `run` fills at the point where GNU does its `stat` pass, and this
//! formatter reads it as it renders. That is the only state shared between the two, and
//! `CONTRACT_REQUEST.md` asks the core for a better way to express it.
//!
//! There is no text fast path here (04 §9.1): `wc` writes one row per input, so there is
//! nothing to be saved by byte-rendering them by hand, and the G4/G7 `[rows path]` runs go
//! through this formatter by construction.

use crate::schema::WC;
use crate::upstream::wc::{Show, TotalWhen};
use gvnix_applet_api::prelude::*;
use std::io::{self, Write};

/// The column width of the run, read from the invocation (`args::TextWidth`): `run` puts it
/// there before emitting any row, exactly as GNU computes it before printing any.
use crate::args::TextWidth;

pub struct WcText {
    show: Show,
    total: TotalWhen,
    width: TextWidth,
}

impl WcText {
    pub fn new(a: &crate::args::WcArgs) -> WcText {
        WcText {
            show: a.show,
            total: a.total,
            width: a.text.clone(),
        }
    }

    /// One count, right-aligned in the run's column width, preceded by a space except for
    /// the first column — GNU's `write_counts`, which alternates `"%*ju"` and `" %*ju"`.
    fn column<W: Write>(&self, w: &mut W, n: u64, first: &mut bool) -> io::Result<()> {
        if !*first {
            w.write_all(b" ")?;
        }
        *first = false;
        let digits = decimal(n);
        if let Some(pad) = self.width.width().checked_sub(digits.len()) {
            w.write_all(&vec![b' '; pad])?;
        }
        w.write_all(&digits)
    }

    /// The name after the counts: the operand as given, quoted only when it contains a
    /// newline (`strchr (file, '\n') ? quotef (file) : file`), or `total` for the total
    /// row — which has no name at all under `--total=only`.
    fn name<W: Write>(&self, v: &[Value], w: &mut W) -> io::Result<()> {
        if matches!(v.get(WC::IS_TOTAL as usize), Some(Value::Bool(true))) {
            return if self.total == TotalWhen::Only {
                Ok(())
            } else {
                w.write_all(b" total")
            };
        }
        let raw: &[u8] = match v.get(WC::FILE as usize) {
            Some(Value::Str(s)) => s.as_bytes(),
            Some(Value::Bytes(b)) => b,
            // No name: the standard input when no operand asked for it, which GNU prints
            // without one, and the total row under `--total=only`.
            _ => return Ok(()),
        };
        w.write_all(b" ")?;
        if raw.contains(&b'\n') {
            w.write_all(
                {
                    let os = crate::platform::os_from_bytes(raw);
                    quote_name(os.as_os_str(), QuoteStyle::ShellEscape)
                }
                .as_bytes(),
            )?;
        } else {
            w.write_all(raw)?;
        }
        Ok(())
    }

    /// The text of one row, from its values in schema order. `row` hands it the core's
    /// writer; the tests hand it a buffer.
    pub fn write_row<W: Write>(&self, v: &[Value], w: &mut W) -> io::Result<()> {
        let count = |id: u32, show: bool, first: &mut bool, w: &mut W| -> io::Result<()> {
            if !show {
                return Ok(());
            }
            let n = match v.get(id as usize) {
                Some(Value::U64(n)) => *n,
                // A field the run does not compute (a projection, spec card §4.3) has no
                // text. The core projects the rows; it does not ask for this rendering.
                _ => 0,
            };
            self.column(w, n, first)
        };
        let mut first = true;
        count(WC::LINES, self.show.lines, &mut first, w)?;
        count(WC::WORDS, self.show.words, &mut first, w)?;
        count(WC::CHARS, self.show.chars, &mut first, w)?;
        count(WC::BYTES, self.show.bytes, &mut first, w)?;
        count(
            WC::MAX_LINE_LENGTH,
            self.show.max_line_length,
            &mut first,
            w,
        )?;
        self.name(v, w)?;
        w.write_all(b"\n")
    }
}

impl TextFormatter for WcText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        self.write_row(r.values(), w)
    }
}

/// Decimal text, without a formatting dependency.
fn decimal(n: u64) -> Vec<u8> {
    let mut b = Vec::with_capacity(20);
    let mut v = n;
    loop {
        b.push(b'0' + (v % 10) as u8);
        v /= 10;
        if v == 0 {
            break;
        }
    }
    b.reverse();
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(file, lines, words, chars, bytes, max_line_length, is_total)`.
    fn values(file: Option<&[u8]>, c: [u64; 5], total: bool) -> Vec<Value> {
        vec![
            match file {
                Some(f) => Value::from_bytes(f),
                None => Value::Null,
            },
            Value::U64(c[0]),
            Value::U64(c[1]),
            Value::U64(c[2]),
            Value::U64(c[3]),
            Value::U64(c[4]),
            Value::Bool(total),
        ]
    }

    fn render(argv: &[&str], width: usize, v: &[Value]) -> String {
        let a = crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            .expect("parse");
        a.text.set(width);
        let mut out = Vec::new();
        WcText::new(&a).write_row(v, &mut out).expect("write");
        String::from_utf8(out).expect("utf-8")
    }

    #[test]
    fn default_columns_and_name() {
        assert_eq!(
            render(&[], 3, &values(Some(b"f.txt"), [13, 109, 0, 772, 0], false)),
            " 13 109 772 f.txt\n"
        );
        assert_eq!(
            render(&[], 1, &values(Some(b"empty.txt"), [0, 0, 0, 0, 0], false)),
            "0 0 0 empty.txt\n"
        );
    }

    #[test]
    fn column_order_is_always_lines_words_chars_bytes_length() {
        assert_eq!(
            render(&["-Lmw"], 1, &values(None, [1, 2, 3, 4, 5], false)),
            "2 3 5\n",
            "the flag order does not reorder the columns, and -c stays out"
        );
        assert_eq!(
            render(&["-lwmcL"], 1, &values(None, [1, 2, 3, 4, 5], false)),
            "1 2 3 4 5\n"
        );
    }

    #[test]
    fn single_count_and_no_name_for_the_implicit_input() {
        assert_eq!(
            render(&["-l"], 1, &values(None, [2, 0, 0, 0, 0], false)),
            "2\n",
            "`wc -l` with no operand: the counts, no name"
        );
        assert_eq!(
            render(&["-c"], 1, &values(Some(b"-"), [0, 0, 0, 6, 0], false)),
            "6 -\n",
            "…unless the operand said -"
        );
    }

    #[test]
    fn the_total_row_is_named_total_or_not_at_all() {
        assert_eq!(
            render(&["--total=always"], 1, &values(None, [3, 4, 0, 5, 0], true)),
            "3 4 5 total\n"
        );
        assert_eq!(
            render(
                &["--total=only", "-lwc"],
                1,
                &values(None, [31, 313, 0, 1887, 0], true)
            ),
            "31 313 1887\n",
            "--total=only prints no name"
        );
    }

    /// GNU quotes a name only when it contains a newline; a space is left as it is.
    #[test]
    fn a_name_with_a_newline_is_quoted() {
        assert_eq!(
            render(
                &["-l"],
                1,
                &values(Some(b"a\nb.txt"), [0, 0, 0, 0, 0], false)
            ),
            "0 'a'$'\\n''b.txt'\n"
        );
        assert_eq!(
            render(
                &["-l"],
                1,
                &values(Some(b"with space"), [0, 0, 0, 0, 0], false)
            ),
            "0 with space\n"
        );
        assert_eq!(
            render(
                &["-l"],
                1,
                &values(Some("ünïcòdé".as_bytes()), [0, 0, 0, 0, 0], false)
            ),
            "0 ünïcòdé\n",
            "the name is written as the bytes it is"
        );
    }

    #[test]
    fn padding_never_eats_the_number() {
        assert_eq!(
            render(&["-c"], 1, &values(None, [0, 0, 0, u64::MAX, 0], false)),
            "18446744073709551615\n"
        );
        assert_eq!(
            render(&["-c"], 0, &values(None, [0, 0, 0, 7, 0], false)),
            "7\n",
            "an unset cell means width 1"
        );
    }

    #[test]
    fn the_shared_cell_is_per_invocation() {
        let a = crate::args::parse(&crate::args::matches_for(&[]), &crate::args::ctx_for(&[]))
            .expect("parse");
        let b = a.clone();
        a.text.set(5);
        assert_eq!(b.text.width(), 5, "one run, one cell");
        assert_eq!(
            crate::args::parse(&crate::args::matches_for(&[]), &crate::args::ctx_for(&[]))
                .expect("parse")
                .text
                .width(),
            1,
            "another invocation has its own"
        );
    }
}
