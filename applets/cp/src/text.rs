use gvnix_applet_api::prelude::*;
use std::io;

use crate::schema::{CP, op};

/// `cp`'s GNU rendering of one row (04 §9). Everything here is `printf` to **stdout**, not
/// a `prog_fprintf`: `-v` lines carry no `cp: ` prefix (measured: `cp -v a b` prints
/// `'a' -> 'b'`).
///
/// Two of GNU's `-v` lines are not the `emit_verbose` pair (`src/copy.c:2187-2195`,
/// `quoteaf` on both names, shell-escape-**always**, so `'a'`, `'a b'`, `"we'ird"`,
/// `'nl'$'\n''name'`):
///
/// * `removed %s` — the destination that `--remove-destination` or `-f` unlinked first
///   (copy.c:2600, copy.c:1315), quoted with `quoteaf`, no source name at all;
/// * `%s -> %s` from `make_dir_parents_private` (cp.c:520-521), for a directory `--parents`
///   had to create: **`printf` with plain `%s`**, so the names come out as their bytes.
///
/// A skipped file (`-n`, `--update=none`, `-u`) prints nothing (measured: `cp -v -n s d`
/// with `d` newer says nothing at all), so its row renders as the empty string.
pub struct CpText;

impl CpText {
    /// The bytes of one row, as GNU writes them.
    fn line(src: &[u8], dst: &[u8], what: &str) -> Vec<u8> {
        let s = crate::platform::path_from_bytes(src);
        let d = crate::platform::path_from_bytes(dst);
        match what {
            op::REMOVED => format!(
                "removed {}\n",
                quote_name(d.as_os_str(), QuoteStyle::ShellEscapeAlways)
            )
            .into_bytes(),
            // cp.c:521: `printf ("%s -> %s\n", src, dir)`.
            op::MKDIR_PARENTS => [src, b" -> ", dst, b"\n"].concat(),
            op::SKIP => Vec::new(),
            _ => format!(
                "{} -> {}\n",
                quote_name(s.as_os_str(), QuoteStyle::ShellEscapeAlways),
                quote_name(d.as_os_str(), QuoteStyle::ShellEscapeAlways)
            )
            .into_bytes(),
        }
    }
}

impl TextFormatter for CpText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        // `src` is absent on a `removed` row: there is no source name in that line.
        let (src, dst, what) = match (r.get(CP::SRC).as_bytes(), r.get(CP::DST).as_bytes()) {
            (s, Some(d)) => (
                s.unwrap_or_default(),
                d,
                r.get(CP::OP).as_str().unwrap_or(""),
            ),
            _ => return Ok(()),
        };
        if dst.is_empty() {
            return Ok(());
        }
        w.write_all(&CpText::line(src, dst, what))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(src: &str, dst: &str, what: &str) -> String {
        String::from_utf8(CpText::line(src.as_bytes(), dst.as_bytes(), what)).expect("utf-8")
    }

    /// The pair line is GNU's `emit_verbose`, quoting both names with `quoteaf`
    /// (shell-escape-always), measured against the reference.
    #[test]
    fn the_pair_line_is_gnus() {
        assert_eq!(text_of("a", "b", op::COPY), "'a' -> 'b'\n");
        assert_eq!(
            text_of("s/inner", "d/inner", op::MKDIR),
            "'s/inner' -> 'd/inner'\n"
        );
        assert_eq!(text_of("a b", "t/a b", op::COPY), "'a b' -> 't/a b'\n");
        assert_eq!(text_of("we'ird", "x", op::LINK), "\"we'ird\" -> 'x'\n");
        assert_eq!(
            text_of("nl\nname", "y", op::SYMLINK),
            "'nl'$'\\n''name' -> 'y'\n"
        );
        // the bytes go out as they are, not as UTF-8 lossy text
        let raw = CpText::line(b"a\xffd", b"b", op::COPY);
        assert!(raw.starts_with(b"'a"), "{raw:?}");
    }

    /// The two lines that are not `emit_verbose` (see the type's documentation).
    #[test]
    fn removed_and_parents_are_gnus_too() {
        assert_eq!(text_of("", "d", op::REMOVED), "removed 'd'\n");
        assert_eq!(text_of("", "a b", op::REMOVED), "removed 'a b'\n");
        assert_eq!(text_of("a b", "t/a b", op::MKDIR_PARENTS), "a b -> t/a b\n");
        assert_eq!(text_of("src", "t/src", op::MKDIR_PARENTS), "src -> t/src\n");
    }

    /// A skipped file is not reported (measured: `cp -v -n s d` and `cp -v -u s d` with an
    /// up-to-date `d` both print nothing).
    #[test]
    fn a_skip_renders_as_nothing() {
        assert_eq!(text_of("s", "d", op::SKIP), "");
    }
}
