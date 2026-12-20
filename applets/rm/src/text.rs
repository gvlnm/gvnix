use gvnix_applet_api::prelude::*;
use std::io;

use crate::schema::{KIND_DIR, RM};

/// `rm`'s GNU rendering of a removal (04 §9): one line per removed name, exactly what
/// `excise` prints after a successful `unlinkat` (`src/remove.c:396-401`):
///
/// ```c
///   printf ((is_dir ? _("removed directory %s\n") : _("removed %s\n")),
///          quoteaf (ent->fts_path));
/// ```
///
/// `quoteaf` is shell-escape-**always** (`lib/quote.h`), so an ordinary name still gets
/// single quotes, a name holding one gets double quotes, and control bytes get `$'…'`:
/// `removed 'a'`, `removed 'a b'`, `removed "we'ird"`, `removed 'nl'$'\n''name'`
/// (measured against the reference). Unlike `mkdir`, whose announce quotes with `quoteaf`
/// but its *errors* with `quote` (‘x’), `rm` uses `quoteaf` for both — which is why
/// `run.rs` quotes its diagnostics the same way.
pub struct RmText;

impl RmText {
    /// The line GNU writes for one removed name. `dir` selects the other wording, as
    /// `is_dir` does in `excise`.
    pub fn line(path: &[u8], dir: bool) -> Vec<u8> {
        let p = crate::platform::os_from_bytes(path);
        // No `<prog>: ` prefix: `excise` writes this one with `printf`, not with
        // `error`/`prog_fprintf` as `mkdir`'s announce does, so the line starts at the
        // word `removed` (measured, and recorded from the reference in golden `rm-v`).
        format!(
            "{} {}\n",
            if dir { "removed directory" } else { "removed" },
            quote_name(p, QuoteStyle::ShellEscapeAlways)
        )
        .into_bytes()
    }
}

impl TextFormatter for RmText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let Some(path) = r.get(RM::PATH).as_bytes() else {
            // a row without a name is nothing to report; `--select` can leave one out
            return Ok(());
        };
        // The wording follows `kind`, and anything that is not a `dir` — a `NULL`, or a
        // name `rm` unlinked — takes the plain form, as GNU's `is_dir` did.
        let dir = r.get(RM::KIND).as_str() == Some(KIND_DIR);
        w.write_all(&RmText::line(path, dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(path: &str, dir: bool) -> String {
        String::from_utf8(RmText::line(path.as_bytes(), dir)).expect("utf-8")
    }

    /// The quoting is GNU's `quoteaf` (shell-escape-always): always quoted, `"` when the
    /// name holds a `'`, `$'…'` for control bytes. Measured against the reference with
    /// `cargo xtask gnu-run rm -- -v …`.
    #[test]
    fn the_removed_line_is_gnus() {
        assert_eq!(text_of("a", false), "removed 'a'\n");
        assert_eq!(text_of("d/e", false), "removed 'd/e'\n");
        assert_eq!(text_of("a b", false), "removed 'a b'\n");
        assert_eq!(text_of("we'ird", false), "removed \"we'ird\"\n");
        assert_eq!(text_of("nl\nname", false), "removed 'nl'$'\\n''name'\n");
        assert_eq!(text_of("", false), "removed ''\n");
        assert_eq!(text_of("d", true), "removed directory 'd'\n");
        assert_eq!(text_of("d/e", true), "removed directory 'd/e'\n");
    }

    /// The two wordings are chosen by `kind`, which is what `run.rs` sets from the
    /// `is_dir` flag of `excise`.
    #[test]
    fn kind_chooses_the_wording() {
        assert_eq!(
            String::from_utf8_lossy(&RmText::line(b"x", true)),
            "removed directory 'x'\n"
        );
        assert_eq!(
            String::from_utf8_lossy(&RmText::line(b"x", false)),
            "removed 'x'\n"
        );
    }
}
