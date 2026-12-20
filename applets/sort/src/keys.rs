//! Sort keys: what `-k KEYDEF`, the obsolete `+POS1 [-POS2]` and the global ordering options
//! describe (GNU `sort` semantics, documented in its manual and checked against GNU 9.4
//! with `xtask gnu-run`).

use gvnix_applet_api::prelude::*;

/// Characters a key ignores (`-d`, `-i`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ignore {
    #[default]
    None,
    /// `-i`: everything that is not printable.
    NonPrinting,
    /// `-d`: everything but letters, digits and blanks.
    NonDictionary,
}

/// One sort key. Field and character positions are zero-based counts of what to skip;
/// `sword == NONE` means "from the start of the line" and `eword == NONE` "to its end".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub sword: usize,
    pub schar: usize,
    pub eword: usize,
    /// Characters of the end field to include; 0 = the whole end field.
    pub echar: usize,
    pub ignore: Ignore,
    /// `-f`: fold lower case to upper case.
    pub fold: bool,
    /// `b` on the start position.
    pub skipsblanks: bool,
    /// `b` on the end position.
    pub skipeblanks: bool,
    pub numeric: bool,
    pub general: bool,
    pub human: bool,
    pub month: bool,
    pub random: bool,
    pub version: bool,
    pub reverse: bool,
    /// Given as `+POS1 [-POS2]`.
    pub traditional: bool,
    /// Structured input: `-k NAME` sorts by the typed field `NAME` (spec card §4.1).
    pub field: Option<String>,
}

/// "No position": the whole line on that side.
pub const NONE: usize = usize::MAX;

impl Default for Key {
    fn default() -> Self {
        Key {
            sword: 0,
            schar: 0,
            eword: NONE,
            echar: 0,
            ignore: Ignore::None,
            fold: false,
            skipsblanks: false,
            skipeblanks: false,
            numeric: false,
            general: false,
            human: false,
            month: false,
            random: false,
            version: false,
            reverse: false,
            traditional: false,
            field: None,
        }
    }
}

/// Which side(s) of a key an ordering `b` applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blanks {
    Start,
    End,
    Both,
}

impl Key {
    /// The global key: the whole line, options from the command line.
    pub fn global() -> Key {
        Key {
            sword: NONE,
            ..Key::default()
        }
    }

    pub fn is_numeric(&self) -> bool {
        self.numeric || self.general || self.human
    }

    /// No ordering option at all (`-r` does not count): such a key inherits the global ones.
    pub fn is_default(&self) -> bool {
        !(self.ignore != Ignore::None
            || self.fold
            || self.skipsblanks
            || self.skipeblanks
            || self.is_numeric()
            || self.month
            || self.version
            || self.random)
    }

    /// Applies the ordering letters at the start of `s`; returns what is left.
    pub fn set_ordering<'a>(&mut self, s: &'a [u8], blanks: Blanks) -> &'a [u8] {
        let mut i = 0;
        while i < s.len() {
            match s[i] {
                b'b' => {
                    if blanks != Blanks::End {
                        self.skipsblanks = true;
                    }
                    if blanks != Blanks::Start {
                        self.skipeblanks = true;
                    }
                }
                b'd' => self.ignore = Ignore::NonDictionary,
                b'f' => self.fold = true,
                b'g' => self.general = true,
                b'h' => self.human = true,
                // -d implies -i, not the other way round: option order does not matter
                b'i' => {
                    if self.ignore == Ignore::None {
                        self.ignore = Ignore::NonPrinting;
                    }
                }
                b'M' => self.month = true,
                b'n' => self.numeric = true,
                b'R' => self.random = true,
                b'r' => self.reverse = true,
                b'V' => self.version = true,
                _ => return &s[i..],
            }
            i += 1;
        }
        &s[i..]
    }

    /// The short options that give this key's ordering, in GNU's order (`bdfghiMnRrV`).
    pub fn opts(&self) -> String {
        let mut o = String::new();
        if self.skipsblanks || self.skipeblanks {
            o.push('b');
        }
        if self.ignore == Ignore::NonDictionary {
            o.push('d');
        }
        if self.fold {
            o.push('f');
        }
        if self.general {
            o.push('g');
        }
        if self.human {
            o.push('h');
        }
        if self.ignore == Ignore::NonPrinting {
            o.push('i');
        }
        if self.month {
            o.push('M');
        }
        if self.numeric {
            o.push('n');
        }
        if self.random {
            o.push('R');
        }
        if self.reverse {
            o.push('r');
        }
        if self.version {
            o.push('V');
        }
        o
    }

    /// Two ordering options that cannot be combined (`-nM`, `-gn`, `-dn`, `-nR`, …).
    pub fn incompatible(&self) -> bool {
        let n = u8::from(self.numeric)
            + u8::from(self.general)
            + u8::from(self.human)
            + u8::from(self.month)
            + u8::from(self.version || self.random || self.ignore != Ignore::None);
        n > 1
    }

    /// Copies the global ordering options into a key that has none of its own.
    pub fn inherit(&mut self, g: &Key) {
        self.ignore = g.ignore;
        self.fold = g.fold;
        self.skipsblanks = g.skipsblanks;
        self.skipeblanks = g.skipeblanks;
        self.month = g.month;
        self.numeric = g.numeric;
        self.general = g.general;
        self.human = g.human;
        self.version = g.version;
        self.random = g.random;
        self.reverse = g.reverse;
    }
}

