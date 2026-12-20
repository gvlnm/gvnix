//! Backslash-escape decoding in the dialects of GNU `echo -e`, `printf` (format string and
//! `%b` argument) and `tr` (SET operands).

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialect {
    Echo,
    Printf,
    PrintfB,
    Tr,
}

/// Decodes backslash escapes the way one GNU tool does.
///
/// | escape | `echo -e` | `printf` FORMAT | `printf %b` | `tr` |
/// |---|---|---|---|---|
/// | `\a \b \f \n \r \t \v \\` | yes | yes | yes | yes |
/// | `\e` (ESC) | yes | yes | yes | `e` |
/// | `\"` | `\"` | `"` | `"` | `"` |
/// | `\c` | stop | stop | stop | `c` |
/// | `\NNN` | 1–3 octal digits | 1–3 | 1–3 | 1–3, but at most `\377` |
/// | `\0NNN` | `0` + up to 3 more | `\0NN` + digit | `0` + up to 3 more | as `\NNN` |
/// | `\xH`, `\xHH` | yes (`\x` alone stays) | yes (`\x` alone: error) | same as printf | `x` |
/// | `\uHHHH`, `\UHHHHHHHH` | no | yes | yes | `u`/`U` |
/// | other `\c` | `\c` kept | `\c` kept | `\c` kept | `c` |
/// | trailing `\` | `\` | `\` | `\` | `\` + warning |
///
/// Octal values above 255 wrap to a byte (`\0400` → NUL in `echo`), except in `tr`, which stops
/// before the third digit and warns (`\400` → `\040` then `0`). Unicode escapes produce UTF-8;
/// with [`EscapeDecoder::utf8`]`(false)` (C locale) non-ASCII characters are written back as
/// `\uHHHH`/`\UHHHHHHHH` like GNU `printf` does when it cannot convert them. Code points above
/// U+10FFFF are copied literally; surrogates are an [`EscapeError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EscapeDecoder {
    dialect: Dialect,
    utf8: bool,
}

/// The result of [`EscapeDecoder::decode`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Decoded {
    /// The decoded bytes, up to (not including) a `\c` or an error.
    pub bytes: Vec<u8>,
    /// `\c` was seen: GNU produces no further output at all (no newline from `echo`, no further
    /// arguments or format reuse from `printf`).
    pub stop: bool,
    /// Decoding failed here (`printf: missing hexadecimal number in escape`). GNU prints the
    /// bytes decoded so far, then the message, and exits 1.
    pub error: Option<EscapeError>,
    /// Warnings GNU prints to stderr while still producing output (`tr` only).
    pub warnings: Vec<EscapeWarning>,
}

/// A fatal escape error (GNU `printf`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeError {
    /// `\x`, `\u` or `\U` without the required hex digits.
    MissingHex,
    /// `\u`/`\U` naming a surrogate (`U+D800`..`U+DFFF`); `long` is true for `\U`.
    InvalidUniversal {
        /// The code point.
        value: u32,
        /// Written as `\U` (8 digits) rather than `\u` (4 digits).
        long: bool,
    },
}

impl fmt::Display for EscapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            EscapeError::MissingHex => f.write_str("missing hexadecimal number in escape"),
            EscapeError::InvalidUniversal { value, long: false } => {
                write!(f, "invalid universal character name \\u{value:04x}")
            }
            EscapeError::InvalidUniversal { value, long: true } => {
                write!(f, "invalid universal character name \\U{value:08x}")
            }
        }
    }
}

impl std::error::Error for EscapeError {}

/// A non-fatal diagnostic (GNU `tr` prints these as `tr: warning: …`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeWarning {
    /// `\ABC` with a value above `\377`: read as the two-digit `\0AB` followed by `C`.
    AmbiguousOctal {
        /// The three digits as written.
        digits: [u8; 3],
    },
    /// A backslash at the very end of the operand (taken literally).
    TrailingBackslash,
}

impl fmt::Display for EscapeWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            EscapeWarning::AmbiguousOctal { digits: [a, b, c] } => {
                let (a, b, c) = (char::from(a), char::from(b), char::from(c));
                write!(
                    f,
                    "the ambiguous octal escape \\{a}{b}{c} is being\n\tinterpreted as the 2-byte sequence \\0{a}{b}, {c}"
                )
            }
            EscapeWarning::TrailingBackslash => {
                f.write_str("an unescaped backslash at end of string is not portable")
            }
        }
    }
}

