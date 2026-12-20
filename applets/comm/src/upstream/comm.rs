// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! The parts of upstream `comm` that are pure: the option names, the line comparison, the
//! column separator rules from `uumain`, and the column/summary writers of `comm()`.
//!
//! Only the I/O is adapted — the writers take any `io::Write` (the stage's output, the text
//! formatter's `TextWriter`, or a byte batch of the fast path) instead of upstream's
//! `BufWriter<StdoutLock>`, and the comparison uses the core's one collator (`Collation`,
//! 02 §11.1) instead of uucore's. Where this copy answers like GNU coreutils 9.4 and not
//! like upstream, the line is marked `// gvnix:` and the item is listed in `UPSTREAM.md`.

use gvnix_applet_api::Collation;
use std::cmp::Ordering;
use std::io::{self, Write};

// upstream: vendor/uutils-coreutils/src/uu/comm/src/comm.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`mod options`), verbatim except for the two positional ids, which are ours (one `operands`
// argument, so `parse` can give GNU's own "missing operand" messages).
pub mod options {
    pub const COLUMN_1: &str = "1";
    pub const COLUMN_2: &str = "2";
    pub const COLUMN_3: &str = "3";
    pub const DELIMITER: &str = "output-delimiter";
    pub const DELIMITER_DEFAULT: &str = "\t";
    pub const OPERANDS: &str = "operands";
    pub const TOTAL: &str = "total";
    pub const ZERO_TERMINATED: &str = "zero-terminated";
    pub const CHECK_ORDER: &str = "check-order";
    pub const NO_CHECK_ORDER: &str = "nocheck-order";
    // gvnix: GNU has these two as well; upstream lets clap's default flags render them. We
    // declare them plain `SetTrue` flags, in GNU's order, so `parse` can place them where the
    // reference's option loop does — after an earlier value error, before the operand check
    // (review round 1, REQUIRED 1).
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// Compare two lines the way the input was ordered.
///
/// upstream's comment, kept because it is the reason this applet may not use a byte
/// comparison: "`sort` orders with the locale collation, and so do `join` and `ls`. Reading
/// that order back with a byte comparison rejects input that is in order and puts lines in
/// the wrong column, so `comm` has to measure it the same way."
///
// upstream: vendor/uutils-coreutils/src/uu/comm/src/comm.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`line_cmp`), adapted: the collation comes from the core (`Collation`, 02 §11.1) instead of
// uucore's process-global collator, so there is no `use_locale` flag to thread through.
pub fn line_cmp(coll: &Collation, a: &[u8], b: &[u8]) -> Ordering {
    coll.compare(a, b)
}

/// The column separator, from every `--output-delimiter=STR` given, in command-line order.
///
// upstream: vendor/uutils-coreutils/src/uu/comm/src/comm.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uumain`, the `all_delimiters` loop and the empty-STR rule).
/// - Two *identical* values are fine and only the difference is an error — upstream's
///   comment: "this check is very different from `.conflicts_with_self(true)`".
/// - An empty STR means the NUL byte: GNU keeps `col_sep_len = 1` and writes the C string's
///   terminator (`src/comm.c:474-479`, `writeline` at `src/comm.c:171-197`).
///
/// gvnix: GNU's message, without upstream's word "conflicting" — measured with
/// `cargo xtask gnu-run comm -- --output-delimiter=a --output-delimiter=b x y`, which prints
/// `comm: multiple output delimiters specified` and exits 1.
pub fn column_separator(values: &[Vec<u8>]) -> Result<Vec<u8>, &'static str> {
    match values.split_first() {
        // no `--output-delimiter` at all: the default, as upstream's `default_value`
        None => Ok(options::DELIMITER_DEFAULT.as_bytes().to_vec()),
        Some((first, rest)) => {
            if rest.iter().any(|v| v != first) {
                return Err("multiple output delimiters specified");
            }
            if first.is_empty() {
                Ok(vec![0])
            } else {
                Ok(first.clone())
            }
        }
    }
}