/// Why a field count did not parse.
#[derive(Debug, PartialEq, Eq)]
pub struct CountError;

/// gnulib `xstrtoumax` for a field count: optional white space and `+`, decimal digits (a
/// `-` is invalid); a value too large for `usize` saturates. Returns the value and the rest.
pub fn field_count(s: &[u8]) -> Result<(usize, &[u8]), CountError> {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
        i += 1;
    }
    if s.get(i) == Some(&b'-') {
        return Err(CountError);
    }
    if s.get(i) == Some(&b'+') {
        i += 1;
    }
    let start = i;
    let mut v: usize = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        v = v
            .checked_mul(10)
            .and_then(|v| v.checked_add(usize::from(s[i] - b'0')))
            .unwrap_or(NONE);
        i += 1;
    }
    if i == start {
        return Err(CountError);
    }
    Ok((v, &s[i..]))
}

/// GNU `quote`: ‘x’ in a UTF-8 locale, 'x' otherwise.
pub fn quote_l(s: &str, utf8: bool) -> String {
    // the core quotes by codeset since api-0.71; the scope pins the one sort decided on
    use gvnix_applet_api::locale::{Codeset, CodesetScope};
    let _cs = CodesetScope::set(if utf8 {
        Codeset::Utf8
    } else {
        Codeset::SingleByte
    });
    quote_arg(s)
}

/// Whether a locale name's character set is UTF-8 (GNU quotes and measures text so).
pub fn is_utf8(locale: &str) -> bool {
    let l = locale.to_ascii_lowercase();
    l.contains("utf-8") || l.contains("utf8")
}

fn quoted(s: &[u8], utf8: bool) -> String {
    quote_l(&String::from_utf8_lossy(s), utf8) // lint: allow(lossy) the spec in a message
}

fn bad_spec(spec: &[u8], why: &str, utf8: bool) -> String {
    format!("{why}: invalid field specification {}", quoted(spec, utf8))
}

fn bad_count(why: &str, rest: &[u8], utf8: bool) -> String {
    format!("{why}: invalid count at start of {}", quoted(rest, utf8))
}

/// A field name for structured input (`-k size`, `-k owner.name`): what GNU would reject as
/// "invalid number at field start".
pub fn is_field_name(s: &[u8]) -> bool {
    !s.is_empty()
        && (s[0].is_ascii_alphabetic() || s[0] == b'_')
        && s.iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.')
}

/// What `parse_field_count` answers for a KEYDEF whose field does not start with a
/// digit (sort.c:4518). `parse_keydef` accepts such a KEYDEF as a field name for
/// structured input (spec card §4.1) and leaves this message to the caller: `args`
/// keeps it as the error of that argument's own position, `rows` reports it when the
/// edge carries text.
pub fn field_start_error(spec: &[u8], utf8: bool) -> String {
    bad_count("invalid number at field start", spec, utf8)
}

