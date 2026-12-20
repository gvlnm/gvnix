//! GNU's text for the rows of `gvnix.grep@1` (04 §9): the file name, the line number,
//! the byte offset, and the content — separated by the character the reference uses for
//! that kind of output line, and terminated by the data's line terminator (spec card
//! §7 pitfalls 2 and 3).
//!
//! `grep.c`'s `print_line_head` (1141-1225) prints, in this order: the file name
//! followed by `filename_mask ? sep : 0` (`-Z` clears the mask: a NUL instead of the
//! separator), the line number and its separator, the byte offset and its separator,
//! then the content. `sep` is `:` for a selected line and `-` for a context line
//! (`SEP_CHAR_SELECTED`/`SEP_CHAR_REJECTED`); a row's `kind` field carries exactly
//! that distinction, and `kind == "separator"` is one of the three values §4 lists
//! because the group separator is a line of output of its own.
//!
//! There is no second text implementation: [`GrepText.write_row`] is what `run`'s §9.1
//! fast path calls too (04 §9.1: the bytes must be the formatter's).

use crate::args::GrepArgs;
use crate::args::ListMode;
use crate::args::PrefixMode;
use crate::schema::GREP;
use gvnix_applet_api::prelude::*;
use std::io;
use std::io::Write;

/// Which shape the rows of this run have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowMode {
    /// The default: one row per line of output.
    Lines,
    /// `-c`: one row per file, a count.
    Counts,
    /// `-l`/`-L`: one row per file, its name.
    Names,
}

/// What the arguments ask the text to look like. A copy of the flags, not a borrow:
/// `TextFormatter` is `Send` (04 §9).
pub struct GrepText {
    /// Whether a file-name prefix is printed (pitfall 2, grep.c:2988-2990).
    pub out_file: bool,
    /// `-Z`: a NUL where a separator would be, and the terminator of a `-l` name.
    pub null_names: bool,
    pub line_number: bool,
    pub byte_offset: bool,
    /// `-o`: the content of a row is its `match` field rather than its `line`.
    pub only_matching: bool,
    pub mode: RowMode,
    /// The data's line terminator (`-z`).
    pub eol: u8,
    /// `--group-separator=SEP` / `--no-group-separator`. An empty SEP still writes its
    /// newline (grep.c:1393-1397 prints `group_separator` then `'\n'`); `--no-group-
    /// separator` leaves `sep` empty and is the one case with no separator line at all.
    pub sep: Vec<u8>,
}

/// The prefix rule of pitfall 2 (grep.c:2988-2990): more than one operand, or `-r`.
/// `--label` does not force a prefix, measured: `grep --label=QQ ab < f` prints none.
pub fn out_file(a: &GrepArgs) -> bool {
    if a.prefix == PrefixMode::Show {
        return true;
    }
    if a.prefix == PrefixMode::Hide {
        return false;
    }
    1 < a.operands.len() || a.recursive
}

/// Which row shape the arguments ask for. `-q` overrides `-l`/`-L`, which override `-c`
/// (grep.c:2895-2902); a quiet run prints nothing, so it is described as the ordinary
/// line run.
pub fn row_mode(a: &GrepArgs) -> RowMode {
    if a.quiet {
        return RowMode::Lines;
    }
    if a.list != ListMode::No {
        return RowMode::Names;
    }
    if a.count {
        return RowMode::Counts;
    }
    RowMode::Lines
}

impl GrepText {
    pub fn new(a: &GrepArgs) -> GrepText {
        let sep = if a.sep_off {
            Vec::new()
        } else if !a.sep_custom {
            b"--".to_vec()
        } else {
            a.sep_text.to_vec()
        };
        GrepText {
            out_file: out_file(a),
            null_names: a.null_names,
            line_number: a.line_number,
            byte_offset: a.byte_offset,
            only_matching: a.only_matching,
            mode: row_mode(a),
            eol: if a.null_data { 0u8 } else { b'\n' },
            sep,
        }
    }

    /// The text of one row, from its values in schema order. `row` hands this the core's
    /// writer; `run`'s fast path hands it a buffer.
    pub fn write_row<W: Write>(self: &GrepText, v: &[Value], w: &mut W) -> io::Result<()> {
        if field_text(v, GREP::KIND) == "separator" {
            w.write_all(&self.sep)?;
            return w.write_all(b"\n");
        }
        // `:` after a selected line, `-` after a context line.
        let sep = if field_text(v, GREP::KIND) == "context" {
            b'-'
        } else {
            b':'
        };
        match self.mode {
            RowMode::Counts => {
                if let Some(n) = self.pref(v) {
                    w.write_all(&n)?;
                    w.write_all(&self.suffix(sep))?;
                }
                w.write_all(&decimal(field_num(v, GREP::COUNT)))?;
                return w.write_all(b"\n");
            }
            RowMode::Names => {
                // `-l`/`-L` print the name whatever the prefix rule is (grep.c:1931-1938,
                // which never looks at `out_file`), then `putchar ('\n' & filename_mask)`.
                w.write_all(&field_bytes(v, GREP::FILE))?;
                return w.write_all(&[if self.null_names { 0u8 } else { b'\n' }]);
            }
            RowMode::Lines => {}
        }
        if let Some(n) = self.pref(v) {
            w.write_all(&n)?;
            w.write_all(&self.suffix(sep))?;
        }
        if self.line_number {
            w.write_all(&decimal(field_num(v, GREP::LINENO)))?;
            w.write_all(&[sep])?;
        }
        if self.byte_offset {
            w.write_all(&decimal(field_num(v, GREP::BYTE_OFFSET)))?;
            w.write_all(&[sep])?;
        }
        w.write_all(&self.content(v))?;
        w.write_all(&[self.eol])
    }

    /// The separator-or-NUL that follows a name (`filename_mask ? sep : 0`).
    fn suffix(self: &GrepText, sep: u8) -> Vec<u8> {
        if self.null_names {
            return vec![0u8];
        }
        vec![sep]
    }

    /// The bytes a row prints as its content: the matched part with `-o`, the line
    /// otherwise.
    fn content(self: &GrepText, v: &[Value]) -> Vec<u8> {
        let id = if self.only_matching && self.mode == RowMode::Lines {
            GREP::MATCH
        } else {
            GREP::LINE
        };
        field_bytes(v, id)
    }

    /// The file-name prefix of a line row, or `None` when this row prints none. `run`
    /// blanks the `file` field for the one case the arguments do not decide: `grep -r
    /// PAT FILE` with a single operand that is not a directory prints no name
    /// (grep.c:1846-1848).
    fn pref(&self, v: &[Value]) -> Option<Vec<u8>> {
        if !self.out_file {
            return None;
        }
        let n = field_bytes(v, GREP::FILE);
        (!n.is_empty()).then_some(n)
    }
}

impl TextFormatter for GrepText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        self.write_row(r.values(), w)
    }
}

fn field_bytes(v: &[Value], id: u32) -> Vec<u8> {
    match v.get(id as usize) {
        Some(x) => match x.as_bytes() {
            Some(b) => b.to_vec(),
            None => Vec::new(),
        },
        None => Vec::new(),
    }
}

fn field_text(v: &[Value], id: u32) -> String {
    String::from_utf8_lossy(&field_bytes(v, id)).into_owned()
}

fn field_num(v: &[Value], id: u32) -> u64 {
    match v.get(id as usize) {
        Some(x) => x.as_u64().unwrap_or(0),
        None => 0,
    }
}

/// Decimal text, without a formatting dependency.
fn decimal(n: u64) -> Vec<u8> {
    let mut b = Vec::new();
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
