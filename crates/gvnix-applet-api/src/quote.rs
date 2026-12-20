//! GNU file-name quoting (`quotearg`) for messages and listings, and GNU-format error
//! messages. Expected outputs in the tests were recorded from GNU coreutils 9.4 in
//! `LC_ALL=C.UTF-8` (`cat -- NAME` error messages, `head -n x`).

use crate::gnu::{QuotingStyle, quotearg};
use crate::locale::Codeset;
use std::ffi::OsStr;
use std::io;
use std::path::Path;

/// A GNU quoting style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuoteStyle {
    /// No quoting at all.
    Literal,
    /// `shell-escape` (GNU `quotef`, used for file names in error messages): quote only
    /// when needed; control bytes as `$'\n'`. Includes `:` as a quoting trigger.
    ShellEscape,
    /// `shell-escape-always`: like `ShellEscape`, but always quoted.
    ShellEscapeAlways,
    /// `locale` (GNU `quote()`): `‘x’` in a UTF-8 locale, `'x'` in the C locale; control
    /// bytes C-escaped.
    Locale,
    /// `c`: `"x"` with C escapes.
    C,
}

/// Quotes `name` in `style`, in the [`Codeset`] of the stage being run (api-0.71: through
/// gnulib's `quotearg` port, [`crate::gnu::quotearg`]; `LC_ALL=C` escapes every byte
/// above 0x7f and `quote()` uses `'…'`, as GNU does).
pub fn quote_name(name: &OsStr, style: QuoteStyle) -> String {
    let b = name.as_encoded_bytes();
    let cs = Codeset::current();
    let out = match style {
        QuoteStyle::Literal => return String::from_utf8_lossy(b).into_owned(), // lint: allow(lossy) display only
        // `quotef`: `quotearg_n_style_colon`, so `:` is quoted too
        QuoteStyle::ShellEscape => quotearg(b, QuotingStyle::ShellEscape, b":", cs),
        QuoteStyle::ShellEscapeAlways => quotearg(b, QuotingStyle::ShellEscapeAlways, b"", cs),
        QuoteStyle::Locale => quotearg(b, QuotingStyle::Locale, b"", cs),
        QuoteStyle::C => quotearg(b, QuotingStyle::C, b"", cs),
    };
    // every style but `literal` escapes what is not printable, so this is text; the buffer
    // itself becomes the string, without a second copy of a long name
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()) // lint: allow(lossy) escaped, display only
}

/// `quote_name(name, QuoteStyle::ShellEscape)`, for paths.
pub fn quote_path(p: &Path) -> String {
    quote_name(p.as_os_str(), QuoteStyle::ShellEscape)
}

/// GNU's `quote()` of an argument: `‘s’` in a UTF-8 locale ("invalid number of lines:
/// ‘x’"), `'s'` in the C locale.
pub fn quote_arg(s: &str) -> String {
    quote_name(OsStr::new(s), QuoteStyle::Locale)
}

/// The strerror text of an I/O error, GNU wording (no Rust ` (os error N)` suffix).
pub fn error_text(e: &io::Error) -> String {
    gvnix_sys::error_text(e)
}