/// Parses `-k KEYDEF` (`F[.C][OPTS][,F[.C][OPTS]]`). The error is GNU's message (exit 2).
/// A field name gives a key with `field` set; whether the input has that field is decided
/// later (`describe`, `run`), where text input gets GNU's message for it.
pub fn parse_keydef(spec: &[u8], utf8: bool) -> Result<Key, String> {
    let mut key = Key::default();
    if is_field_name(spec) {
        key.sword = NONE;
        key.field = Some(String::from_utf8_lossy(spec).into_owned()); // lint: allow(lossy) ASCII by is_field_name
        return Ok(key);
    }
    let (sword, mut s) = field_count(spec).map_err(|_| field_start_error(spec, utf8))?;
    if sword == 0 {
        return Err(bad_spec(spec, "field number is zero", utf8));
    }
    key.sword = sword - 1;
    if s.first() == Some(&b'.') {
        let (schar, rest) = field_count(&s[1..])
            .map_err(|_| bad_count("invalid number after '.'", &s[1..], utf8))?;
        if schar == 0 {
            return Err(bad_spec(spec, "character offset is zero", utf8));
        }
        key.schar = schar - 1;
        s = rest;
    }
    if key.sword == 0 && key.schar == 0 {
        key.sword = NONE;
    }
    s = key.set_ordering(s, Blanks::Start);
    if s.first() == Some(&b',') {
        let (eword, rest) = field_count(&s[1..])
            .map_err(|_| bad_count("invalid number after ','", &s[1..], utf8))?;
        if eword == 0 {
            return Err(bad_spec(spec, "field number is zero", utf8));
        }
        key.eword = eword - 1;
        s = rest;
        if s.first() == Some(&b'.') {
            let (echar, rest) = field_count(&s[1..])
                .map_err(|_| bad_count("invalid number after '.'", &s[1..], utf8))?;
            key.echar = echar;
            s = rest;
        }
        s = key.set_ordering(s, Blanks::End);
    } else {
        key.eword = NONE;
        key.echar = 0;
    }
    if !s.is_empty() {
        return Err(bad_spec(spec, "stray character in field spec", utf8));
    }
    Ok(key)
}

/// The obsolete `+POS1`: `None` when `arg` (after the `+`) is not one, so it is a file name.
pub fn parse_plus_pos(pos: &[u8]) -> Option<Key> {
    let mut key = Key::default();
    let (sword, mut s) = field_count(pos).ok()?;
    key.sword = sword;
    if s.first() == Some(&b'.') {
        let (schar, rest) = field_count(&s[1..]).ok()?;
        key.schar = schar;
        s = rest;
    }
    if key.sword == 0 && key.schar == 0 {
        key.sword = NONE;
    }
    if !key.set_ordering(s, Blanks::Start).is_empty() {
        return None;
    }
    Some(key)
}

