//! File-name quoting for `%N`: gnulib `quotearg_buffer_restyled` (quotearg.c in
//! coreutils 9.4) for a UTF-8 locale. Copied from `applets/ls/src/quote.rs`, gvnix's port
//! of that C (08 §1.1: reuse before fresh code; uutils keeps its quoting in `uucore`, a
//! dependency an applet may not take, and the API's `quote_name` has only the styles the
//! error messages use). `Quoting` here is the `QUOTING_STYLE` name list of gnulib
//! (`quoting_style_args`, lib/quotearg.c:77-89); stat reads it from the environment.

use crate::args::Quoting;
use gvnix_applet_api::gnu::{iswprint, mbswidth, wcwidth};

/// The styles `quotearg` itself knows (after `ls` resolved `-Q`, `-N`, `-b`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Literal,
    Shell,
    ShellAlways,
    ShellEscape,
    ShellEscapeAlways,
    C,
    CMaybe,
    Escape,
    Locale,
    /// gnulib's `locale` style in a locale whose codeset cannot hold the typographic
    /// marks: the fallback `'` (lib/quotearg.c:231).
    LocaleAscii,
    /// `clocale` in such a locale: the fallback `"`.
    LocaleDouble,
}

/// Quoting options: the style and the extra characters to quote (`quote_these_too`).
#[derive(Clone, Debug)]
pub struct Options {
    pub style: Quoting,
    pub too: Vec<u8>,
    /// Whether the run's locale has the typographic quotation marks; decides what the
    /// `locale` and `clocale` styles put around a name (`gettext_quote`,
    /// lib/quotearg.c:197-231).
    pub locale_typographic: bool,
}

fn utf8_len(b: u8) -> usize {
    match b {
        0x00..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 0,
    }
}

/// One multibyte step at `arg[i..]` (`mbrtoc32`): `Ok((len, char))`, `Err(len)` for an
/// invalid sequence (`(size_t) -1`, one byte) or an incomplete one at the end
/// (`(size_t) -2`, the rest of the input).
fn mb(arg: &[u8], i: usize) -> Result<(usize, char), (usize, bool)> {
    let n = utf8_len(arg[i]);
    if n == 0 {
        return Err((1, false));
    }
    if i + n > arg.len() {
        // incomplete at the end only if every byte so far continues it
        if arg[i + 1..].iter().all(|b| b & 0xc0 == 0x80) {
            return Err((arg.len() - i, true));
        }
        return Err((1, false));
    }
    match std::str::from_utf8(&arg[i..i + n]) {
        Ok(s) => Ok((n, s.chars().next().unwrap_or('\u{fffd}'))),
        Err(_) => Err((1, false)),
    }
}

struct Q<'a> {
    out: Vec<u8>,
    style: Style,
    elide: bool,
    backslash: bool,
    pending_end: bool,
    too: &'a [u8],
}

/// `force_outer_quoting_style`: re-quote with the outer quotes, in the style the run had
/// reached and with whether it used backslash escapes.
struct Force {
    style: Style,
    backslash: bool,
}

impl Q<'_> {
    fn force(&self) -> Force {
        Force {
            style: self.style,
            backslash: self.backslash,
        }
    }

    fn start_esc(&mut self, escaping: &mut bool) -> Result<(), Force> {
        if self.elide {
            return Err(self.force());
        }
        *escaping = true;
        if self.style == Style::ShellAlways && !self.pending_end {
            self.out.extend_from_slice(b"'$'");
            self.pending_end = true;
        }
        self.out.push(b'\\');
        Ok(())
    }

    fn end_esc(&mut self, escaping: bool) {
        if self.pending_end && !escaping {
            self.out.extend_from_slice(b"''");
            self.pending_end = false;
        }
    }
}

