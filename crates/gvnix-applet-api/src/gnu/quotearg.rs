//! gnulib `quotearg_buffer_restyled` (lib/quotearg.c, coreutils 9.4), ported once for every
//! applet (api-0.71; stat's CONTRACT_REQUEST §5). `ls` wrote the port, `stat` added the
//! codeset-dependent locale marks; both copies move here. The error-message helpers
//! ([`crate::quote_name`], [`crate::quote_arg`], [`crate::gnu_error`]) use it too, with the
//! stage's [`Codeset`], so `LC_ALL=C` quotes as GNU does in every applet.
//!
//! [`QuotingStyle`] is gnulib's `quoting_style` with the names of `quoting_style_args`
//! (lib/quotearg.c:77-89), which `ls --quoting-style` and `QUOTING_STYLE` take.

use crate::gnu::{iswprint, mbswidth, wcwidth};
use crate::locale::Codeset;

/// gnulib's quoting styles, by their `QUOTING_STYLE` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotingStyle {
    Literal,
    Shell,
    ShellAlways,
    ShellEscape,
    ShellEscapeAlways,
    C,
    CMaybe,
    Escape,
    Locale,
    CLocale,
}

impl QuotingStyle {
    /// `quoting_style_args`, in gnulib's order (the order `ls` lists them in errors).
    pub const NAMES: [(&'static str, QuotingStyle); 10] = [
        ("literal", QuotingStyle::Literal),
        ("shell", QuotingStyle::Shell),
        ("shell-always", QuotingStyle::ShellAlways),
        ("shell-escape", QuotingStyle::ShellEscape),
        ("shell-escape-always", QuotingStyle::ShellEscapeAlways),
        ("c", QuotingStyle::C),
        ("c-maybe", QuotingStyle::CMaybe),
        ("escape", QuotingStyle::Escape),
        ("locale", QuotingStyle::Locale),
        ("clocale", QuotingStyle::CLocale),
    ];

    /// The style a `QUOTING_STYLE` or `--quoting-style` name selects (exact names only).
    pub fn from_name(name: &str) -> Option<QuotingStyle> {
        Self::NAMES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| *s)
    }

    pub fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(_, s)| *s == self)
            .map_or("literal", |(n, _)| n)
    }

    fn engine(self, cs: Codeset) -> Style {
        match self {
            QuotingStyle::Literal => Style::Literal,
            QuotingStyle::Shell => Style::Shell,
            QuotingStyle::ShellAlways => Style::ShellAlways,
            QuotingStyle::ShellEscape => Style::ShellEscape,
            QuotingStyle::ShellEscapeAlways => Style::ShellEscapeAlways,
            QuotingStyle::C => Style::C,
            QuotingStyle::CMaybe => Style::CMaybe,
            QuotingStyle::Escape => Style::Escape,
            // `gettext_quote`: the typographic marks only where the codeset has them
            QuotingStyle::Locale if cs.is_utf8() => Style::Locale,
            QuotingStyle::CLocale if cs.is_utf8() => Style::Locale,
            QuotingStyle::Locale => Style::LocaleAscii,
            QuotingStyle::CLocale => Style::LocaleDouble,
        }
    }
}

/// `quotearg_buffer (arg, style)` with `quote_these_too` = `too`, in codeset `cs`.
pub fn quotearg(arg: &[u8], style: QuotingStyle, too: &[u8], cs: Codeset) -> Vec<u8> {
    restyled(arg, style.engine(cs), false, too, cs)
}

/// A name quoted for a listing (`ls`, `stat %N`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quoted {
    pub bytes: Vec<u8>,
    /// Display columns.
    pub width: usize,
    /// Whether quoting changed the name (`ls`: the alignment pad, `cwd_some_quoted`).
    pub quoted: bool,
}