/// The obsolete `-POS2` after a `+POS1` (`arg` without the `-`).
pub fn parse_minus_pos(key: &mut Key, arg: &[u8], utf8: bool) -> Result<(), String> {
    let (eword, mut s) =
        field_count(arg).map_err(|_| bad_count("invalid number after '-'", arg, utf8))?;
    key.eword = eword;
    if s.first() == Some(&b'.') {
        let (echar, rest) = field_count(&s[1..])
            .map_err(|_| bad_count("invalid number after '.'", &s[1..], utf8))?;
        key.echar = echar;
        s = rest;
    }
    // +A.x -B.y is -k A+1.x+1,B.y when y is 0, and -k A+1.x+1,B+1.y otherwise
    if key.echar == 0 && key.eword != 0 {
        key.eword -= 1;
    }
    if !key.set_ordering(s, Blanks::End).is_empty() {
        let mut full = b"-".to_vec();
        full.extend_from_slice(arg);
        return Err(bad_spec(&full, "stray character in field spec", utf8));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_keydef_t(s: &[u8]) -> Result<Key, String> {
        parse_keydef(s, true)
    }

    #[test]
    fn quoting_follows_the_locale() {
        assert_eq!(quote_l("x", true), "‘x’");
        assert_eq!(quote_l("x", false), "'x'");
        assert_eq!(quote_l("it's", false), "'it\\'s'");
        assert!(is_utf8("C.UTF-8") && is_utf8("en_US.utf8") && !is_utf8("C"));
        assert_eq!(
            parse_keydef(b"0", false).unwrap_err(),
            "field number is zero: invalid field specification '0'"
        );
    }

    #[test]
    fn keydefs() {
        let k = parse_keydef_t(b"2,3").unwrap();
        assert_eq!((k.sword, k.schar, k.eword, k.echar), (1, 0, 2, 0));
        let k = parse_keydef_t(b"1").unwrap();
        assert_eq!((k.sword, k.eword), (NONE, NONE));
        let k = parse_keydef_t(b"1.3n,1.5r").unwrap();
        assert_eq!((k.sword, k.schar, k.eword, k.echar), (0, 2, 0, 5));
        assert!(k.numeric && k.reverse);
        let k = parse_keydef_t(b"2b,2b").unwrap();
        assert!(k.skipsblanks && k.skipeblanks);
        let k = parse_keydef_t(b"2b").unwrap();
        assert!(k.skipsblanks && !k.skipeblanks);
        assert_eq!(
            parse_keydef_t(b"0").unwrap_err(),
            "field number is zero: invalid field specification ‘0’"
        );
        assert_eq!(
            parse_keydef_t(b"1.0").unwrap_err(),
            "character offset is zero: invalid field specification ‘1.0’"
        );
        assert_eq!(
            parse_keydef_t(b"1,0").unwrap_err(),
            "field number is zero: invalid field specification ‘1,0’"
        );
        assert_eq!(
            parse_keydef_t(b"-2").unwrap_err(),
            "invalid number at field start: invalid count at start of ‘-2’"
        );
        assert_eq!(
            parse_keydef_t(b"1,x").unwrap_err(),
            "invalid number after ',': invalid count at start of ‘x’"
        );
        assert_eq!(
            parse_keydef_t(b"1.x").unwrap_err(),
            "invalid number after '.': invalid count at start of ‘x’"
        );
        assert_eq!(
            parse_keydef_t(b"1x").unwrap_err(),
            "stray character in field spec: invalid field specification ‘1x’"
        );
        assert_eq!(parse_keydef_t(b" 2").unwrap().sword, 1);
        assert_eq!(parse_keydef_t(b"+2").unwrap().sword, 1);
        assert_eq!(
            parse_keydef_t(b"99999999999999999999999").unwrap().sword,
            NONE - 1
        );
        assert_eq!(
            parse_keydef_t(b"size").unwrap().field.as_deref(),
            Some("size")
        );
    }

    #[test]
    fn legacy_positions() {
        let k = parse_plus_pos(b"1").unwrap();
        assert_eq!((k.sword, k.eword), (1, NONE));
        assert!(parse_plus_pos(b"1x").is_none());
        assert!(parse_plus_pos(b"x").is_none());
        let mut k = parse_plus_pos(b"1n").unwrap();
        assert!(k.numeric);
        parse_minus_pos(&mut k, b"2", true).unwrap();
        assert_eq!((k.eword, k.echar), (1, 0));
        let mut k = parse_plus_pos(b"0").unwrap();
        assert_eq!(k.sword, NONE);
        parse_minus_pos(&mut k, b"1.2", true).unwrap();
        assert_eq!((k.eword, k.echar), (1, 2));
        assert!(parse_minus_pos(&mut k, b"1q", true).is_err());
    }

    #[test]
    fn options_and_compatibility() {
        let mut k = Key::default();
        k.set_ordering(b"dfi", Blanks::Both);
        assert_eq!(k.ignore, Ignore::NonDictionary);
        assert_eq!(k.opts(), "df");
        assert!(!k.is_default());
        let mut k = Key::default();
        k.set_ordering(b"nM", Blanks::Both);
        assert!(k.incompatible());
        let mut k = Key::default();
        k.set_ordering(b"nfb", Blanks::Both);
        assert!(!k.incompatible());
        let mut k = Key::default();
        k.set_ordering(b"r", Blanks::Both);
        assert!(k.is_default());
    }
}