/// `quotearg_buffer_restyled`.
fn restyled(arg: &[u8], style: Style, elide_in: bool, too: &[u8]) -> Vec<u8> {
    match run(arg, style, elide_in, too) {
        Ok(v) => v,
        Err(f) => {
            let s = if f.style == Style::ShellAlways && f.backslash {
                Style::ShellEscapeAlways
            } else {
                f.style
            };
            // without QA_ELIDE_OUTER_QUOTES and without quote_these_too: cannot force again
            run(arg, s, false, &[]).unwrap_or_else(|_| arg.to_vec())
        }
    }
}

fn run(arg: &[u8], style: Style, elide_in: bool, too: &[u8]) -> Result<Vec<u8>, Force> {
    let mut q = Q {
        out: Vec::with_capacity(arg.len() + 2),
        style,
        elide: elide_in,
        backslash: false,
        pending_end: false,
        too,
    };
    let mut quote_string: &[u8] = b"";
    // the switch at the top of quotearg_buffer_restyled, fallthroughs included
    match style {
        Style::CMaybe | Style::C => {
            if style == Style::CMaybe {
                q.elide = true;
            }
            q.style = Style::C;
            if !q.elide {
                q.out.push(b'"');
            }
            q.backslash = true;
            quote_string = b"\"";
        }
        Style::Escape => {
            q.backslash = true;
            q.elide = false;
        }
        Style::Locale | Style::LocaleAscii | Style::LocaleDouble => {
            let (open, close) = match style {
                Style::Locale => ("\u{2018}", "\u{2019}"),
                Style::LocaleAscii => ("'", "'"),
                _ => ("\"", "\""),
            };
            if !q.elide {
                q.out.extend_from_slice(open.as_bytes());
            }
            q.backslash = true;
            quote_string = close.as_bytes();
        }
        Style::ShellEscape | Style::Shell | Style::ShellEscapeAlways | Style::ShellAlways => {
            if style == Style::ShellEscape {
                q.backslash = true;
            }
            if matches!(style, Style::ShellEscape | Style::Shell) {
                q.elide = true;
            }
            if matches!(
                style,
                Style::ShellEscape | Style::Shell | Style::ShellEscapeAlways
            ) && !q.elide
            {
                q.backslash = true;
            }
            q.style = Style::ShellAlways;
            if !q.elide {
                q.out.push(b'\'');
            }
            quote_string = b"'";
        }
        Style::Literal => q.elide = false,
    }
    let shell = q.style == Style::ShellAlways;
    let mut encountered_single_quote = false;
    let mut all_compat = true;
    let mut i = 0usize;
    while i < arg.len() {
        let mut c = arg[i];
        let mut escaping = false;
        let mut compat = false;
        let mut is_right_quote = false;
        if q.backslash
            && !shell
            && !quote_string.is_empty()
            && i + quote_string.len() <= arg.len()
            && arg[i..].starts_with(quote_string)
        {
            if q.elide {
                return Err(q.force());
            }
            is_right_quote = true;
        }
        let mut esc: Option<u8> = None;
        let mut store_escape = false;
        match c {
            0 => {
                if q.backslash {
                    q.start_esc(&mut escaping)?;
                    if !shell && i + 1 < arg.len() && arg[i + 1].is_ascii_digit() {
                        q.out.extend_from_slice(b"00");
                    }
                    c = b'0';
                }
            }
            b'?' => {
                if shell && q.elide {
                    return Err(q.force());
                }
            }
            0x07 => esc = Some(b'a'),
            0x08 => esc = Some(b'b'),
            0x0c => esc = Some(b'f'),
            0x0b => esc = Some(b'v'),
            b'\n' | b'\r' | b'\t' => {
                if shell && q.elide {
                    return Err(q.force());
                }
                esc = Some(match c {
                    b'\n' => b'n',
                    b'\r' => b'r',
                    _ => b't',
                });
            }
            b'\\' => {
                if shell {
                    if q.elide {
                        return Err(q.force());
                    }
                    // store_c
                } else if q.backslash && q.elide && !quote_string.is_empty() {
                    // store_c
                } else {
                    esc = Some(b'\\');
                }
            }
            // `{`/`}` alone, `#`/`~` first: shell-special, and compatible
            b'{' | b'}' if arg.len() == 1 => {
                compat = true;
                if shell && q.elide {
                    return Err(q.force());
                }
            }
            b'#' | b'~' if i == 0 => {
                compat = true;
                if shell && q.elide {
                    return Err(q.force());
                }
            }
            // elsewhere they are ordinary, and (as in quotearg.c) not counted compatible
            b'{' | b'}' | b'#' | b'~' => {}
            b' ' => {
                compat = true;
                if shell && q.elide {
                    return Err(q.force());
                }
            }
            b'!' | b'"' | b'$' | b'&' | b'(' | b')' | b'*' | b';' | b'<' | b'=' | b'>' | b'['
            | b'^' | b'`' | b'|' => {
                if shell && q.elide {
                    return Err(q.force());
                }
            }
            b'\'' => {
                encountered_single_quote = true;
                compat = true;
                if shell {
                    if q.elide {
                        return Err(q.force());
                    }
                    q.out.extend_from_slice(b"'\\'");
                    q.pending_end = false;
                }
            }
            b'%'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b'0'..=b'9'
            | b':'
            | b'A'..=b'Z'
            | b']'
            | b'_'
            | b'a'..=b'z' => compat = true,
            _ => {
                // a multibyte sequence, or a non-ASCII byte
                let (m, printable) = match mb(arg, i) {
                    Ok((n, ch)) => (n, iswprint(ch)),
                    Err((n, _)) => (n, false),
                };
                compat = printable;
                if m > 1 || (q.backslash && !printable) {
                    let ilim = i + m;
                    loop {
                        if q.backslash && !printable {
                            q.start_esc(&mut escaping)?;
                            q.out.push(b'0' + (c >> 6));
                            q.out.push(b'0' + ((c >> 3) & 7));
                            c = b'0' + (c & 7);
                        } else if is_right_quote {
                            q.out.push(b'\\');
                            is_right_quote = false;
                        }
                        if ilim <= i + 1 {
                            break;
                        }
                        q.end_esc(escaping);
                        q.out.push(c);
                        i += 1;
                        c = arg[i];
                    }
                    // store_c
                    q.end_esc(escaping);
                    q.out.push(c);
                    if !compat {
                        all_compat = false;
                    }
                    i += 1;
                    continue;
                }
            }
        }
        if let Some(e) = esc {
            // c_escape / c_and_shell_escape
            if q.backslash {
                c = e;
                store_escape = true;
            }
        }
        // `store_escape` (a C escape), or a `quote_these_too` character, or the closing
        // quote inside the name: a backslash first
        let quoted_too = ((q.backslash && !shell) || q.elide) && q.too.contains(&c);
        if store_escape || quoted_too || is_right_quote {
            q.start_esc(&mut escaping)?;
        }
        q.end_esc(escaping);
        q.out.push(c);
        if !compat {
            all_compat = false;
        }
        i += 1;
    }
    if q.out.is_empty() && shell && q.elide {
        return Err(q.force());
    }
    if shell && !q.elide && encountered_single_quote && all_compat {
        return run(arg, Style::C, false, too);
    }
    if !quote_string.is_empty() && !q.elide {
        q.out.extend_from_slice(quote_string);
    }
    Ok(q.out)
}