/// Which columns are printed, and how each one is indented.
///
/// The indentation is not a property of the column: GNU's `writeline` (`src/comm.c:171-197`)
/// puts one separator in front of a column-2 line for each *earlier column that is still
/// printed*, and two in front of a column-3 line, so `-1` moves columns 2 and 3 left.
///
// upstream: vendor/uutils-coreutils/src/uu/comm/src/comm.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`comm`'s `width_col_1`, `width_col_2`, `delim_col_2`, `delim_col_3`), adapted: the
// repeated strings are built once per run for all three columns, and the suppressed columns
// are remembered so `run` skips them instead of testing the flags inline.
pub struct Columns {
    /// The column separator, as `--output-delimiter` set it.
    sep: Vec<u8>,
    /// The bytes in front of column N (index 1..=3; index 0 is unused).
    indent: [Vec<u8>; 4],
    /// Whether column N is printed at all (index 1..=3).
    shown: [bool; 4],
}

impl Columns {
    pub fn new(suppress: [bool; 3], sep: &[u8]) -> Columns {
        let width_col_1 = usize::from(!suppress[0]);
        let width_col_2 = usize::from(!suppress[1]);
        Columns {
            sep: sep.to_vec(),
            indent: [
                Vec::new(),
                Vec::new(),
                sep.repeat(width_col_1),
                sep.repeat(width_col_1 + width_col_2),
            ],
            shown: [true, !suppress[0], !suppress[1], !suppress[2]],
        }
    }

    /// Whether a line of column `n` is printed (`-1`, `-2`, `-3` suppress one each).
    pub fn prints(&self, n: u8) -> bool {
        self.shown[usize::from(n)]
    }

    /// One line of column `n`, with its indentation, the line itself, and the line
    /// terminator. A line GNU read without a terminator still gets one: `readlinebuffer_delim`
    /// appends the delimiter to a final line that lacks it, which is what `line_cmp` then
    /// compares and `writeline` prints.
    ///
    /// upstream: `write_line_with_delimiter` writes `delim` then `line`; the terminator comes
    /// from the line itself there because upstream's reader keeps it in the buffer.
    pub fn write<W: Write>(&self, w: &mut W, n: u8, line: &[u8], term: u8) -> io::Result<()> {
        w.write_all(&self.indent[usize::from(n)])?;
        w.write_all(line)?;
        w.write_all(&[term])
    }