/// One decoded unit of input (see [`EscapeDecoder::next_unit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    /// A byte that was not part of an escape.
    Literal(u8),
    /// A byte produced by an escape (`tr` treats `\-` or `\[` differently from `-` and `[`).
    Escaped(u8),
    /// A character from `\u`/`\U`.
    Char(char),
    /// Input bytes copied unchanged (an unknown escape such as `\q` in `echo`, `\x` without
    /// digits in `echo`, or an out-of-range `\U` in `printf`).
    Verbatim(&'a [u8]),
    /// `\c`: stop all output.
    Stop,
}

/// A [`Piece`] with the number of input bytes it consumed and an optional warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EscapeUnit<'a> {
    /// What the input decoded to.
    pub piece: Piece<'a>,
    /// Input bytes consumed (at least 1).
    pub len: usize,
    /// A warning attached to this unit (`tr` only).
    pub warning: Option<EscapeWarning>,
}

fn is_octal(c: Option<&u8>) -> bool {
    matches!(c, Some(b'0'..=b'7'))
}

fn hex_val(c: u8) -> Option<u32> {
    char::from(c).to_digit(16)
}

impl EscapeDecoder {
    /// `echo -e`.
    pub fn echo() -> EscapeDecoder {
        EscapeDecoder {
            dialect: Dialect::Echo,
            utf8: true,
        }
    }

    /// The `printf` FORMAT string (outside conversions).
    pub fn printf() -> EscapeDecoder {
        EscapeDecoder {
            dialect: Dialect::Printf,
            utf8: true,
        }
    }

    /// A `printf %b` argument: like [`EscapeDecoder::printf`] but `\0NNN` takes up to three
    /// digits after the `0`, as `echo -e` does.
    pub fn printf_b() -> EscapeDecoder {
        EscapeDecoder {
            dialect: Dialect::PrintfB,
            utf8: true,
        }
    }

    /// `tr` SET operands (before ranges, classes and `[c*n]` are interpreted).
    pub fn tr() -> EscapeDecoder {
        EscapeDecoder {
            dialect: Dialect::Tr,
            utf8: true,
        }
    }

    /// Whether `\u`/`\U` may produce UTF-8 (a UTF-8 locale; the default) or must fall back to
    /// the `\uHHHH` spelling for non-ASCII characters (the C locale).
    pub fn utf8(mut self, utf8: bool) -> EscapeDecoder {
        self.utf8 = utf8;
        self
    }

    /// Decodes all of `input`, stopping at `\c` or at an error.
    pub fn decode(&self, input: &[u8]) -> Decoded {
        let mut out = Decoded::default();
        let mut i = 0;
        while i < input.len() {
            match self.next_unit(&input[i..]) {
                Ok(u) => {
                    if let Some(w) = u.warning {
                        out.warnings.push(w);
                    }
                    match u.piece {
                        Piece::Literal(b) | Piece::Escaped(b) => out.bytes.push(b),
                        Piece::Char(c) => {
                            self.push_char(&mut out.bytes, c);
                        }
                        Piece::Verbatim(v) => out.bytes.extend_from_slice(v),
                        Piece::Stop => {
                            out.stop = true;
                            return out;
                        }
                    }
                    i += u.len;
                }
                Err(e) => {
                    out.error = Some(e);
                    return out;
                }
            }
        }
        out
    }

    fn push_char(&self, out: &mut Vec<u8>, c: char) {
        let v = u32::from(c);
        if self.utf8 || v < 0x80 {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        } else if v <= 0xFFFF {
            out.extend_from_slice(format!("\\u{v:04X}").as_bytes());
        } else {
            out.extend_from_slice(format!("\\U{v:08X}").as_bytes());
        }
    }