/// A name, quoted for the listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quoted {
    pub bytes: Vec<u8>,
    /// Display columns.
    pub width: usize,
    /// Whether quoting changed the name (decides the alignment pad, `cwd_some_quoted`).
    pub quoted: bool,
}

/// `quotearg_buffer` with `ls`'s options, then `quote_name_buf`'s `-q` pass.
pub fn quote_name(name: &[u8], o: &Options, hide_control: bool) -> Quoted {
    let style = match o.style {
        Quoting::Literal => Style::Literal,
        Quoting::Shell => Style::Shell,
        Quoting::ShellAlways => Style::ShellAlways,
        Quoting::ShellEscape => Style::ShellEscape,
        Quoting::ShellEscapeAlways => Style::ShellEscapeAlways,
        Quoting::C => Style::C,
        Quoting::CMaybe => Style::CMaybe,
        Quoting::Escape => Style::Escape,
        Quoting::Locale | Quoting::CLocale => {
            if o.locale_typographic {
                Style::Locale
            } else if o.style == Quoting::Locale {
                Style::LocaleAscii
            } else {
                Style::LocaleDouble
            }
        }
    };
    let buf = restyled(name, style, false, &o.too);
    let quoted = buf != name;
    let further = hide_control
        && matches!(
            o.style,
            Quoting::Shell | Quoting::ShellAlways | Quoting::Literal
        );
    if !further {
        let width = mbswidth(&buf);
        return Quoted {
            bytes: buf,
            width,
            quoted,
        };
    }
    // `-q`: every character that is not printable becomes one `?`
    let mut out = Vec::with_capacity(buf.len());
    let mut width = 0usize;
    let mut i = 0;
    while i < buf.len() {
        let b = buf[i];
        if (0x20..0x7f).contains(&b) {
            out.push(b);
            width += 1;
            i += 1;
            continue;
        }
        match mb(&buf, i) {
            Ok((n, ch)) => {
                let w = wcwidth(ch);
                if w >= 0 {
                    out.extend_from_slice(&buf[i..i + n]);
                    width += w as usize;
                } else {
                    out.push(b'?');
                    width += 1;
                }
                i += n;
            }
            Err((n, _)) => {
                out.push(b'?');
                width += 1;
                i += n;
            }
        }
    }
    Quoted {
        bytes: out,
        width,
        quoted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(name: &str, style: Quoting) -> String {
        let o = Options {
            style,
            too: vec![],
            locale_typographic: true,
        };
        String::from_utf8(quote_name(name.as_bytes(), &o, false).bytes).unwrap()
    }

    /// The same in a locale whose codeset is not multibyte (LC_ALL=C).
    fn qc(name: &str, style: Quoting) -> String {
        let o = Options {
            style,
            too: vec![],
            locale_typographic: false,
        };
        String::from_utf8(quote_name(name.as_bytes(), &o, false).bytes).unwrap()
    }

    /// GNU 9.4 in the reference container and on the host, with a file named `'`:
    ///   QUOTING_STYLE=locale  LC_ALL=C.UTF-8 stat -c '%N' → ‘'’
    ///   QUOTING_STYLE=clocale LC_ALL=C.UTF-8 stat -c '%N' → ‘'’
    ///   QUOTING_STYLE=locale  LC_ALL=C       stat -c '%N' → '\''
    ///   QUOTING_STYLE=clocale LC_ALL=C       stat -c '%N' → "'"
    #[test]
    fn locale_styles_follow_the_codeset() {
        assert_eq!(q("'", Quoting::Locale), "\u{2018}'\u{2019}");
        assert_eq!(q("'", Quoting::CLocale), "\u{2018}'\u{2019}");
        assert_eq!(qc("'", Quoting::Locale), "'\\''");
        assert_eq!(qc("'", Quoting::CLocale), "\"'\"");
        assert_eq!(qc("x y", Quoting::Locale), "'x y'");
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
            locale_typographic: true,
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
            locale_typographic: true,
        };
        assert_eq!(quote_name(b"a b", &o, false).bytes, b"a\\ b");
        let o = Options {
            style: Quoting::Literal,
            too: vec![b'|'],
            locale_typographic: true,
        };
        assert_eq!(
            quote_name(b"a|b", &o, false).bytes,
            b"a|b",
            "literal quotes nothing"
        );
    }
}