    /// The `--total` summary: the three counts, the separator between them, the word
    /// `total`, and the line terminator — never indented, whatever `-1`/`-2`/`-3` did
    /// (spec card §7.2).
    ///
    /// upstream: the same format, `"{total_col_1}{delim}{total_col_2}{delim}{total_col_3}{delim}total{line_ending}"`.
    pub fn write_total<W: Write>(&self, w: &mut W, counts: [u64; 3], term: u8) -> io::Result<()> {
        for (i, n) in counts.iter().enumerate() {
            if i > 0 {
                w.write_all(&self.sep)?;
            }
            // GNU prints the counts with `%zu` (`umaxtostr`): plain decimal.
            w.write_all(n.to_string().as_bytes())?;
        }
        w.write_all(&self.sep)?;
        w.write_all(b"total")?;
        w.write_all(&[term])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols(suppress: [bool; 3], sep: &[u8]) -> Columns {
        Columns::new(suppress, sep)
    }

    fn line(c: &Columns, n: u8, l: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        c.write(&mut out, n, l, b'\n').expect("write");
        out
    }

    /// GNU's `writeline`: column 1 is never indented, and columns 2 and 3 are indented once
    /// per earlier column that is still printed.
    #[test]
    fn the_indent_counts_the_columns_still_printed() {
        for (suppress, want) in [
            (
                [false, false, false],
                [b"\t\tc\n".to_vec(), b"\tb\n".to_vec()],
            ),
            ([true, false, false], [b"\tc\n".to_vec(), b"b\n".to_vec()]),
            ([false, true, false], [b"\tc\n".to_vec(), b"\tb\n".to_vec()]),
            ([true, true, false], [b"c\n".to_vec(), b"b\n".to_vec()]),
        ] {
            let c = cols(suppress, b"\t");
            assert_eq!(line(&c, 3, b"c"), want[0].clone(), "{suppress:?} column 3");
            assert_eq!(line(&c, 2, b"b"), want[1].clone(), "{suppress:?} column 2");
            assert_eq!(line(&c, 1, b"a"), b"a\n".to_vec(), "{suppress:?} column 1");
        }
    }

    /// `--output-delimiter=,` with two columns still printed: two separators before a shared
    /// line, one before a column-2 line.
    #[test]
    fn the_separator_is_what_the_option_said() {
        let c = cols([false, false, false], b",");
        assert_eq!(line(&c, 3, b"x"), b",,x\n".to_vec());
        assert_eq!(line(&c, 2, b"x"), b",x\n".to_vec());
    }

    #[test]
    fn a_suppressed_column_writes_nothing() {
        for n in 1..=3u8 {
            let mut s = [false; 3];
            s[usize::from(n) - 1] = true;
            let c = cols(s, b"\t");
            assert!(!c.prints(n), "column {n} with -{n}");
            for o in 1..=3u8 {
                assert_eq!(c.prints(o), o != n);
            }
        }
    }

    /// Spec card §7.2: the summary line is `<n1><sep><n2><sep><n3><sep>total<term>`, never
    /// indented, and terminated with the line delimiter (`-z` gives NUL).
    #[test]
    fn the_total_line() {
        let mut out = Vec::new();
        cols([false, false, false], b"\t")
            .write_total(&mut out, [1, 2, 3], b'\n')
            .expect("write");
        assert_eq!(out, b"1\t2\t3\ttotal\n".to_vec());
        let mut out = Vec::new();
        cols([true, true, true], b":")
            .write_total(&mut out, [0, 0, 0], 0)
            .expect("write");
        assert_eq!(out, b"0:0:0:total\0".to_vec());
        let mut out = Vec::new();
        cols([false, false, false], &[0])
            .write_total(&mut out, [u64::MAX, 0, 7], b'\n')
            .expect("write");
        assert_eq!(out, format!("{}\00\07\0total\n", u64::MAX).into_bytes());
    }

    /// The separator rules of `--output-delimiter`, including GNU's empty-STR-is-NUL.
    #[test]
    fn the_column_separator_follows_gnu() {
        assert_eq!(column_separator(&[]), Ok(b"\t".to_vec()));
        assert_eq!(column_separator(&[b",".to_vec()]), Ok(b",".to_vec()));
        assert_eq!(
            column_separator(&[b"x".to_vec(), b"x".to_vec()]),
            Ok(b"x".to_vec()),
            "identical values are not an error (measured: GNU prints normally)"
        );
        assert_eq!(
            column_separator(&[b"x".to_vec(), b"y".to_vec()]),
            Err("multiple output delimiters specified"),
            "GNU's wording, not upstream's 'multiple conflicting …'"
        );
        assert_eq!(
            column_separator(&[b"x".to_vec(), b"".to_vec()]),
            Err("multiple output delimiters specified")
        );
        assert_eq!(column_separator(&[b"".to_vec()]), Ok(vec![0]));
    }

    #[test]
    fn the_comparison_is_the_run_collation() {
        let coll = Collation::bytes();
        assert_eq!(line_cmp(&coll, b"a", b"b"), Ordering::Less);
        assert_eq!(line_cmp(&coll, b"a", b"a"), Ordering::Equal);
        assert_eq!(line_cmp(&coll, b"ab", b"a"), Ordering::Greater);
    }
}