/// `<prog>: <quoted path>: <strerror>`, e.g. `cat: nope: No such file or directory`.
pub fn gnu_error(prog: &str, path: &Path, e: &io::Error) -> String {
    format!("{prog}: {}: {}", quote_path(path), error_text(e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::CodesetScope;

    /// The quoting of `b`, or `None` where the platform's `OsStr` can't hold those bytes
    /// (non-UTF-8 names on Windows).
    fn q(b: &[u8]) -> Option<String> {
        use bstr::ByteSlice;
        let _u = CodesetScope::set(Codeset::Utf8);
        let s = b.to_os_str().ok()?;
        Some(quote_name(s, QuoteStyle::ShellEscape))
    }

    #[test]
    fn gnu_cat_error_quoting() {
        // (name, GNU 9.4 `cat -- NAME` rendering)
        let cases: &[(&[u8], &str)] = &[
            (b"plain", "plain"),
            (b"a b", "'a b'"),
            (b"a!b", "'a!b'"),
            (b"a\"b", "'a\"b'"),
            (b"a#b", "a#b"),
            (b"a$b", "'a$b'"),
            (b"a%b", "a%b"),
            (b"a&b", "'a&b'"),
            (b"a'b", "\"a'b\""),
            (b"a(b", "'a(b'"),
            (b"a*b", "'a*b'"),
            (b"a+b,c-d.e", "a+b,c-d.e"),
            (b"a:b", "'a:b'"),
            (b"a;b", "'a;b'"),
            (b"a=b", "'a=b'"),
            (b"a?b", "'a?b'"),
            (b"a@b", "a@b"),
            (b"a[b", "'a[b'"),
            (b"a\\b", "'a\\b'"),
            (b"a]b", "a]b"),
            (b"a^b", "'a^b'"),
            (b"a`b", "'a`b'"),
            (b"a{b", "a{b"),
            (b"a|b", "'a|b'"),
            (b"a~b", "a~b"),
            (b"#a", "'#a'"),
            (b"~a", "'~a'"),
            (b"#", "'#'"),
            (b"", "''"),
            (b"-", "-"),
            (b"{}", "{}"),
            (b"{", "'{'"),
            (b"}", "'}'"),
            ("é".as_bytes(), "é"),
            (b"it's", "\"it's\""),
            (b"'", "\"'\""),
            (b"''", "\"''\""),
            (b"a'b'c", "\"a'b'c\""),
            (b"a' b", "\"a' b\""),
            (b"#'", "\"#'\""),
            (b"~'x", "\"~'x\""),
            (b"a'b\"c", "'a'\\''b\"c'"),
            (b"a'!b", "'a'\\''!b'"),
            (b"a'$b", "'a'\\''$b'"),
            (b"a'\\b", "'a'\\''\\b'"),
            (b"a'=b", "'a'\\''=b'"),
            (b"a b:c", "'a b:c'"),
        ];
        for (name, want) in cases {
            assert_eq!(
                q(name).as_deref(),
                Some(*want),
                "name {:?}",
                String::from_utf8_lossy(name)
            );
        }
    }

    #[test]
    fn gnu_cat_error_quoting_control_bytes() {
        let cases: &[(&[u8], &str)] = &[
            (b"a\nb", "'a'$'\\n''b'"),
            (b"a\tb", "'a'$'\\t''b'"),
            (b"\x01", "''$'\\001'"),
            (b"\xff", "''$'\\377'"),
            (b"\xc3", "''$'\\303'"),
            (b"a\x7fb", "'a'$'\\177''b'"),
            (b"a\n", "'a'$'\\n'"),
            (b"\n\n", "''$'\\n\\n'"),
            (b"a\n\tb", "'a'$'\\n\\t''b'"),
            (b"a\rb", "'a'$'\\r''b'"),
            (b"a\x1bb", "'a'$'\\033''b'"),
            (b"a\x07b\x08", "'a'$'\\a''b'$'\\b'"),
            (b"a\x0bb\x0cc", "'a'$'\\v''b'$'\\f''c'"),
            (b"it's\n", "'''it'\\''s'$'\\n'"),
            (b"a'\x01", "'''a'\\'''$'\\001'"),
            (b"\x01'", "''$'\\001'\\'''"),
            (b"a\nb'c", "'a'$'\\n''b'\\''c'"),
            (b"\xe9t\xe9", "''$'\\351''t'$'\\351'"),
        ];
        for (name, want) in cases {
            if let Some(got) = q(name) {
                assert_eq!(&got, want, "name {name:?}");
            }
        }
    }

    #[test]
    fn other_styles() {
        let _u = CodesetScope::set(Codeset::Utf8);
        assert_eq!(quote_arg("x"), "\u{2018}x\u{2019}");
        assert_eq!(quote_arg("a\nb\\"), "\u{2018}a\\nb\\\\\u{2019}");
        assert_eq!(quote_name(OsStr::new("a\"b"), QuoteStyle::C), "\"a\\\"b\"");
        assert_eq!(
            quote_name(OsStr::new("ab"), QuoteStyle::ShellEscapeAlways),
            "'ab'"
        );
        assert_eq!(quote_name(OsStr::new("a b"), QuoteStyle::Literal), "a b");
    }

    /// GNU 9.4, `LC_ALL=C` (api-0.71).
    #[test]
    fn the_c_locale_quotes_as_gnu_does_there() {
        let _c = CodesetScope::set(Codeset::SingleByte);
        assert_eq!(
            quote_name(OsStr::new("é"), QuoteStyle::ShellEscape),
            "''$'\\303\\251'"
        );
        assert_eq!(quote_arg("é"), "'\\303\\251'");
        assert_eq!(quote_arg("x"), "'x'");
        assert_eq!(
            quote_name(OsStr::new("é"), QuoteStyle::ShellEscapeAlways),
            "''$'\\303\\251'"
        );
    }

    #[test]
    fn gnu_error_messages() {
        let e = io::Error::from_raw_os_error(2);
        assert_eq!(
            gnu_error("cat", Path::new("a b"), &e),
            "cat: 'a b': No such file or directory"
        );
    }
}