/// `ls`'s `quote_name_buf`: [`quotearg`], then with `hide_control` (`-q`) and a style that
/// does not escape (`shell`, `shell-always`, `literal`), every character that is not
/// printable becomes one `?`.
pub fn quote_listing(
    name: &[u8],
    style: QuotingStyle,
    too: &[u8],
    hide_control: bool,
    cs: Codeset,
) -> Quoted {
    let buf = quotearg(name, style, too, cs);
    let quoted = buf != name;
    let further = hide_control
        && matches!(
            style,
            QuotingStyle::Shell | QuotingStyle::ShellAlways | QuotingStyle::Literal
        );
    if !further {
        let width = if cs.is_utf8() {
            mbswidth(&buf)
        } else {
            buf.len()
        };
        return Quoted {
            bytes: buf,
            width,
            quoted,
        };
    }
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
        match mb(&buf, i, cs) {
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
fn mb(arg: &[u8], i: usize, cs: Codeset) -> Result<(usize, char), (usize, bool)> {
    if !cs.is_utf8() {
        // a single-byte set: ASCII is itself, any other byte is not a character the C
        // locale can print (glibc's C locale; GNU escapes it, `'\303\251'`)
        return if arg[i] < 0x80 {
            Ok((1, char::from(arg[i])))
        } else {
            Err((1, false))
        };
    }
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
fn restyled(arg: &[u8], style: Style, elide_in: bool, too: &[u8], cs: Codeset) -> Vec<u8> {
    match run(arg, style, elide_in, too, cs) {
        Ok(v) => v,
        Err(f) => {
            let s = if f.style == Style::ShellAlways && f.backslash {
                Style::ShellEscapeAlways
            } else {
                f.style
            };
            // without QA_ELIDE_OUTER_QUOTES and without quote_these_too: cannot force again
            run(arg, s, false, &[], cs).unwrap_or_else(|_| arg.to_vec())
        }
    }
}

fn run(
    arg: &[u8],
    style: Style,
    elide_in: bool,
    too: &[u8],
    cs: Codeset,
) -> Result<Vec<u8>, Force> {
    pass(arg, style, elide_in, too, cs, None)
}

/// One pass over `arg`. `restart` is `Some(pending)` for gnulib's second pass
/// (`goto process_input`, lib/quotearg.c:742-747): the output starts again, but
/// `pending_shell_escape_end` keeps the value the first pass ended with — so a name that
/// ends inside a `$'…'` escape gets an extra `''` first (GNU 9.4: `cat $'it\'s\n'` says
/// `'''it'\''s'$'\n'`, while `it's\nx` is `'it'\''s'$'\n''x'`).
fn pass(
    arg: &[u8],
    style: Style,
    elide_in: bool,
    too: &[u8],
    cs: Codeset,
    restart: Option<bool>,
) -> Result<Vec<u8>, Force> {
    let mut q = Q {
        out: Vec::with_capacity(arg.len() + 2),
        style,
        elide: elide_in,
        backslash: false,
        pending_end: restart.unwrap_or(false),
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
                let (m, printable) = match mb(arg, i, cs) {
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
    if shell && !q.elide && encountered_single_quote {
        if all_compat {
            return run(arg, Style::C, false, too, cs);
        }
        if restart.is_none() {
            return pass(arg, style, elide_in, too, cs, Some(q.pending_end));
        }
    }
    if !quote_string.is_empty() && !q.elide {
        q.out.extend_from_slice(quote_string);
    }
    Ok(q.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use QuotingStyle as S;

    fn q(name: &str, style: S) -> String {
        String::from_utf8(quotearg(name.as_bytes(), style, &[], Codeset::Utf8)).unwrap()
    }

    /// The same in a single-byte locale (LC_ALL=C).
    fn qc(name: &[u8], style: S) -> String {
        String::from_utf8(quotearg(name, style, &[], Codeset::SingleByte)).unwrap()
    }

    /// GNU 9.4, a file named `'` (stat's review):
    ///   QUOTING_STYLE=locale  LC_ALL=C.UTF-8 stat -c '%N' → ‘'’
    ///   QUOTING_STYLE=clocale LC_ALL=C.UTF-8 stat -c '%N' → ‘'’
    ///   QUOTING_STYLE=locale  LC_ALL=C       stat -c '%N' → '\''
    ///   QUOTING_STYLE=clocale LC_ALL=C       stat -c '%N' → "'"
    #[test]
    fn locale_styles_follow_the_codeset() {
        assert_eq!(q("'", S::Locale), "\u{2018}'\u{2019}");
        assert_eq!(q("'", S::CLocale), "\u{2018}'\u{2019}");
        assert_eq!(qc(b"'", S::Locale), "'\\''");
        assert_eq!(qc(b"'", S::CLocale), "\"'\"");
        assert_eq!(qc(b"x y", S::Locale), "'x y'");
    }

    /// GNU 9.4 on the reference host, `LC_ALL=C` and `LC_ALL=C.UTF-8` (api-0.71):
    ///   cat 'é'            C: ''$'\303\251'     C.UTF-8: é
    ///   head -n 'é'        C: '\303\251'        C.UTF-8: ‘é’
    ///   comm x             C: 'x'               C.UTF-8: ‘x’
    #[test]
    fn a_non_ascii_byte_is_escaped_in_the_c_locale() {
        assert_eq!(qc("é".as_bytes(), S::ShellEscape), "''$'\\303\\251'");
        assert_eq!(q("é", S::ShellEscape), "é");
        assert_eq!(qc("é".as_bytes(), S::Locale), "'\\303\\251'");
        assert_eq!(q("é", S::Locale), "\u{2018}é\u{2019}");
        assert_eq!(qc(b"x", S::Locale), "'x'");
        assert_eq!(qc(b"a b", S::ShellEscape), "'a b'");
        assert_eq!(qc(b"x\ny", S::ShellEscape), "'x'$'\\n''y'");
        assert_eq!(qc(b"it's", S::ShellEscape), "\"it's\"");
        assert_eq!(qc(b"a\xffb", S::ShellEscapeAlways), "'a'$'\\377''b'");
    }

    /// gnulib's second pass keeps `pending_shell_escape_end` (GNU 9.4 `cat NAME`, C.UTF-8).
    /// ls's and stat's own copies of the port missed this.
    #[test]
    fn the_second_pass_starts_where_the_first_left_its_escape() {
        let cases: &[(&[u8], &str)] = &[
            (b"it's\n", "'''it'\\''s'$'\\n'"),
            (b"it's\nx", "'it'\\''s'$'\\n''x'"),
            (b"a'\x01", "'''a'\\'''$'\\001'"),
            (b"\x01'", "''$'\\001'\\'''"),
            (b"a\nb'c", "'a'$'\\n''b'\\''c'"),
        ];
        for (n, want) in cases {
            let got = String::from_utf8(quotearg(n, S::ShellEscape, b":", Codeset::Utf8)).unwrap();
            assert_eq!(&got, want, "{n:?}");
        }
    }

    // GNU ls 9.4 in the reference container, ls --quoting-style=STYLE -- NAME (C.UTF-8)
    #[test]
    fn shell_styles() {
        assert_eq!(q("plain", S::Shell), "plain");
        assert_eq!(q("a b", S::Shell), "'a b'");
        assert_eq!(q("it's", S::Shell), "\"it's\"");
        assert_eq!(q("a$b", S::Shell), "'a$b'");
        assert_eq!(q("plain", S::ShellAlways), "'plain'");
        assert_eq!(q("a\nb", S::ShellEscape), "'a'$'\\n''b'");
        assert_eq!(q("a b", S::ShellEscape), "'a b'");
        assert_eq!(q("plain", S::ShellEscape), "plain");
        assert_eq!(q("#x", S::Shell), "'#x'");
        assert_eq!(q("x#", S::Shell), "x#");
        assert_eq!(q("-x", S::Shell), "-x");
    }

    #[test]
    fn c_and_escape_styles() {
        assert_eq!(q("plain", S::C), "\"plain\"");
        assert_eq!(q("a\"b", S::C), "\"a\\\"b\"");
        assert_eq!(q("a\nb", S::C), "\"a\\nb\"");
        assert_eq!(q("a\\b", S::C), "\"a\\\\b\"");
        assert_eq!(q("a\nb", S::Escape), "a\\nb");
        assert_eq!(q("a\x01b", S::Escape), "a\\001b");
        assert_eq!(q("é", S::C), "\"é\"");
        assert_eq!(qc("é".as_bytes(), S::C), "\"\\303\\251\"");
    }

    #[test]
    fn literal_and_width() {
        let r = quote_listing(b"a\nb", S::Literal, &[], false, Codeset::Utf8);
        assert_eq!(r.bytes, b"a\nb");
        assert!(!r.quoted);
        let r = quote_listing(b"a\nb", S::Literal, &[], true, Codeset::Utf8);
        assert_eq!(r.bytes, b"a?b", "-q");
        assert_eq!(r.width, 3);
        let r = quote_listing("漢字".as_bytes(), S::Literal, &[], false, Codeset::Utf8);
        assert_eq!(r.width, 4);
        let r = quote_listing(b"a\xffb", S::Literal, &[], true, Codeset::Utf8);
        assert_eq!(r.bytes, b"a?b");
        // `ls -q` in the C locale: each byte above 0x7f is one `?`
        let r = quote_listing("é".as_bytes(), S::Literal, &[], true, Codeset::SingleByte);
        assert_eq!((r.bytes.as_slice(), r.width), (&b"??"[..], 2));
    }

    #[test]
    fn extra_characters_and_names() {
        assert_eq!(quotearg(b"a b", S::Escape, b" ", Codeset::Utf8), b"a\\ b");
        assert_eq!(quotearg(b"a|b", S::Literal, b"|", Codeset::Utf8), b"a|b");
        for (n, s) in QuotingStyle::NAMES {
            assert_eq!(QuotingStyle::from_name(n), Some(s));
            assert_eq!(s.name(), n);
        }
        assert_eq!(QuotingStyle::from_name("Shell"), None);
    }
}
