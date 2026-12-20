//! GNU's text for the rows of `sum` (04 §9).
//!
//! ```text
//! 36979     1 a.txt     BSD: sum %05u, a space, the block count %5u, then the name
//! 542 1 a.txt           System V: sum %u, a space, the block count %u, then the name
//! 36979     1           the same input read from the stage input: no name at all
//! ```
//!
//! `run()` has already put the checksum in the row as its printed text (decimal; BSD
//! zero-padded to 5) and the block count in `size`, so nothing here formats either of them:
//! it lays out the line and appends the name when the row has one. A name is appended only
//! when an operand was given (spec card §7 pitfall 2): `sum -` names `-`, `sum < f` names
//! nothing, and the nameless line has no trailing space. The three checksums never escape a
//! name (the core's `checksum` module says the same for `cksum -a bsd|sysv`).

use gvnix_applet_api::prelude::*;
use std::io;

use crate::args::{Display, SumArgs};
use crate::schema::SUM;

pub struct SumText {
    /// The System V algorithm: `sum %u %u NAME`, with no width on either number.
    sysv: bool,
}

impl SumText {
    /// `None` for `--help`/`--version`, which write bytes rather than rows.
    pub fn new(a: &SumArgs) -> Option<SumText> {
        match a.display {
            Some(Display::Help) | Some(Display::Version) => None,
            None => Some(SumText { sysv: a.sysv }),
        }
    }

    /// The whole line for one row's fields, as `output_bsd`/`output_sysv` lay it out.
    ///
    /// `hash` is the checksum as printed (decimal; BSD zero-padded to 5), `size` the block
    /// count, and `name` the operand's name (`None` when the row has no `file`: the stage
    /// input read without an operand, which GNU leaves unnamed). The BSD block count takes a
    /// width of five (`%5u` is a minimum, so a wider count is not truncated); System V takes
    /// no width on either number.
    pub fn line(sysv: bool, hash: &[u8], size: u64, name: Option<&[u8]>) -> Vec<u8> {
        let mut out = Vec::with_capacity(hash.len() + 24);
        out.extend_from_slice(hash);
        out.push(b' ');
        if sysv {
            out.extend_from_slice(size.to_string().as_bytes());
        } else {
            out.extend_from_slice(format!("{size:5}").as_bytes());
        }
        if let Some(name) = name {
            out.push(b' ');
            out.extend_from_slice(name);
        }
        out.push(b'\n');
        out
    }
}

/// A field of the row as bytes: `Str` for what fits in a string, `Bytes` for a name that
/// does not (02 §2.1 — a path is never lossy-converted).
fn bytes_of<'a>(r: &RowRef<'a>, id: FieldId) -> Option<&'a [u8]> {
    match r.get(id) {
        Value::Str(s) => Some(s.as_bytes()),
        Value::Bytes(b) => Some(b),
        _ => None,
    }
}

impl TextFormatter for SumText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        // The row without a hash is not a line this applet produces; write nothing rather
        // than a line of empty columns.
        let Some(hash) = bytes_of(r, SUM::HASH) else {
            return Ok(());
        };
        let size = match r.get(SUM::SIZE) {
            Value::U64(n) => *n,
            _ => 0,
        };
        let line = Self::line(self.sysv, hash, size, bytes_of(r, SUM::FILE));
        w.write_all(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §7 pitfall 1: the BSD line is `sum %05u %5u NAME`, System V `%u %u NAME`.
    #[test]
    fn the_two_widths() {
        assert_eq!(
            SumText::line(false, b"36979", 1, Some(b"a.txt")),
            b"36979     1 a.txt\n"
        );
        assert_eq!(
            SumText::line(true, b"542", 1, Some(b"a.txt")),
            b"542 1 a.txt\n"
        );
    }

    /// Spec card §7 pitfall 2: no operand means no name and no trailing space.
    #[test]
    fn the_nameless_line() {
        assert_eq!(SumText::line(false, b"36979", 1, None), b"36979     1\n");
        assert_eq!(SumText::line(true, b"542", 1, None), b"542 1\n");
    }

    /// A block count of five or more digits is not truncated (`%5u` is a minimum width).
    #[test]
    fn a_wide_block_count() {
        assert_eq!(
            SumText::line(false, b"00000", 123456, None),
            b"00000 123456\n"
        );
    }

    /// The zero-padded BSD sum and the plain System V one, as the row holds them.
    #[test]
    fn the_sum_is_the_checksum_as_printed() {
        // `printf 'hello\n' | sum` is `36979     1`; a small BSD sum is zero-padded to 5.
        assert_eq!(SumText::line(false, b"00542", 1, None), b"00542     1\n");
        // System V prints `542 1` for the same input.
        assert_eq!(SumText::line(true, b"542", 1, None), b"542 1\n");
    }

    /// `--help`/`--version` have no formatter: they write bytes, not rows.
    #[test]
    fn display_has_no_formatter() {
        let a = SumArgs {
            operands: vec![],
            display: Some(Display::Help),
            sysv: false,
        };
        assert!(SumText::new(&a).is_none());
        let run = SumArgs {
            operands: vec![OsString::from("f")],
            display: None,
            sysv: true,
        };
        assert!(SumText::new(&run).is_some());
    }

    /// The formatter is what the applet publishes for a compute run, and not for a display.
    #[test]
    fn the_formatter_is_published() {
        use gvnix_applet_api::AppletImpl;
        use std::sync::Arc;
        let s = Arc::new(Schema::text());
        let run = SumArgs {
            operands: vec![OsString::from("f")],
            display: None,
            sysv: true,
        };
        assert!(crate::Sum::text_formatter(&run, &s).is_some());
        let help = SumArgs {
            operands: vec![],
            display: Some(Display::Help),
            sysv: false,
        };
        assert!(crate::Sum::text_formatter(&help, &s).is_none());
    }
}