    /// Decodes the unit at the start of `input` (which must not be empty). Lets callers such
    /// as `tr` tell escaped bytes from literal ones.
    pub fn next_unit<'a>(&self, input: &'a [u8]) -> Result<EscapeUnit<'a>, EscapeError> {
        let unit = |piece, len| {
            Ok(EscapeUnit {
                piece,
                len,
                warning: None,
            })
        };
        let Some(&first) = input.first() else {
            return unit(Piece::Verbatim(&[]), 0);
        };
        if first != b'\\' {
            return unit(Piece::Literal(first), 1);
        }
        let Some(&c) = input.get(1) else {
            // A trailing backslash is literal everywhere; tr warns.
            return Ok(EscapeUnit {
                piece: Piece::Literal(b'\\'),
                len: 1,
                warning: (self.dialect == Dialect::Tr).then_some(EscapeWarning::TrailingBackslash),
            });
        };
        let simple = match c {
            b'a' => Some(0x07),
            b'b' => Some(0x08),
            b'f' => Some(0x0c),
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b't' => Some(b'\t'),
            b'v' => Some(0x0b),
            b'\\' => Some(b'\\'),
            _ => None,
        };
        if let Some(b) = simple {
            return unit(Piece::Escaped(b), 2);
        }
        match self.dialect {
            Dialect::Tr => self.tr_escape(input, c),
            Dialect::Echo => match c {
                b'c' => unit(Piece::Stop, 2),
                b'e' => unit(Piece::Escaped(0x1b), 2),
                b'x' => match self.hex(input, 2, 2) {
                    Some((v, n)) => unit(Piece::Escaped(v as u8), 2 + n),
                    None => unit(Piece::Verbatim(&input[..2]), 2),
                },
                b'0'..=b'7' => {
                    let (v, n) = octal(input, if c == b'0' { 2 } else { 1 }, 3);
                    let skip = usize::from(c == b'0');
                    unit(Piece::Escaped(v as u8), 1 + skip + n)
                }
                _ => unit(Piece::Verbatim(&input[..2]), 2),
            },
            Dialect::Printf | Dialect::PrintfB => match c {
                b'c' => unit(Piece::Stop, 2),
                b'e' => unit(Piece::Escaped(0x1b), 2),
                b'"' => unit(Piece::Escaped(b'"'), 2),
                b'x' => match self.hex(input, 2, 2) {
                    Some((v, n)) => unit(Piece::Escaped(v as u8), 2 + n),
                    None => Err(EscapeError::MissingHex),
                },
                b'0'..=b'7' => {
                    let skip = usize::from(self.dialect == Dialect::PrintfB && c == b'0');
                    let (v, n) = octal(input, 1 + skip, 3);
                    unit(Piece::Escaped(v as u8), 1 + skip + n)
                }
                b'u' | b'U' => {
                    let digits = if c == b'u' { 4 } else { 8 };
                    let mut v: u32 = 0;
                    for k in 0..digits {
                        match input.get(2 + k).and_then(|&d| hex_val(d)) {
                            Some(d) => v = v.wrapping_mul(16).wrapping_add(d),
                            None => return Err(EscapeError::MissingHex),
                        }
                    }
                    if (0xD800..=0xDFFF).contains(&v) {
                        return Err(EscapeError::InvalidUniversal {
                            value: v,
                            long: c == b'U',
                        });
                    }
                    match char::from_u32(v) {
                        Some(ch) => unit(Piece::Char(ch), 2 + digits),
                        // GNU prints the escape back when the character cannot be converted.
                        None => unit(Piece::Verbatim(&input[..2 + digits]), 2 + digits),
                    }
                }
                _ => unit(Piece::Verbatim(&input[..2]), 2),
            },
        }
    }

    fn tr_escape<'a>(&self, input: &'a [u8], c: u8) -> Result<EscapeUnit<'a>, EscapeError> {
        if !(b'0'..=b'7').contains(&c) {
            // Unknown escapes (including \e, \x, \c, \u) mean the character itself.
            return Ok(EscapeUnit {
                piece: Piece::Escaped(c),
                len: 2,
                warning: None,
            });
        }
        let mut v = u32::from(c - b'0');
        let mut len = 2;
        let mut warning = None;
        if is_octal(input.get(2)) {
            v = v * 8 + u32::from(input[2] - b'0');
            len = 3;
            if is_octal(input.get(3)) {
                let next = v * 8 + u32::from(input[3] - b'0');
                if next < 256 {
                    v = next;
                    len = 4;
                } else {
                    warning = Some(EscapeWarning::AmbiguousOctal {
                        digits: [input[1], input[2], input[3]],
                    });
                }
            }
        }
        Ok(EscapeUnit {
            piece: Piece::Escaped(v as u8),
            len,
            warning,
        })
    }

    /// Up to `max` hex digits at `input[at..]`; `None` if there is none.
    fn hex(&self, input: &[u8], at: usize, max: usize) -> Option<(u32, usize)> {
        let mut v = 0;
        let mut n = 0;
        while n < max {
            match input.get(at + n).and_then(|&d| hex_val(d)) {
                Some(d) => v = v * 16 + d,
                None => break,
            }
            n += 1;
        }
        (n > 0).then_some((v, n))
    }
}

