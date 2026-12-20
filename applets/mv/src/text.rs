use gvnix_applet_api::prelude::*;
use std::io;

use crate::schema::{MV, OP_COPY_REMOVE};

/// `mv`'s GNU rendering of a move announced with `-v` (04 §9).
///
/// A row is the fact "this source became that destination, this way"; the line is exactly
/// what GNU prints on **standard output**: `renamed ` (`src/copy.c:2785`) or `copied `
/// (line 2909) followed by `emit_verbose` (`copy.c:2098-2106`), which is
/// `'%s' -> '%s'` with `quoteaf_n` —
/// shell-escape-**always**, so `'a b'`, `"we'ird"`, `'nl'$'\n''name'` — and a newline
/// (measured: `cargo xtask gnu-run mv -- -v "we'ird" d`).
///
/// Unlike `mkdir`'s announce (`prog_fprintf`, which prefixes the program name), `mv`'s
/// verbose lines are plain `printf` output: no `mv: ` prefix — measured with
/// `cargo xtask gnu-run mv -- -v a b`. The diagnostics on stderr do have it; those are
/// `run.rs`'s error records.
///
/// The other lines GNU writes with `-v` — `created directory 'd'`, `removed 'f'`,
/// `removed directory 'd'` — describe one path, not a pair, and are not rows of the card's
/// §4 schema; `run.rs` writes those as bytes. NOTES.md, "The -v lines the schema cannot
/// hold".
pub struct MvText;

impl MvText {
    /// The line for one move row.
    pub fn line(src: &[u8], dst: &[u8], op: &str) -> Vec<u8> {
        let word = if op == OP_COPY_REMOVE {
            "copied"
        } else {
            "renamed"
        };
        let mut out = Vec::with_capacity(src.len() + dst.len() + 24);
        out.extend_from_slice(word.as_bytes());
        out.push(b' ');
        out.extend_from_slice(&quoted(src));
        out.extend_from_slice(b" -> ");
        out.extend_from_slice(&quoted(dst));
        out.push(b'\n');
        out
    }
}

/// GNU's `quoteaf` of a path (shell-escape-always).
pub fn quoted(path: &[u8]) -> Vec<u8> {
    let p = crate::platform::path_from_bytes(path);
    quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways).into_bytes()
}

/// `created directory 'd'` — GNU's verbose line for a directory the copy created
/// (`src/copy.c:2986-2992`, `printf (_("created directory %s\n"), quoteaf (dst_name))` at
/// 2989, only under `x->move_mode`).
pub fn created_directory(dst: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"created directory ");
    out.extend_from_slice(&quoted(dst));
    out.push(b'\n');
    out
}

/// `removed 'f'` / `removed directory 'd'` — what `rm` (called by `do_move`,
/// `src/mv.c:212-227`) prints with `x->verbose`: `remove.c`'s `removed_file` and
/// `removed_directory` messages, both with `quoteaf`.
pub fn removed(path: &[u8], is_dir: bool) -> Vec<u8> {
    let head = if is_dir {
        "removed directory"
    } else {
        "removed"
    };
    let mut out = Vec::new();
    out.extend_from_slice(head.as_bytes());
    out.push(b' ');
    out.extend_from_slice(&quoted(path));
    out.push(b'\n');
    out
}

impl TextFormatter for MvText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let Some(src) = r.get(MV::SRC).as_bytes() else {
            return Ok(());
        };
        let dst = r.get(MV::DST).as_bytes().unwrap_or_default();
        let op = r.get(MV::OP).as_str().unwrap_or("rename");
        w.write_all(&MvText::line(src, dst, op))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(b: &[u8]) -> String {
        String::from_utf8(b.to_vec()).expect("utf-8")
    }

    /// The two row lines, byte for byte as the reference prints them.
    #[test]
    fn the_announce_lines_are_gnus() {
        assert_eq!(
            s(&MvText::line(b"a", b"b", "rename")),
            "renamed 'a' -> 'b'\n"
        );
        assert_eq!(
            s(&MvText::line(b"a", b"d/a", OP_COPY_REMOVE)),
            "copied 'a' -> 'd/a'\n"
        );
        // quoting is `quoteaf`: always quoted, double quotes for a name with a single
        // quote, `$'\n'` for control bytes (measured against the reference)
        assert_eq!(
            s(&MvText::line(b"a b", b"d/a b", "rename")),
            "renamed 'a b' -> 'd/a b'\n"
        );
        assert_eq!(
            s(&MvText::line(b"we'ird", b"d/we'ird", "rename")),
            "renamed \"we'ird\" -> \"d/we'ird\"\n"
        );
        assert_eq!(
            s(&MvText::line(b"nl\nname", b"d/nl\nname", "rename")),
            "renamed 'nl'$'\\n''name' -> 'd/nl'$'\\n''name'\n"
        );
        // an unknown `op` renders as a rename: the card's domain has two values
        assert_eq!(s(&MvText::line(b"a", b"b", "")), "renamed 'a' -> 'b'\n");
    }

    /// The lines that are not rows: the copy's `created directory`, and `rm`'s removals.
    #[test]
    fn the_other_verbose_lines_are_gnus() {
        assert_eq!(
            s(&created_directory(b"/tmp/mvs")),
            "created directory '/tmp/mvs'\n"
        );
        assert_eq!(s(&removed(b"s/f", false)), "removed 's/f'\n");
        assert_eq!(
            s(&removed(b"s/sub/deep", true)),
            "removed directory 's/sub/deep'\n"
        );
        assert_eq!(
            s(&removed(b"a b", false)),
            "removed 'a b'\n",
            "the same quoting as everywhere else"
        );
    }
}
