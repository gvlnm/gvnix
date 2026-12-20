//! GNU's text for the rows of `coreutils.date@1` (04 §9).
//!
//! `run()` has already formatted the instant — the row's `text` is exactly what GNU writes
//! for that date with this run's format — so the formatter has one job: write that text
//! and end the line. It must not format anything again: the format is a `+FORMAT` string
//! that may hold no two renderings of the same instant identically (`%s` against a `%-N`,
//! say), and a second run would be a second implementation to keep byte-identical.
//!
//! There is no header and no footer: `date` writes one line per date and nothing else. A
//! `--sql`/`WHERE` that drops a row drops its line with it (04 §2.2), and a formatter that
//! sees a subset of the rows still writes each of them the same way, which is the point of
//! putting the text in the row.

use crate::schema::DATE;
use gvnix_applet_api::prelude::*;
use std::io;

pub struct DateText;

impl DateText {
    pub fn new() -> DateText {
        DateText
    }
}

impl TextFormatter for DateText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        // `text` is present in every mask (§4.1), so it is always set; a `Null` is the
        // one case where there is nothing to write, and the line still ends.
        // `text` is present in every mask (§4.1), so it is always set; a value with no
        // bytes (a `Null`) writes nothing but still ends the line.
        if let Some(b) = r.get(DATE::TEXT).as_bytes() {
            w.write_all(b)?;
        }
        w.write_all(b"\n")
    }
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing;

    /// The formatter writes the row's text and one newline, and nothing else. The clock is
    /// the test clock (`testing::run` pins it to 2026-01-01T00:00:00Z, 06 §2).
    #[test]
    fn a_row_is_one_line() {
        let out = testing::run::<crate::Date>(&["-u", "-d", "@0", "+%F"], b"");
        assert_eq!(
            out.stdout,
            b"1970-01-01\n",
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.code, 0);
    }

    /// The same rows through the row path (`GVNIX_TEST_FORCE_ROWS=1`, 04 §9.1) render the
    /// same bytes — `date` has no text fast path, so both are the formatter.
    #[test]
    fn the_row_path_renders_identically() {
        for args in [
            vec!["-u", "-d", "@0", "+%F %T"],
            vec!["-u", "-d", "@0", "--rfc-3339=seconds"],
            vec!["-u", "-d", "@0", "-R"],
            vec!["-u", "-f", "-", "+%s"],
        ] {
            let a = testing::run::<crate::Date>(&args, b"2020-01-01\n");
            let b = testing::run_env::<crate::Date>(
                &args,
                b"2020-01-01\n",
                &[("GVNIX_TEST_FORCE_ROWS", "1")],
            );
            assert_eq!(a.stdout, b.stdout, "{args:?}");
            assert_eq!(a.code, b.code, "{args:?}");
        }
    }
}
