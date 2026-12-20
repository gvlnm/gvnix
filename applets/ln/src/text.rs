//! GNU's `ln -v` line (`ln.c:346-368`), rendered from rows (04 §9).

use crate::args::LnArgs;
use crate::schema::LN;
use gvnix_applet_api::prelude::*;
use std::ffi::OsStr;
use std::io::{self, Write};

pub struct LnText {
    /// Without `-v` there is no text line: a row then exists only because a query asked
    /// for a field (04 §2.2), and GNU prints nothing for it.
    verbose: bool,
}

impl LnText {
    pub fn new(a: &LnArgs) -> LnText {
        LnText { verbose: a.verbose }
    }
}

/// One `-v` line. `line` is the destination as GNU calls it (`dest`, `ln.c:366`) and
/// `target` the source as the link stores it (`source`, `ln.c:367` — the relative text
/// after `-r`).
pub fn link_line<W: Write>(
    w: &mut W,
    link: &OsStr,
    target: &OsStr,
    symbolic: bool,
) -> io::Result<()> {
    // `printf ("%s%s%s %c> %s\n", quoted_backup, backup_sep, quoteaf_n (0, dest),
    //         symbolic_link ? '-' : '=', quoteaf_n (1, source));` (`ln.c:365-367`).
    // The backup prefix (`x ~ `) belongs to `-b`, which the pilot refuses (spec card §3),
    // so `quoted_backup` and `backup_sep` are the empty strings the C initializes.
    w.write_all(quote_name(link, QuoteStyle::ShellEscapeAlways).as_bytes())?;
    w.write_all(if symbolic { b" -> " } else { b" => " })?;
    w.write_all(quote_name(target, QuoteStyle::ShellEscapeAlways).as_bytes())?;
    w.write_all(b"\n")
}

/// The bytes of a `Path` field; empty when the row does not carry it.
fn bytes_of<'a>(r: &RowRef<'a>, id: FieldId) -> &'a [u8] {
    r.get(id).as_bytes().unwrap_or_default()
}

impl TextFormatter for LnText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        if !self.verbose {
            return Ok(());
        }
        link_line(
            w,
            &crate::platform::os_from_bytes(bytes_of(r, LN::LINK)),
            &crate::platform::os_from_bytes(bytes_of(r, LN::TARGET)),
            bytes_of(r, LN::KIND) == b"symbolic",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The formatter is `link_line` with the core's writer; the unit tests call the same
    /// function with a byte buffer (`row()` only reads the row and forwards).
    fn line(link: &str, target: &str, symbolic: bool) -> String {
        let mut out: Vec<u8> = Vec::new();
        link_line(&mut out, OsStr::new(link), OsStr::new(target), symbolic).expect("write");
        String::from_utf8(out).expect("the quoting is UTF-8")
    }

    /// Spec card §7.1: `-v` prints `'link' -> 'target'` for a symbolic link and
    /// `'link' => 'target'` for a hard one (`ln.c:365-367`), both names quoted
    /// `shell-escape-always` (`src/system.h:820-826`).
    #[test]
    fn the_two_arrows() {
        assert_eq!(line("l", "a", true), "'l' -> 'a'\n");
        assert_eq!(line("b", "a", false), "'b' => 'a'\n");
        assert_eq!(line("d/l", "../a", true), "'d/l' -> '../a'\n");
        assert_eq!(line("./a", "a", false), "'./a' => 'a'\n");
    }

    /// The quoting of names that need it — the same strings the golden cases record from
    /// GNU (`tests/golden/text.yaml:ln-v-*`).
    #[test]
    fn names_are_quoted_as_gnu_quotes_them() {
        assert_eq!(line("sp ace", "a", true), "'sp ace' -> 'a'\n");
        assert_eq!(line("it's", "a", true), "\"it's\" -> 'a'\n");
        assert_eq!(line("l\tx", "a", true), "'l'$'\\t''x' -> 'a'\n");
        assert_eq!(line("", "", true), "'' -> ''\n");
        assert_eq!(line("$x", "#h", false), "'$x' => '#h'\n");
    }
}
