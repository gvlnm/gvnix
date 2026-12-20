//! pidof's text: killall5's output loop (killall5.c:1059-1075).
//!
//! The pids of every operand on one line, separated by `-d`'s character, then one newline —
//! and with `-q`, nothing at all (killall5.c:1060 `if (!(flags & PIDOF_QUIET)) printf(...)`,
//! and the newline of 1073 behind the same test at 1069).

use std::io;

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::render_value;

/// The rows are joined by `delim` (one byte: killall5 prints `"%c"`, and `-d ''` gives it
/// `0`, which is why `pidof -d '' sleep` writes `9\0 8\0 7\n` — measured) and the last one is
/// followed by a newline.
pub struct PdText {
    delim: Vec<u8>,
    quiet: bool,
    /// Whether a pid has been written: the separator goes between pids, not before the first,
    ///  and the newline only after one.
    seen: bool,
}

impl PdText {
    pub fn new(delim: u8, quiet: bool) -> PdText {
        PdText {
            delim: vec![delim],
            quiet,
            seen: false,
        }
    }
}

impl TextFormatter for PdText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        if self.quiet {
            return Ok(());
        }
        if self.seen {
            w.write_all(&self.delim)?;
        }
        self.seen = true;
        // killall5.c:1060-1062: `printf("%lu%c", (unsigned long) pid, c)`.
        let mut buf = Vec::new();
        if let Some(v) = r.get_named("pid") {
            render_value(v, &mut buf);
        }
        w.write_all(&buf)
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        if self.quiet || !self.seen {
            // no match: killall5 prints no newline and nothing else, and exits 1.
            return Ok(());
        }
        w.write_all(b"\n")
    }
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run_env;

    /// The text a run writes, over the fixture (`tests/tools/make_fixture.py`).
    fn text(args: &[&str]) -> (Vec<u8>, Vec<u8>, i32) {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc");
        let out = run_env::<crate::Pidof>(
            args,
            b"",
            &[
                ("GVNIX_TEST_PROC", root),
                ("GVNIX_TEST_NOW", "2026-01-02T00:01:40Z"),
                ("GVNIX_TEST_IDS", "1000 1000 1000 1000"),
                ("TZ", "UTC"),
            ],
        );
        (out.stdout, out.stderr, out.code as i32)
    }

    #[test]
    fn one_line_youngest_first_with_a_trailing_newline() {
        let (o, e, c) = text(&["sleep"]);
        assert_eq!((o, e, c), (b"142 80\n".to_vec(), Vec::new(), 0));
    }

    #[test]
    fn the_separator_is_one_byte_and_the_empty_one_is_nul() {
        // measured byte for byte in the reference container (docs/applets/pidof.md §7.1).
        assert_eq!(text(&["-d", ",", "sleep"]).0, b"142,80\n".to_vec());
        assert_eq!(
            text(&["-d", "", "sleep"]).0,
            vec![b'1', b'4', b'2', 0, b'8', b'0', b'\n']
        );
        // a longer argument contributes its first character only.
        assert_eq!(text(&["-d", ";:", "sleep"]).0, b"142;80\n".to_vec());
    }

    #[test]
    fn quiet_prints_nothing_and_still_exits_zero() {
        let (o, e, c) = text(&["-q", "sleep"]);
        assert_eq!((o, e, c), (Vec::new(), Vec::new(), 0));
    }

    #[test]
    fn no_match_is_silence_and_one() {
        let (o, e, c) = text(&["nosuchprogram"]);
        assert_eq!((o, e, c), (Vec::new(), Vec::new(), 1));
    }
}
