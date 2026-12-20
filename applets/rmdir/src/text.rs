use gvnix_applet_api::prelude::*;
use std::io;

use crate::schema::RMDIR;

/// `rmdir`'s GNU rendering of a processed directory (04 §9): one line per directory
/// `-v` reports, exactly what upstream's `rmdir-verbose-removing-directory` prints
/// (`vendor/uutils-coreutils/src/uu/rmdir/src/rmdir.rs`, `remove_single`): the program
/// name, `removing directory`, and the name quoted with `quoteaf` — shell-escape-**always**,
/// so `'a'`, `'a b'`, `"we'ird"` and `'nl'$'\n''name'` (measured:
/// `cargo xtask gnu-run rmdir -- -v "we'ird"`).
///
/// Unlike `mkdir`, whose error messages quote with `quote()` (`‘a’`), `rmdir` quotes both
/// the `-v` line and its errors with `quoteaf` (`'a'`, measured), so this is the same style
/// `run.rs` uses for the errors.
pub struct RmdirText;

impl RmdirText {
    /// The line GNU writes for one processed directory.
    pub fn line(path: &[u8]) -> Vec<u8> {
        let p = crate::platform::path_from_bytes(path);
        format!(
            "{}: removing directory, {}\n",
            crate::Rmdir::META.name,
            quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways)
        )
        .into_bytes()
    }
}

impl TextFormatter for RmdirText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let Some(path) = r.get(RMDIR::PATH).as_bytes() else {
            return Ok(());
        };
        w.write_all(&RmdirText::line(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(path: &str) -> String {
        String::from_utf8(RmdirText::line(path.as_bytes())).expect("utf-8")
    }

    /// The quoting is GNU's `quoteaf` (shell-escape-always), measured against the
    /// reference: always quoted, double quotes when the name holds a single quote,
    /// `$'…'` for control bytes.
    #[test]
    fn the_verbose_line_is_gnus() {
        assert_eq!(text_of("a"), "rmdir: removing directory, 'a'\n");
        assert_eq!(text_of("a/b/c"), "rmdir: removing directory, 'a/b/c'\n");
        assert_eq!(text_of("a b"), "rmdir: removing directory, 'a b'\n");
        assert_eq!(text_of("we'ird"), "rmdir: removing directory, \"we'ird\"\n");
        assert_eq!(
            text_of("nl\nname"),
            "rmdir: removing directory, 'nl'$'\\n''name'\n"
        );
        assert_eq!(text_of(""), "rmdir: removing directory, ''\n");
    }
}
