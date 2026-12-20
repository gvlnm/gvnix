use gvnix_applet_api::prelude::*;
use std::io;

use crate::schema::MKDIR;

/// `mkdir`'s GNU rendering of a created directory (04 §9): one line per directory made,
/// exactly what `announce_mkdir` prints (src/mkdir.c:110-116): `prog_fprintf` prefixes the
/// program name, the format is `created directory %s`, and the name is quoted with
/// `quoteaf` — shell-escape-**always**, so `'a'`, `'a b'`, `"we'ird"` and
/// `'nl'$'\n''name'` (measured: `cargo xtask gnu-run mkdir -- -pv "we'ird/x y"`).
///
/// The error messages quote differently (`quote()`: `‘a b’`, mkdir-p.c:200) — that is
/// `run.rs`, not this formatter.
pub struct MkdirText;

impl MkdirText {
    /// The line GNU writes for one created directory.
    pub fn line(path: &[u8]) -> Vec<u8> {
        let p = crate::platform::path_from_bytes(path);
        format!(
            "{}: created directory {}\n",
            crate::Mkdir::META.name,
            quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways)
        )
        .into_bytes()
    }
}

impl TextFormatter for MkdirText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let Some(path) = r.get(MKDIR::PATH).as_bytes() else {
            return Ok(());
        };
        w.write_all(&MkdirText::line(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(path: &str) -> String {
        String::from_utf8(MkdirText::line(path.as_bytes())).expect("utf-8")
    }

    /// The quoting is GNU's `quoteaf` (shell-escape-always), measured against the
    /// reference: always quoted, double quotes when the name holds a single quote,
    /// `$'…'` for control bytes.
    #[test]
    fn the_announce_line_is_gnus() {
        assert_eq!(text_of("a"), "mkdir: created directory 'a'\n");
        assert_eq!(text_of("a/b/c"), "mkdir: created directory 'a/b/c'\n");
        assert_eq!(text_of("a b"), "mkdir: created directory 'a b'\n");
        assert_eq!(text_of("we'ird"), "mkdir: created directory \"we'ird\"\n");
        assert_eq!(
            text_of("nl\nname"),
            "mkdir: created directory 'nl'$'\\n''name'\n"
        );
        assert_eq!(text_of(""), "mkdir: created directory ''\n");
    }
}