/// Up to `max` octal digits at `input[at..]` (possibly none): (value, digits read).
fn octal(input: &[u8], at: usize, max: usize) -> (u32, usize) {
    let mut v = 0u32;
    let mut n = 0;
    while n < max && is_octal(input.get(at + n)) {
        v = v * 8 + u32::from(input[at + n] - b'0');
        n += 1;
    }
    (v, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(d: EscapeDecoder, s: &[u8]) -> Vec<u8> {
        let r = d.decode(s);
        assert_eq!(r.error, None, "{:?}", String::from_utf8_lossy(s));
        r.bytes
    }

    // Columns: input, `/usr/bin/echo -ne`, `/usr/bin/printf FORMAT`, `/usr/bin/printf %b`
    // (GNU 9.4, LC_ALL=C.UTF-8). `None` = an error.
    #[test]
    fn echo_printf_table() {
        type Row = (
            &'static [u8],
            &'static [u8],
            Option<&'static [u8]>,
            Option<&'static [u8]>,
        );
        let rows: &[Row] = &[
            (b"a\\nb", b"a\nb", Some(b"a\nb"), Some(b"a\nb")),
            (
                b"\\t\\v\\f\\r\\a\\b\\e\\E",
                b"\t\x0b\x0c\r\x07\x08\x1b\\E",
                Some(b"\t\x0b\x0c\r\x07\x08\x1b\\E"),
                Some(b"\t\x0b\x0c\r\x07\x08\x1b\\E"),
            ),
            (b"\\\\", b"\\", Some(b"\\"), Some(b"\\")),
            (b"\\0", b"\0", Some(b"\0"), Some(b"\0")),
            (b"\\0101", b"A", Some(b"\x081"), Some(b"A")),
            (b"\\01017", b"A7", Some(b"\x0817"), Some(b"A7")),
            (b"\\0400", b"\0", Some(b"\x200"), Some(b"\0")),
            (b"\\101", b"A", Some(b"A"), Some(b"A")),
            (b"\\1", b"\x01", Some(b"\x01"), Some(b"\x01")),
            (b"\\08", b"\x008", Some(b"\x008"), Some(b"\x008")),
            (b"\\0777", b"\xff", Some(b"?7"), Some(b"\xff")),
            (b"\\377", b"\xff", Some(b"\xff"), Some(b"\xff")),
            (b"\\400", b"\0", Some(b"\0"), Some(b"\0")),
            (b"\\8", b"\\8", Some(b"\\8"), Some(b"\\8")),
            (b"\\x41", b"A", Some(b"A"), Some(b"A")),
            (b"\\x4", b"\x04", Some(b"\x04"), Some(b"\x04")),
            (b"\\x414", b"A4", Some(b"A4"), Some(b"A4")),
            (b"\\x7z", b"\x07z", Some(b"\x07z"), Some(b"\x07z")),
            (b"\\x", b"\\x", None, None),
            (b"\\xg", b"\\xg", None, None),
            (b"\\q", b"\\q", Some(b"\\q"), Some(b"\\q")),
            (b"\\N", b"\\N", Some(b"\\N"), Some(b"\\N")),
            (b"\\%", b"\\%", Some(b"\\%"), Some(b"\\%")),
            (b"\\\"", b"\\\"", Some(b"\""), Some(b"\"")),
            (b"\\'", b"\\'", Some(b"\\'"), Some(b"\\'")),
            (b"\\?", b"\\?", Some(b"\\?"), Some(b"\\?")),
            (b"\\", b"\\", Some(b"\\"), Some(b"\\")),
            (b"a\\", b"a\\", Some(b"a\\"), Some(b"a\\")),
            (
                b"\\u00e9",
                b"\\u00e9",
                Some("é".as_bytes()),
                Some("é".as_bytes()),
            ),
            (
                b"\\u00e9x",
                b"\\u00e9x",
                Some("éx".as_bytes()),
                Some("éx".as_bytes()),
            ),
            (b"\\u0041", b"\\u0041", Some(b"A"), Some(b"A")),
            (b"\\u0024", b"\\u0024", Some(b"$"), Some(b"$")),
            (b"\\u009f", b"\\u009f", Some(b"\xc2\x9f"), Some(b"\xc2\x9f")),
            (
                b"\\uE000",
                b"\\uE000",
                Some(b"\xee\x80\x80"),
                Some(b"\xee\x80\x80"),
            ),
            (
                b"\\uffff",
                b"\\uffff",
                Some(b"\xef\xbf\xbf"),
                Some(b"\xef\xbf\xbf"),
            ),
            (
                b"\\U0001F600",
                b"\\U0001F600",
                Some(b"\xf0\x9f\x98\x80"),
                Some(b"\xf0\x9f\x98\x80"),
            ),
            (
                b"\\U0010FFFF",
                b"\\U0010FFFF",
                Some(b"\xf4\x8f\xbf\xbf"),
                Some(b"\xf4\x8f\xbf\xbf"),
            ),
            (b"\\U00000041", b"\\U00000041", Some(b"A"), Some(b"A")),
            (
                b"\\U00110000",
                b"\\U00110000",
                Some(b"\\U00110000"),
                Some(b"\\U00110000"),
            ),
            (b"\\u", b"\\u", None, None),
            (b"\\u12", b"\\u12", None, None),
            (b"\\U0041", b"\\U0041", None, None),
            (b"\\uD800", b"\\uD800", None, None),
        ];
        for &(input, echo, printf, printf_b) in rows {
            let what = String::from_utf8_lossy(input);
            assert_eq!(dec(EscapeDecoder::echo(), input), echo, "echo {what}");
            let p = EscapeDecoder::printf().decode(input);
            assert_eq!(
                p.error.is_none().then_some(p.bytes),
                printf.map(<[u8]>::to_vec),
                "printf {what}"
            );
            let b = EscapeDecoder::printf_b().decode(input);
            assert_eq!(
                b.error.is_none().then_some(b.bytes),
                printf_b.map(<[u8]>::to_vec),
                "%b {what}"
            );
        }
    }

    #[test]
    fn stop_and_errors() {
        for d in [
            EscapeDecoder::echo(),
            EscapeDecoder::printf(),
            EscapeDecoder::printf_b(),
        ] {
            let r = d.decode(b"ab\\cde");
            assert_eq!((r.bytes.as_slice(), r.stop), (&b"ab"[..], true));
            let r = d.decode(b"\\c");
            assert_eq!((r.bytes.len(), r.stop), (0, true));
        }
        let r = EscapeDecoder::echo().decode(b"no stop");
        assert!(!r.stop && r.error.is_none() && r.warnings.is_empty());
        // `printf 'ab\x'` prints "ab", then the error.
        let r = EscapeDecoder::printf().decode(b"ab\\xyz");
        assert_eq!(r.bytes, b"ab");
        assert_eq!(r.error, Some(EscapeError::MissingHex));
        assert_eq!(
            r.error.map(|e| e.to_string()).as_deref(),
            Some("missing hexadecimal number in escape")
        );
        let r = EscapeDecoder::printf().decode(b"\\uDFFF");
        assert_eq!(
            r.error,
            Some(EscapeError::InvalidUniversal {
                value: 0xdfff,
                long: false
            })
        );
        // `printf: invalid universal character name \udfff`
        assert_eq!(
            r.error.map(|e| e.to_string()).as_deref(),
            Some("invalid universal character name \\udfff")
        );
        let e = EscapeError::InvalidUniversal {
            value: 0xd800,
            long: true,
        };
        assert_eq!(
            e.to_string(),
            "invalid universal character name \\U0000d800"
        );
    }

    // `LC_ALL=C /usr/bin/printf 'é'` prints `é`.
    #[test]
    fn c_locale_fallback() {
        let d = EscapeDecoder::printf().utf8(false);
        assert_eq!(dec(d, b"\\u00e9"), b"\\u00E9");
        assert_eq!(dec(d, b"\\u0041"), b"A");
        assert_eq!(dec(d, b"\\uE000"), b"\\uE000");
        assert_eq!(dec(d, b"\\U0001F600"), b"\\U0001F600");
        assert_eq!(dec(d, b"\\u009f"), b"\\u009F");
    }

    // `printf '%b' "$(printf '\\%03o' $(seq 1 255))" | tr -cd SET` (GNU 9.4)
    #[test]
    fn tr_dialect() {
        let tr = EscapeDecoder::tr();
        let rows: &[(&[u8], &[u8])] = &[
            (b"\\t\\v\\f\\r\\a\\b\\n\\\\", b"\t\x0b\x0c\r\x07\x08\n\\"),
            (b"\\e", b"e"),
            (b"\\E", b"E"),
            (b"\\q", b"q"),
            (b"\\x41", b"x41"),
            (b"\\x", b"x"),
            (b"\\101", b"A"),
            (b"\\0101", b"\x081"),
            (b"\\1", b"\x01"),
            (b"\\18", b"\x018"),
            (b"\\378", b"\x1f8"),
            (b"\\0", b"\0"),
            (b"\\-", b"-"),
            (b"\\[", b"["),
            (b"\\]", b"]"),
            (b"\\c", b"c"),
            (b"\\N", b"N"),
            (b"\\8", b"8"),
            (b"\\u00e9", b"u00e9"),
        ];
        for &(input, want) in rows {
            let r = tr.decode(input);
            assert_eq!(r.bytes, want, "{}", String::from_utf8_lossy(input));
            assert!(r.warnings.is_empty() && !r.stop && r.error.is_none());
        }
        // `tr: warning: the ambiguous octal escape \400 is being
        //  	interpreted as the 2-byte sequence \040, 0`
        let r = tr.decode(b"\\400");
        assert_eq!(r.bytes, b" 0");
        assert_eq!(
            r.warnings,
            [EscapeWarning::AmbiguousOctal { digits: *b"400" }]
        );
        assert_eq!(
            r.warnings[0].to_string(),
            "the ambiguous octal escape \\400 is being\n\tinterpreted as the 2-byte sequence \\040, 0"
        );
        let r = tr.decode(b"\\777");
        assert_eq!(r.bytes, b"?7");
        let r = tr.decode(b"a\\");
        assert_eq!(r.bytes, b"a\\");
        assert_eq!(r.warnings, [EscapeWarning::TrailingBackslash]);
        assert_eq!(
            r.warnings[0].to_string(),
            "an unescaped backslash at end of string is not portable"
        );
    }

    #[test]
    fn units_distinguish_escaped_bytes() {
        let tr = EscapeDecoder::tr();
        let u = tr.next_unit(b"\\-x");
        assert_eq!(
            u,
            Ok(EscapeUnit {
                piece: Piece::Escaped(b'-'),
                len: 2,
                warning: None
            })
        );
        let u = tr.next_unit(b"-x");
        assert_eq!(
            u,
            Ok(EscapeUnit {
                piece: Piece::Literal(b'-'),
                len: 1,
                warning: None
            })
        );
        let p = EscapeDecoder::printf();
        assert_eq!(
            p.next_unit(b"\\u00e9!").map(|u| (u.piece, u.len)),
            Ok((Piece::Char('é'), 6))
        );
        assert_eq!(
            p.next_unit(b"\\q").map(|u| u.piece),
            Ok(Piece::Verbatim(b"\\q"))
        );
        assert_eq!(p.next_unit(b"\\c").map(|u| u.piece), Ok(Piece::Stop));
        assert_eq!(p.next_unit(b"").map(|u| u.len), Ok(0));
        // Non-ASCII literal bytes pass through untouched.
        assert_eq!(
            dec(EscapeDecoder::echo(), "é\\t".as_bytes()),
            "é\t".as_bytes()
        );
        assert_eq!(dec(EscapeDecoder::echo(), b"\xff\\n"), b"\xff\n");
    }
}
