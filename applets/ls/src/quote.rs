//! File-name quoting as GNU `ls` does it: gnulib's `quotearg` and `ls.c`'s
//! `quote_name_buf` (the `-q` pass and the display width). The port itself is the core's
//! since api-0.71 (`gvnix_applet_api::gnu::quotearg`, moved from here); this maps `ls`'s
//! resolved `Quoting` onto it, in the run's character set.

use crate::args::Quoting;
pub use gvnix_applet_api::gnu::Quoted;
use gvnix_applet_api::gnu::{QuotingStyle, quote_listing};
use gvnix_applet_api::locale::Codeset;

/// Quoting options: the style, the extra characters to quote (`quote_these_too`), and the
/// character set.
#[derive(Clone, Debug)]
pub struct Options {
    pub style: Quoting,
    pub too: Vec<u8>,
    pub codeset: Codeset,
}

fn style(q: Quoting) -> QuotingStyle {
    match q {
        Quoting::Literal => QuotingStyle::Literal,
        Quoting::Shell => QuotingStyle::Shell,
        Quoting::ShellAlways => QuotingStyle::ShellAlways,
        Quoting::ShellEscape => QuotingStyle::ShellEscape,
        Quoting::ShellEscapeAlways => QuotingStyle::ShellEscapeAlways,
        Quoting::C => QuotingStyle::C,
        Quoting::CMaybe => QuotingStyle::CMaybe,
        Quoting::Escape => QuotingStyle::Escape,
        Quoting::Locale => QuotingStyle::Locale,
        Quoting::CLocale => QuotingStyle::CLocale,
    }
}

/// `quotearg_buffer` with `ls`'s options, then `quote_name_buf`'s `-q` pass.
pub fn quote_name(name: &[u8], o: &Options, hide_control: bool) -> Quoted {
    quote_listing(name, style(o.style), &o.too, hide_control, o.codeset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(name: &str, style: Quoting) -> String {
        let o = Options {
            style,
            too: vec![],
            codeset: Codeset::Utf8,
        };
        String::from_utf8(quote_name(name.as_bytes(), &o, false).bytes).unwrap()
    }

    // Expected values: GNU ls 9.4 in the reference container,
    //   ls --quoting-style=STYLE -- NAME   (LC_ALL=C.UTF-8)
    #[test]
    fn shell_styles() {
        assert_eq!(q("plain", Quoting::Shell), "plain");
        assert_eq!(q("a b", Quoting::Shell), "'a b'");
        assert_eq!(q("it's", Quoting::Shell), "\"it's\"");
        assert_eq!(q("a$b", Quoting::Shell), "'a$b'");
        assert_eq!(q("plain", Quoting::ShellAlways), "'plain'");
        assert_eq!(q("a\nb", Quoting::ShellEscape), "'a'$'\\n''b'");
        assert_eq!(q("a b", Quoting::ShellEscape), "'a b'");
        assert_eq!(q("plain", Quoting::ShellEscape), "plain");
        assert_eq!(q("#x", Quoting::Shell), "'#x'");
        assert_eq!(q("x#", Quoting::Shell), "x#");
        assert_eq!(q("-x", Quoting::Shell), "-x");
    }

    #[test]
    fn c_and_escape_styles() {
        assert_eq!(q("plain", Quoting::C), "\"plain\"");
        assert_eq!(q("a\"b", Quoting::C), "\"a\\\"b\"");
        assert_eq!(q("a\nb", Quoting::C), "\"a\\nb\"");
        assert_eq!(q("a\\b", Quoting::C), "\"a\\\\b\"");
        assert_eq!(q("a\nb", Quoting::Escape), "a\\nb");
        assert_eq!(q("a\x01b", Quoting::Escape), "a\\001b");
        assert_eq!(q("é", Quoting::C), "\"é\"");
    }

    #[test]
    fn literal_and_width() {
        let o = Options {
            style: Quoting::Literal,
            too: vec![],
            codeset: Codeset::Utf8,
        };
        let r = quote_name("a\nb".as_bytes(), &o, false);
        assert_eq!(r.bytes, b"a\nb");
        assert!(!r.quoted);
        let r = quote_name("a\nb".as_bytes(), &o, true);
        assert_eq!(r.bytes, b"a?b", "-q");
        assert_eq!(r.width, 3);
        let r = quote_name("漢字".as_bytes(), &o, false);
        assert_eq!(r.width, 4);
        let r = quote_name(b"a\xffb", &o, true);
        assert_eq!(r.bytes, b"a?b");
    }

    #[test]
    fn extra_characters() {
        let o = Options {
            style: Quoting::Escape,
            too: vec![b' '],
            codeset: Codeset::Utf8,
        };
        assert_eq!(quote_name(b"a b", &o, false).bytes, b"a\\ b");
        let o = Options {
            style: Quoting::Literal,
            too: vec![b'|'],
            codeset: Codeset::Utf8,
        };
        assert_eq!(
            quote_name(b"a|b", &o, false).bytes,
            b"a|b",
            "literal quotes nothing"
        );
    }
}
