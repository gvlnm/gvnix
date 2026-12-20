// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// Set syntax: `a-z`, `[:alpha:]`, `[=c=]`, `[c*n]`, `[c*]` and the escapes `\n \t \\ \NNN`
// (spec card §2), plus the rules that turn two sets into a mapping (§7.3, §7.4, §7.5).
//
// The set *language* is upstream's:
// vendor/uutils-coreutils/src/uu/tr/src/operation.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`Class`, `Sequence`, `BadSequence`, `range_endpoint_to_string`) and
// vendor/uutils-coreutils/src/uu/tr/src/unicode_table.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (the class tables).
//
// The set *validation* and the translation table are the reference's, ported function by
// function from GNU coreutils 9.4 `src/tr.c` (the 9.4 tarball, quoted exactly; every rule
// below cites its lines):
//
//   parse_str                tr.c:1346-1349    `unquote` then `build_spec_list`, one operand
//   main's two calls         tr.c:1764-1776    SET1, then SET2, then `validate` — the order
//   get_next                 tr.c:1011-1128    one character of a set, from `tail`/`state`
//   skip_construct           tr.c:990-993      discard the rest of the current construct
//   validate_case_classes    tr.c:1162-1220    the [:upper:]/[:lower:] correspondence
//   get_spec_stats           tr.c:1236-1309    a set's length and its flags
//   get_s1_spec_stats        tr.c:1311-1317    … complemented: the cardinality, not the length
//   get_s2_spec_stats        tr.c:1319-1329    … and the `[c*]` padding
//   string2_extend           tr.c:1364-1408    repeat SET2's last character
//   homogeneous_spec_list    tr.c:1413-1427    is exactly one character in this set?
//   validate                 tr.c:1438-1498    every error, in this order
//   set_initialize           tr.c:1663-1676    a set as a 256-entry membership table
//   the table                tr.c:1811-1877    what `tr` finally maps (`main`)
//
// upstream walks none of that: `Sequence::solve_set_characters` expands both sets into
// `Vec<u8>` and re-derives these rules from the expansions, which gives different answers
// for eleven of the rules. `UPSTREAM.md` lists each one; `validate` here is the reference's.
//
// Three deliberate differences from upstream remain, each recorded in `UPSTREAM.md`:
//
// * the parser is written directly instead of with `nom`, which is not a dependency an
//   applet may use (04 §1). The grammar, the order in which the alternatives are tried, and
//   what each accepts are upstream's; every rule is pinned by a test in this module and by
//   the ported upstream tests.
// * escapes are decoded by the API's `EscapeDecoder::tr` (04 §4) instead of a private copy.
//   It implements GNU's octal rules including the `\400` ambiguity warning in one pass over
//   the operand, which is what GNU's `expand()` does; upstream needs two octal variants
//   because its nom alternatives are tried per construct.
// * a set is never materialized. [`Cursor`] walks a construct list the way `get_next` does
//   and a `[c*n]` stays a number, so `[a*18446744073709551614]` costs nothing to describe
//   (08 §2: cost memory in proportion to the data, never to a number). The reference
//   materializes both sets (`build_spec_list` + `set_initialize`), so it swaps in RAM at
//   such counts and is still running after the 30 s timeout of `xtask gnu-run` (exit 124);
//   doing better there is allowed by 08 §2 as long as the bytes match. Where walking would
//   repeat the same work — the same pair, or the same character — the walk skips the run
//   (`Cursor::constant_run`), which is what keeps `tr '[a*9e18]' xy` at one step.

use std::ffi::OsStr;

use gvnix_applet_api::prelude::*;

// upstream: src/uu/tr/src/unicode_table.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (verbatim)
// plus the four ASCII bounds the class tables in this file are written with (tr.c spells the
// same ranges out; they are named here so `is_member` reads as the reference's table).
mod unicode_table {
    pub static HT: u8 = 0x9;
    pub static LF: u8 = 0xA;
    pub static VT: u8 = 0xB;
    pub static FF: u8 = 0xC;
    pub static CR: u8 = 0xD;
    pub static SPACE: u8 = 0x20;
    pub static SPACES: &[u8] = &[HT, LF, VT, FF, CR, SPACE];
    pub static BLANK: &[u8] = &[HT, SPACE];
    pub static DEL: u8 = 0x7F;
    pub static EXCLAM: u8 = 0x21;
    pub static AT: u8 = 0x40;
    pub static GRAVE: u8 = 0x60;
    pub static TILDE: u8 = 0x7E;
}

/// A character class, as named by `[:name:]`.
// upstream: src/uu/tr/src/operation.rs (`enum Class`), verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Alnum,
    Alpha,
    Blank,
    Control,
    Digit,
    Graph,
    Lower,
    Print,
    Punct,
    Space,
    Upper,
    Xdigit,
}

/// Which case a construct converts, if any: tr.c's `enum Upper_Lower_class` (tr.c:84-88).
/// `get_next` reports it only for `[:upper:]` and `[:lower:]` (tr.c:1052-1065), and only
/// `validate_case_classes` (tr.c:1162) and the table build (tr.c:1845-1875) read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UlClass {
    Lower,
    Upper,
    None,
}

/// A repeat count or a set length. GNU's `count` is `uintmax_t` (tr.c:46) and nothing
/// above `REPEAT_COUNT_MAXIMUM` is ever accepted, so `u64` is enough.
pub type Count = u64;

/// `REPEAT_COUNT_MAXIMUM`, which is `BEGIN_STATE` = `UINTMAX_MAX - 1` (tr.c:53, tr.c:64).
/// A `[c*n]` count may not exceed it (tr.c:802) and neither may a set's total length
/// (tr.c:1302-1304).
pub const REPEAT_COUNT_MAXIMUM: Count = Count::MAX - 1;

// The reference's class tables are the ASCII ones its C.UTF-8 locale gives; no byte above
// 0x7f is a member of any class (`cargo xtask gnu-run tr`, and the class rows of
// tests/gnu-diff.yaml over the `nul-bytes`/`invalid-utf8`/`random-1mib` corpora pin it).
impl Class {
    /// `is_char_class_member` (tr.c:366-410) for one byte.
    pub fn is_member(self, b: u8) -> bool {
        match self {
            Self::Alnum => b.is_ascii_alphanumeric(),
            Self::Alpha => b.is_ascii_alphabetic(),
            Self::Blank => unicode_table::BLANK.contains(&b),
            Self::Control => b < unicode_table::SPACE || b == unicode_table::DEL,
            Self::Digit => b.is_ascii_digit(),
            Self::Graph => (unicode_table::EXCLAM..=unicode_table::TILDE).contains(&b),
            Self::Lower => b.is_ascii_lowercase(),
            Self::Print => (unicode_table::SPACE..=unicode_table::TILDE).contains(&b),
            Self::Punct => {
                (unicode_table::EXCLAM..=0x2f).contains(&b)
                    || (0x3a..=unicode_table::AT).contains(&b)
                    || (0x5b..=unicode_table::GRAVE).contains(&b)
                    || (0x7b..=unicode_table::TILDE).contains(&b)
            }
            Self::Space => unicode_table::SPACES.contains(&b),
            Self::Upper => b.is_ascii_uppercase(),
            Self::Xdigit => b.is_ascii_hexdigit(),
        }
    }

    /// The class's characters in the order `get_next` yields them: `for (i = 0;
    /// i < N_CHARS; i++) if (is_char_class_member (…))` (tr.c:1069-1071, tr.c:1262-1265).
    /// That is ascending byte order, which is what pairs `[:lower:]` with `[:upper:]`
    /// letter for letter.
    fn members(self) -> impl Iterator<Item = u8> {
        (0u32..=255)
            .filter(move |&i| self.is_member(i as u8))
            .map(|i| i as u8)
    }

    /// `len` for a class element in `get_spec_stats` (tr.c:1261-1273).
    fn len(self) -> Count {
        self.members().count() as Count
    }

    /// The `p`th character of the class, as `get_next`'s `s->state` walk picks it
    /// (tr.c:1067-1074).
    fn nth(self, p: Count) -> u8 {
        self.members()
            .nth(usize::try_from(p).unwrap_or(usize::MAX))
            .unwrap_or(0)
    }

    /// tr.c:1052-1065: only `[:upper:]` and `[:lower:]` are a case class.
    fn ul(self) -> UlClass {
        match self {
            Self::Lower => UlClass::Lower,
            Self::Upper => UlClass::Upper,
            _ => UlClass::None,
        }
    }

    /// A `[:name:]` name, as upstream's `parse_class` maps it.
    fn named(name: &[u8]) -> Option<Class> {
        Some(match name {
            b"alnum" => Class::Alnum,
            b"alpha" => Class::Alpha,
            b"blank" => Class::Blank,
            b"cntrl" => Class::Control,
            b"digit" => Class::Digit,
            b"graph" => Class::Graph,
            b"lower" => Class::Lower,
            b"print" => Class::Print,
            b"punct" => Class::Punct,
            b"space" => Class::Space,
            b"upper" => Class::Upper,
            b"xdigit" => Class::Xdigit,
            _ => return None,
        })
    }

    /// `n_upper` and `n_lower` in the reference's locale (tr.c:1170-1183 counts them with
    /// `isupper`/`islower`); `validate_case_classes` subtracts one less than these when it
    /// discounts a case conversion (tr.c:1208-1209).
    const UPPER_LEN: Count = 26;
    const LOWER_LEN: Count = 26;
}

/// One item of a set, as written.
// upstream: src/uu/tr/src/operation.rs (`enum Sequence`), adapted: a repeat count is a
// `Count` (`u64`), which is what the reference reads it into (`xstrtoumax`, tr.c:799) and
// what bounds it by `REPEAT_COUNT_MAXIMUM` (tr.c:802). `CharStar` is the reference's
// `[c*]`/`[c*0]` — a repeat with `repeat_count == 0`, which `get_spec_stats` calls an
// "indefinite repeat" (tr.c:1286-1292) and `get_next` skips (tr.c:1102-1107) until
// `get_s2_spec_stats` gives it a count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sequence {
    Char(u8),
    CharRange(u8, u8),
    CharStar(u8),
    CharRepeat(u8, Count),
    Class(Class),
    /// `[=c=]`: tr.c's `RE_EQUIV_CLASS` (tr.c:1089-1099). In the reference's locale an
    /// equivalence class is its own character alone (`is_equiv_class_member` is `==`,
    /// tr.c:355-359), so it *behaves* as `Char` — but it is a separate kind, because
    /// `validate` rejects any equivalence class in SET2 when translating (tr.c:1455-1458).
    EquivClass(u8),
}

impl Sequence {
    /// How many characters this construct contributes: `get_spec_stats`'s `len`
    /// (tr.c:1246-1293). A `[c*]` that was never padded contributes none, exactly as
    /// `get_next` skips it.
    fn len(&self) -> Count {
        match *self {
            Self::Char(_) | Self::EquivClass(_) => 1,
            Self::CharRange(l, r) => Count::from(r) - Count::from(l) + 1,
            Self::CharStar(_) => 0,
            Self::CharRepeat(_, n) => n,
            Self::Class(class) => class.len(),
        }
    }

    /// The character at position `p` of this construct — one step of `get_next`'s walk over
    /// `normal_char`, `range.first_char..=last_char`, the class members in ascending order,
    /// or `repeated_char` (tr.c:1030-1122).
    fn value_at(&self, p: Count) -> u8 {
        match *self {
            Self::Char(c) | Self::CharStar(c) | Self::CharRepeat(c, _) | Self::EquivClass(c) => c,
            Self::CharRange(l, _) => (Count::from(l) + p) as u8,
            Self::Class(class) => class.nth(p),
        }
    }

    /// The `class` `get_next` reports for a value from this construct (tr.c:1052-1065).
    fn ul_class(&self) -> UlClass {
        match *self {
            Self::Class(class) => class.ul(),
            _ => UlClass::None,
        }
    }

    /// Whether every position of this construct is the same character — a `normal_char` or a
    /// `repeated_char` (tr.c:1032-1036, tr.c:1100-1122). Only such a run may be walked in
    /// one step.
    fn is_constant(&self) -> bool {
        matches!(
            *self,
            Self::Char(_) | Self::CharStar(_) | Self::CharRepeat(..) | Self::EquivClass(_)
        )
    }

    /// `char_to_repeat` for `string2_extend` (tr.c:1374-1397): the character a construct
    /// ends with, which is what SET2 is padded with.
    fn last_value(&self) -> u8 {
        match *self {
            Self::CharRange(_, r) => r,
            other => other.value_at(0),
        }
    }
}

/// A set as written, with a problem in it.
// upstream: src/uu/tr/src/operation.rs (`enum BadSequence` + its `Display`), adapted: the
// payloads carry the operand's raw bytes rather than `String`s (arguments are bytes, 04 §8),
// and `message()` gives GNU coreutils 9.4's wording, measured with `cargo xtask gnu-run tr`.
// Three of them differ from upstream's own text: the `[:upper:]`/`[:lower:]` misalignment,
// the two line breaks GNU puts in the long messages, and the quoting of a class name or
// repeat count (GNU quotes with ‘…’, upstream with ASCII quotes). See `UPSTREAM.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadSequence {
    MissingCharClassName,
    InvalidCharClass(Vec<u8>),
    MissingEquivalentClassChar,
    MultipleCharRepeatInSet2,
    CharRepeatInSet1,
    InvalidRepeatCount(Vec<u8>),
    EmptySet2WhenNotTruncatingSet1,
    ClassExceptLowerUpperInSet2,
    ClassInSet2NotMatchedBySet1,
    Set1LongerSet2EndsInClass,
    ComplementMoreThanOneUniqueInSet2,
    BackwardsRange { end: u32, start: u32 },
    MultipleCharInEquivalence(Vec<u8>),
    EquivClassInSet2WhenTranslating,
    CharStarOnlyWhenTranslating,
    SetTooLong,
}

impl BadSequence {
    /// The text after `tr: `. GNU reports these with `error (EXIT_FAILURE, 0, …)`: exit 1
    /// and no "Try 'tr --help'" line, unlike the operand-count errors in `args::parse`.
    pub fn message(&self) -> String {
        match self {
            Self::MissingCharClassName => "missing character class name '[::]'".into(),
            Self::InvalidCharClass(name) => {
                // tr.c:900-903: `make_printable_str (opnd_str, opnd_str_len)` of the
                // unquoted operand, then `quote (tmp)`.
                format!(
                    "invalid character class {}",
                    quote_printable(&printable_str(name))
                )
            }
            Self::MissingEquivalentClassChar => "missing equivalence class character '[==]'".into(),
            Self::MultipleCharRepeatInSet2 => {
                "only one [c*] repeat construct may appear in string2".into()
            }
            Self::CharRepeatInSet1 => "the [c*] repeat construct may not appear in string1".into(),
            Self::InvalidRepeatCount(count) => format!(
                // tr.c:805-810: `make_printable_str (digit_str, digit_str_len)` then
                // `quote (tmp)`. A count text never holds an escape (the search for `]`
                // stops at one — tr.c:781), so its bytes are already the unquoted ones.
                "invalid repeat count {} in [c*n] construct",
                quote_printable(&printable_str(count))
            ),
            Self::EmptySet2WhenNotTruncatingSet1 => {
                "when not truncating set1, string2 must be non-empty".into()
            }
            Self::ClassExceptLowerUpperInSet2 => {
                "when translating, the only character classes that may appear in\n\
                 string2 are 'upper' and 'lower'"
                    .into()
            }
            // tr.c:1455-1458, checked for string2 before any other string2 rule.
            Self::EquivClassInSet2WhenTranslating => {
                "[=c=] expressions may not appear in string2 when translating".into()
            }
            // tr.c:1492-1495, the only rule of the not-translating branch.
            Self::CharStarOnlyWhenTranslating => {
                "the [c*] construct may appear in string2 only when translating".into()
            }
            // tr.c:1302-1304: a set whose expansion is longer than `REPEAT_COUNT_MAXIMUM`.
            Self::SetTooLong => "too many characters in set".into(),
            // GNU's words. Upstream says "when translating, every 'upper'/'lower' in set2
            // must be matched by a 'upper'/'lower' in the same position in set1".
            Self::ClassInSet2NotMatchedBySet1 => {
                "misaligned [:upper:] and/or [:lower:] construct".into()
            }
            Self::Set1LongerSet2EndsInClass => {
                "when translating with string1 longer than string2,\n\
                 the latter string must not end with a character class"
                    .into()
            }
            Self::ComplementMoreThanOneUniqueInSet2 => {
                "when translating with complemented character classes,\n\
                 string2 must map all characters in the domain to one"
                    .into()
            }
            Self::BackwardsRange { start, end } => format!(
                "range-endpoints of '{}-{}' are in reverse collating sequence order",
                range_endpoint(*start),
                range_endpoint(*end)
            ),
            Self::MultipleCharInEquivalence(chars) => format!(
                // tr.c:918-922: `make_printable_str (opnd_str, opnd_str_len)`, and this one
                // message is printed **without** `quote`.
                "{}: equivalence class operand must be a single character",
                printable_str(chars)
            ),
        }
    }
}

// upstream: src/uu/tr/src/operation.rs (`range_endpoint_to_string`), corrected to the
// reference's `make_printable_char` (tr.c:558-572): a printable endpoint is the character
// itself with **no escaping at all** — `tr '\\-[a]' x` says `range-endpoints of '\-[',`
// and `tr "a-\'" x` says `'a-''` (both measured) — where upstream runs it through
// `escape_default`, which doubles the backslash and escapes the quote. A non-printable one
// is an octal escape, `\NNN` (tr.c:569).
fn range_endpoint(ut: u32) -> String {
    match char::from_u32(ut) {
        Some(ch @ '\x20'..='\x7E') => ch.to_string(),
        _ => format!("\\{ut:03o}"),
    }
}

/// `make_printable_str` (tr.c:582-635) — the one helper every message that quotes part of
/// an operand uses: `invalid character class %s` (tr.c:900-903) and `invalid repeat count
/// %s in [c*n] construct` (tr.c:805-810) put its result through `quote`, and
/// `%s: equivalence class operand must be a single character` (tr.c:918-922) does not. Its
/// table, quoted from tr.c:597-629:
///
/// ```c
///         case '\\': tmp = "\\"; break;
///         case '\a': tmp = "\\a"; break;
///         case '\b': tmp = "\\b"; break;
///         case '\f': tmp = "\\f"; break;
///         case '\n': tmp = "\\n"; break;
///         case '\r': tmp = "\\r"; break;
///         case '\t': tmp = "\\t"; break;
///         case '\v': tmp = "\\v"; break;
///         default:
///           if (isprint (c))
///             { buf[0] = c; buf[1] = '\0'; }
///           else
///             sprintf (buf, "\\%03o", c);
///           tmp = buf;
/// ```
///
/// The bytes handed to it are the **unquoted** operand's: `parse_str` is
/// `unquote (s, &es) && build_spec_list (&es, spec_list)` (tr.c:1346-1349), so
/// `tr '[:\101[:space:]' x` names the class `A[:space` and not `\101[:space` (measured).
/// This is a different function from `make_printable_char` (tr.c:558-572), which renders a
/// single character for the range message; see [`range_endpoint`].
fn printable_str(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    for &byte in b {
        match byte {
            7 => out.push_str("\\a"),
            8 => out.push_str("\\b"),
            9 => out.push_str("\\t"),
            10 => out.push_str("\\n"),
            11 => out.push_str("\\v"),
            12 => out.push_str("\\f"),
            13 => out.push_str("\\r"),
            b'\\' => out.push('\\'), // in C this is `tmp = "\\"` — one backslash, not two
            0x20..=0x7e => out.push(byte as char),
            _ => out.push_str(&format!("\\{byte:03o}")),
        }
    }
    out
}

/// `quote (make_printable_str (…))`: the printable text as GNU's `quote()` shows it, ‘…’ in
/// the pinned locale. The text is printable ASCII by construction, so nothing is escaped
/// again — `tr '[:a\nb\\c:]' x` says `‘a\nb\c’`, with the backslashes the reference's own
/// rendering put there.
fn quote_printable(s: &str) -> String {
    quote_name(OsStr::new(s), QuoteStyle::Locale)
}

/// The bytes of a piece of an operand as `unquote` would have produced them (tr.c:1349), for
/// the messages that quote them. A construct's payload never contains an unterminated escape
/// — `parse_char` took the bytes it needed — so a trailing `\` can only come from `\\`,
/// which decodes to one backslash, as in the reference's `es`.
fn unquoted(bytes: &[u8]) -> Vec<u8> {
    EscapeDecoder::tr().decode(bytes).bytes
}

/// `enum { N_CHARS = UCHAR_MAX + 1 }` (tr.c:38): every byte, and every index `tr` works in.
pub const N_CHARS: usize = 256;

/// A set's statistics: the members of tr.c's `struct Spec_list` (tr.c:131-160) that
/// `validate` reads, filled by [`spec_stats`] and then changed by the two side effects the
/// reference gives them — `get_s2_spec_stats` (tr.c:1319-1329) pads a `[c*]`, and
/// `validate_case_classes` (tr.c:1207-1209) discounts a case conversion.
#[derive(Debug, Clone)]
struct Stats {
    /// `s->length`: the length of the set's expansion.
    length: Count,
    /// `s->n_indefinite_repeats`: how many `[c*]`/`[c*0]` constructs the set holds.
    n_indefinite_repeats: usize,
    /// `s->indefinite_repeat_element`: the **last** such construct — tr.c:1289 overwrites
    /// the pointer for every one it finds.
    indefinite: Option<usize>,
    /// `s->has_equiv_class` (tr.c:1275-1280).
    has_equiv_class: bool,
    /// `s->has_restricted_char_class`: a class other than upper/lower (tr.c:1267-1272).
    has_restricted_char_class: bool,
    /// `s->has_char_class` (tr.c:1261-1263).
    has_char_class: bool,
}

/// `get_spec_stats` (tr.c:1236-1309). The length is checked as it is built, at
/// tr.c:1300-1305:
///
/// ```c
///       new_length = length + len;
///       if (! (length <= new_length && new_length <= REPEAT_COUNT_MAXIMUM))
///         error (EXIT_FAILURE, 0, _("too many characters in set"));
/// ```
///
/// A `Count` is unsigned, so `checked_add` *is* the `length <= new_length` test and the
/// other half is the `REPEAT_COUNT_MAXIMUM` bound: a set may describe at most
/// 2⁶⁴−2 characters, whichever constructs they come from.
fn spec_stats(items: &[Sequence]) -> Result<Stats, BadSequence> {
    let mut st = Stats {
        length: 0,
        n_indefinite_repeats: 0,
        indefinite: None,
        has_equiv_class: false,
        has_restricted_char_class: false,
        has_char_class: false,
    };
    for (i, p) in items.iter().enumerate() {
        let len = match *p {
            Sequence::Char(_) => 1,
            Sequence::CharRange(_, _) => p.len(),
            Sequence::Class(class) => {
                st.has_char_class = true;
                // tr.c:1267-1272: upper and lower are the two classes that may stay.
                if class.ul() == UlClass::None {
                    st.has_restricted_char_class = true;
                }
                class.len()
            }
            // tr.c:1275-1280: an equivalence class is its own kind of construct, whatever
            // it expands to. (In the reference's locale an equivalence class is a single
            // character: `is_equiv_class_member` is `equiv_class == c`, tr.c:355-359.)
            Sequence::EquivClass(_) => {
                st.has_equiv_class = true;
                1
            }
            // tr.c:1285-1292: `repeat_count == 0` is not a length, it is an indefinite
            // repeat — `[c*]`, or `[c*0]`, which the reference reads the same way.
            Sequence::CharStar(_) | Sequence::CharRepeat(_, 0) => {
                st.indefinite = Some(i);
                st.n_indefinite_repeats += 1;
                0
            }
            Sequence::CharRepeat(_, n) => n,
        };
        match st.length.checked_add(len) {
            Some(new_length) if new_length <= REPEAT_COUNT_MAXIMUM => st.length = new_length,
            _ => return Err(BadSequence::SetTooLong),
        };
    }
    Ok(st)
}

/// `get_s1_spec_stats` (tr.c:1311-1317): with `-c` the set's length is the cardinality of
/// the *complement*, not of the set — how many characters `set_initialize` would leave in
/// its table.
fn s1_stats(items: &[Sequence], complement: bool) -> Result<Stats, BadSequence> {
    let mut st = spec_stats(items)?;
    if complement {
        st.length = card_of_complement(items);
    }
    Ok(st)
}

/// `get_s2_spec_stats` (tr.c:1319-1329): the single `[c*]` of SET2 becomes `[c*n]` with
/// just enough repetitions to make the two lengths equal — and only if there is exactly one
/// and SET1 is at least as long.
fn s2_stats(items: &mut [Sequence], st: &mut Stats, len_s1: Count) {
    if st.n_indefinite_repeats == 1 && len_s1 >= st.length {
        // tr.c:1322-1325: `s2->indefinite_repeat_element->u.repeated_char.repeat_count =
        // len_s1 - s2->length; s2->length = len_s1;`
        if let Some(i) = st.indefinite
            && let Sequence::CharStar(c) | Sequence::CharRepeat(c, 0) = items[i]
        {
            items[i] = Sequence::CharRepeat(c, len_s1 - st.length);
        }
        st.length = len_s1;
    }
}

/// `set_initialize` (tr.c:1663-1676): the set as a 256-entry membership table. Walking it
/// construct by construct instead of character by character is the same table — a construct
/// contributes its own characters whatever their count — and is what keeps `[a*9e18]` from
/// costing 9 EB.
pub fn membership(items: &[Sequence]) -> [bool; N_CHARS] {
    let mut in_set = [false; N_CHARS];
    for p in items {
        // A construct with no characters in it — an unpadded `[c*]`, or `[c*0]` — is not in
        // the table: `get_next` returns the *next* construct's character for it
        // (tr.c:1102-1107), so `set_initialize` never sees it. `tr -s '' '[x*]'` squeezes
        // nothing at all, because that is how SET2's star is left (tr.c:1323-1325).
        if p.len() == 0 {
            continue;
        }
        match *p {
            Sequence::Char(c)
            | Sequence::CharStar(c)
            | Sequence::CharRepeat(c, _)
            | Sequence::EquivClass(c) => in_set[usize::from(c)] = true,
            Sequence::CharRange(l, r) => {
                for b in l..=r {
                    in_set[usize::from(b)] = true;
                }
            }
            Sequence::Class(class) => {
                for b in class.members() {
                    in_set[usize::from(b)] = true;
                }
            }
        }
    }
    in_set
}

/// `card_of_complement` (tr.c:1137-1148): `N_CHARS` minus the number of *distinct*
/// characters in the set — the reference counts them with a `bool[N_CHARS]` of its own,
/// which is what makes `tr -c 'a[:lower:]' x` one error about 230 characters and not 256.
fn card_of_complement(items: &[Sequence]) -> Count {
    let in_set = membership(items);
    (N_CHARS - in_set.iter().filter(|on| **on).count()) as Count
}

/// A position in a set's construct list: `Spec_list`'s `tail`/`state` pair (tr.c:141-147)
/// and the two operations `validate` and the table build perform on it — `get_next`
/// (tr.c:1011-1128), which yields one character of the expansion, and `skip_construct`
/// (tr.c:990-993), "advance past the current construct".
#[derive(Debug, Clone)]
pub struct Cursor<'a> {
    items: &'a [Sequence],
    /// `tail`: the construct being walked. `items.len()` is `tail == nullptr` — the end.
    idx: usize,
    /// `state`, in [`Sequence::value_at`] terms: which character of that construct comes
    /// next. `pos == 0` is `NEW_ELEMENT` (tr.c:1211-1212).
    pos: Count,
}

impl<'a> Cursor<'a> {
    pub fn new(items: &'a [Sequence]) -> Self {
        let mut c = Cursor {
            items,
            idx: 0,
            pos: 0,
        };
        c.settle();
        c
    }

    /// `get_next` returns the value of the *next* construct for a `repeat_count == 0`
    /// (tr.c:1102-1107): an unpadded `[c*]` yields nothing at all.
    fn settle(&mut self) {
        while self.idx < self.items.len() && self.items[self.idx].len() == 0 {
            self.idx += 1;
            self.pos = 0;
        }
    }

    pub fn current(&self) -> Option<&Sequence> {
        self.items.get(self.idx)
    }

    /// The character at this position, without moving: `get_next`'s `return_val`.
    pub fn peek(&self) -> Option<u8> {
        self.current().map(|p| p.value_at(self.pos))
    }

    /// The `class` `get_next` reports for that character (tr.c:1052-1065): set only for
    /// `[:upper:]` and `[:lower:]`, and `UL_NONE` at the end of a set.
    pub fn peek_class(&self) -> UlClass {
        self.current().map_or(UlClass::None, |p| p.ul_class())
    }

    /// `s->state == NEW_ELEMENT` (tr.c:1211-1212): the next character is the first of a
    /// construct.
    pub fn at_construct_start(&self) -> bool {
        self.pos == 0
    }

    /// How many characters are left in the current construct.
    fn remaining(&self) -> Count {
        self.current().map_or(0, |p| p.len() - self.pos)
    }

    /// `get_next`: one character, then advance.
    pub fn next(&mut self) -> Option<(u8, UlClass)> {
        let (v, class) = (self.peek()?, self.peek_class());
        self.advance(1);
        Some((v, class))
    }

    pub fn advance(&mut self, k: Count) {
        self.pos += k;
        if let Some(p) = self.current()
            && self.pos >= p.len()
        {
            self.idx += 1;
            self.pos = 0;
            self.settle();
        }
    }

    /// `skip_construct` (tr.c:990-993).
    pub fn skip_construct(&mut self) {
        self.idx += 1;
        self.pos = 0;
        self.settle();
    }

    /// The rest of the current construct when it is one character throughout — a
    /// `normal_char` or a `repeated_char` (tr.c:1032-1036, tr.c:1100-1122). Pairing such a
    /// run once and jumping past it gives the same table as pairing every character of it,
    /// which is what keeps a `[c*n]` with an astronomical count to one step.
    pub fn constant_run(&self) -> Option<(u8, Count)> {
        let p = self.current()?;
        p.is_constant()
            .then(|| (p.value_at(self.pos), self.remaining()))
    }
}

/// `validate_case_classes` (tr.c:1162-1220), ported as it is: walk both sets with
/// `get_next`, fail when SET2 starts a case class at a position where SET1 does not start
/// one (tr.c:1196-1200), and discount each case conversion from the two lengths
/// (tr.c:1207-1209) — the lengths the rest of `validate` then compares. It returns at once
/// for `-c` or when SET2 has no character class (tr.c:1174), and it stops when **either**
/// set runs out (tr.c:1188).
fn case_classes_match(
    set1: &[Sequence],
    st1: &mut Stats,
    set2: &[Sequence],
    st2: &mut Stats,
    complement: bool,
) -> Result<(), BadSequence> {
    if complement || !st2.has_char_class {
        return Ok(());
    }
    let (mut c1, mut c2) = (Cursor::new(set1), Cursor::new(set2));
    // tr.c:1164-1171: `c1`/`c2` start at 0, not at -1, so the body runs at least once, and
    // both "next element is new" flags start true.
    let (mut s1_new, mut s2_new) = (true, true);
    loop {
        let r1 = c1.next();
        let r2 = c2.next();
        let class_s1 = r1.map_or(UlClass::None, |(_, c)| c);
        let class_s2 = r2.map_or(UlClass::None, |(_, c)| c);
        // tr.c:1196-1200: "If c2 transitions to a new case class, then c1 must also
        // transition at the same time."
        if s2_new && class_s2 != UlClass::None && !(s1_new && class_s1 != UlClass::None) {
            return Err(BadSequence::ClassInSet2NotMatchedBySet1);
        }
        // tr.c:1202-1210. The discount is `n_upper`/`n_lower` minus one, counted with
        // `isupper`/`islower` in the reference's locale (tr.c:1176-1183) — 26 each in
        // C.UTF-8, which is what the class tables above are.
        if class_s2 != UlClass::None {
            c1.skip_construct();
            c2.skip_construct();
            let d1 = if class_s1 == UlClass::Upper {
                Class::UPPER_LEN
            } else {
                Class::LOWER_LEN
            };
            let d2 = if class_s2 == UlClass::Upper {
                Class::UPPER_LEN
            } else {
                Class::LOWER_LEN
            };
            // tr.c:1216 `affirm (old_s1_len >= s1->length && …)`: the discount is always
            // paid for by the class this very step came from, so it cannot underflow.
            st1.length = st1.length.saturating_sub(d1 - 1);
            st2.length = st2.length.saturating_sub(d2 - 1);
        }
        // tr.c:1188 `while (c1 != -1 && c2 != -1)`: the step that runs either set out is
        // still carried out, and then the walk ends.
        if r1.is_none() || r2.is_none() {
            break;
        }
        s1_new = c1.at_construct_start();
        s2_new = c2.at_construct_start();
    }
    Ok(())
}

/// `string2_extend` (tr.c:1364-1408): SET2 is extended by repeating the character its
/// **last** construct ends with — `p = s2->tail` is the last element, as `build_spec_list`
/// left it (tr.c:1372-1397). A character class cannot be extended, which is the error at
/// tr.c:1381-1386.
fn extend_set2(
    set2: &mut Vec<Sequence>,
    st2: &mut Stats,
    len_s1: Count,
) -> Result<(), BadSequence> {
    let Some(last) = set2.last().copied() else {
        // tr.c:1371 `affirm (s2->length > 0)`: an empty SET2 is reported before this runs.
        return Ok(());
    };
    if matches!(last, Sequence::Class(_)) {
        return Err(BadSequence::Set1LongerSet2EndsInClass);
    }
    // tr.c:1404-1405.
    set2.push(Sequence::CharRepeat(last.last_value(), len_s1 - st2.length));
    st2.length = len_s1;
    Ok(())
}

/// `homogeneous_spec_list` (tr.c:1413-1427): "a non-empty list in which exactly one
/// character (but potentially, many instances of it) appears. E.g., [X*] or xxxxxxxx."
fn homogeneous(set: &[Sequence]) -> bool {
    let mut c = Cursor::new(set);
    let mut one: Option<u8> = None;
    loop {
        if let Some((v, run)) = c.constant_run() {
            if one.is_some_and(|b| b != v) {
                return false;
            }
            one = Some(v);
            c.advance(run);
        } else if let Some((v, _)) = c.next() {
            if one.is_some_and(|b| b != v) {
                return false;
            }
            one = Some(v);
        } else {
            break;
        }
    }
    one.is_some()
}

/// The two sets as `validate` leaves them: the constructs of SET1 and SET2 with its two
/// side effects applied (a `[c*]` in SET2 given its padding count, SET2 extended to SET1's
/// length), plus what the data path needs to know. GNU keeps nothing else: `set_initialize`
/// and the table are built from these lists alone.
#[derive(Debug, Clone)]
pub struct Sets {
    pub set1: Vec<Sequence>,
    pub set2: Vec<Sequence>,
    /// Whether a second SET was given — GNU's `non_option_args == 2`, which decides both the
    /// second half of `validate` (tr.c:1445) and which set a squeeze reads (tr.c:1786-1808).
    pub has_set2: bool,
    pub complement: bool,
}

/// Reject the pairs that are not valid with these flags, in the reference's order:
/// `validate` (tr.c:1438-1498), line by line.
///
/// It takes the two construct lists, not the operands: `main` runs
/// `parse_str (argv[optind], s1)` and then `parse_str (argv[optind + 1], s2)` — each one
/// `unquote (s, &es) && build_spec_list (&es, spec_list)`, stopping at the first error
/// (tr.c:1346-1349, called at tr.c:1764-1776) — and only then calls `validate`. So a parse
/// error of either set is reported before any rule here, whichever set it is in:
/// `tr '[x*]' '[:foo:]'` says `invalid character class ‘foo’` and not that SET1 holds a
/// `[c*]` construct (measured). [`parse_set`] is that `build_spec_list`;
/// [`set_warnings`] are `unquote`'s, printed as it goes and only for an operand that is
/// reached.
///
// upstream: src/uu/tr/src/operation.rs (`Sequence::solve_set_characters`) is not followed
// here: it re-derives these rules from two materialized `Vec<u8>`, which changes eleven of
// them (UPSTREAM.md, "Deviation from upstream: which rule runs"). Every rule below cites
// the 9.4 line it comes from.
pub fn validate(
    set1: Vec<Sequence>,
    set2: Option<Vec<Sequence>>,
    complement: bool,
    truncate_set1: bool,
    translating: bool,
) -> Result<Sets, BadSequence> {
    let mut st1 = s1_stats(&set1, complement)?;
    // tr.c:1441-1443.
    if st1.n_indefinite_repeats > 0 {
        return Err(BadSequence::CharRepeatInSet1);
    }

    let Some(mut set2) = set2 else {
        // tr.c:1445 `if (s2)`: with one SET there is no second set to check at all.
        return Ok(Sets {
            set1,
            set2: Vec::new(),
            has_set2: false,
            complement,
        });
    };
    // tr.c:1447 (`get_s2_spec_stats`: its overflow check runs before any of the rules below).
    let mut st2 = spec_stats(&set2)?;
    s2_stats(&mut set2, &mut st2, st1.length);
    // tr.c:1449-1451.
    if st2.n_indefinite_repeats > 1 {
        return Err(BadSequence::MultipleCharRepeatInSet2);
    }

    if translating {
        // tr.c:1455-1458, before every other string2 rule: an equivalence class is not
        // translated. (It is allowed in SET2 when not translating — `-ds`, where SET2 is
        // only a squeeze set.)
        if st2.has_equiv_class {
            return Err(BadSequence::EquivClassInSet2WhenTranslating);
        }
        // tr.c:1460-1464.
        if st2.has_restricted_char_class {
            return Err(BadSequence::ClassExceptLowerUpperInSet2);
        }
        // tr.c:1466.
        case_classes_match(&set1, &mut st1, &set2, &mut st2, complement)?;
        // tr.c:1468-1481: `-t` skips this whole block, which is also how it truncates.
        if st1.length > st2.length && !truncate_set1 {
            if st2.length == 0 {
                return Err(BadSequence::EmptySet2WhenNotTruncatingSet1);
            }
            extend_set2(&mut set2, &mut st2, st1.length)?;
        }
        // tr.c:1483-1487.
        if complement && st1.has_char_class && !(st2.length == st1.length && homogeneous(&set2)) {
            return Err(BadSequence::ComplementMoreThanOneUniqueInSet2);
        }
    } else if st2.n_indefinite_repeats > 0 {
        // tr.c:1489-1496: the whole of the not-translating branch. There is no padding to
        // work out when there is no translation, so a `[c*]` in SET2 is simply refused.
        return Err(BadSequence::CharStarOnlyWhenTranslating);
    }

    Ok(Sets {
        set1,
        set2,
        has_set2: true,
        complement,
    })
}

/// Pair one class with another, character by character in the order `get_next` yields them:
/// tr.c:1850-1860 writes the whole class at once with `toupper`/`tolower`, which in
/// C.UTF-8 is exactly this zip over the two ASCII tables.
fn map_case(xlate: &mut [u8; N_CHARS], from: Class, to: Class) {
    for (f, t) in from.members().zip(to.members()) {
        xlate[usize::from(f)] = t;
    }
}

/// How many consecutive steps pair the same two characters: the rest of the current
/// construct on both sides, when each of them yields one character throughout.
fn same_pair_run(set1: &Cursor<'_>, set2: &Cursor<'_>) -> Count {
    match (set1.constant_run(), set2.constant_run()) {
        (Some((_, r1)), Some((_, r2))) => r1.min(r2),
        _ => 1,
    }
}

/// The translation table `tr` finally maps with: tr.c:1811-1877. `validate` has rejected
/// everything this walk cannot handle, so the two `affirm`s it contains (tr.c:1824,
/// tr.c:1877) are assertions, not errors.
pub fn translation_table(s: &Sets) -> [u8; N_CHARS] {
    // tr.c:1817-1818 and tr.c:1841-1842: `for (int i = 0; i < N_CHARS; i++) xlate[i] = i;`
    let mut xlate: [u8; N_CHARS] = std::array::from_fn(|i| i as u8);

    if s.complement {
        // tr.c:1811-1835: SET1 is *not* complemented here; every character that is not in
        // it, in ascending order, takes the next character of SET2.
        let in_s1 = membership(&s.set1);
        let mut c2 = Cursor::new(&s.set2);
        for i in 0..N_CHARS {
            if !in_s1[i] {
                // tr.c:1820-1832: "This will happen when tr is invoked like e.g.
                // tr -cs A-Za-z0-9 '\012'." — SET2 runs out and the rest of the domain is
                // left alone.
                let Some((ch, _)) = c2.next() else { break };
                xlate[i] = ch;
            }
        }
        return xlate;
    }

    // tr.c:1836-1877: walk the two sets together.
    let (mut c1, mut c2) = (Cursor::new(&s.set1), Cursor::new(&s.set2));
    loop {
        let class_s1 = c1.peek_class();
        let class_s2 = c2.peek_class();
        // The two case conversions write the whole class at once (tr.c:1850-1860).
        let paired = match (class_s1, class_s2) {
            (UlClass::Lower, UlClass::Upper) => {
                map_case(&mut xlate, Class::Lower, Class::Upper);
                None
            }
            (UlClass::Upper, UlClass::Lower) => {
                map_case(&mut xlate, Class::Upper, Class::Lower);
                None
            }
            _ => {
                // tr.c:1863-1867: `if (c1 == -1 || c2 == -1) break; xlate[c1] = c2;`
                let (Some(from), Some(to)) = (c1.peek(), c2.peek()) else {
                    break;
                };
                xlate[usize::from(from)] = to;
                Some(same_pair_run(&c1, &c2))
            }
        };
        // tr.c:1870-1875: "When case-converting, skip the elements as an optimization."
        // A case pair therefore maps only the class's *first* character when it is not an
        // upper/lower pair (`tr '[:lower:]' '[:lower:]'` maps `a` and leaves b…z to
        // whatever an earlier element gave them) — POSIX calls that undefined and the
        // reference allows it (tr.c:1155-1160, tr.c:1174-1176).
        if class_s2 != UlClass::None {
            c1.skip_construct();
            c2.skip_construct();
        } else if let Some(run) = paired {
            c1.advance(run);
            c2.advance(run);
        }
    }
    xlate
}

/// Parse one set operand into its items — `build_spec_list` (tr.c:849-993).
///
// upstream: src/uu/tr/src/operation.rs (`Sequence::parse_set` and its `parse_*`
// combinators), rewritten without `nom`: the same alternatives, tried in the same order,
// with the same acceptance rules. Upstream keeps the first bad sequence and carries on
// parsing so that the tail still emits its escape warnings; the warnings come from a
// separate pass over the operand here ([`set_warnings`], which is what GNU's `expand()`
// effectively does), so the first construct error can be returned straight away.
//
// `parse_str` is `unquote (s, &es) && build_spec_list (&es, spec_list)` (tr.c:1346-1349)
// and `main` calls it for SET1, then for SET2, and only then `validate` (tr.c:1764-1776):
// one operand is unquoted and built completely before the next is touched, stopping at the
// first error. `run` keeps that order.
pub fn parse_set(input: &[u8]) -> Result<Vec<Sequence>, BadSequence> {
    let dec = EscapeDecoder::tr();
    let mut items = Vec::new();
    let mut rest = input;
    while !rest.is_empty() {
        // 1. `a-z`
        if let Some(((a, n1), (b, n2))) = parse_char_range(&dec, rest) {
            let (start, end) = (u32::from(a), u32::from(b));
            if start > end {
                return Err(BadSequence::BackwardsRange { end, start });
            }
            items.push(Sequence::CharRange(a, b));
            rest = &rest[n1 + 1 + n2..];
            continue;
        }
        // 2. `[c*]`
        if let Some((c, n)) = parse_char_star(&dec, rest) {
            items.push(Sequence::CharStar(c));
            rest = &rest[n..];
            continue;
        }
        // 3. `[c*n]`
        if let Some(r) = parse_char_repeat(&dec, rest) {
            let (seq, n) = r?;
            items.push(seq);
            rest = &rest[n..];
            continue;
        }
        // 4. `[:name:]`
        if let Some(r) = parse_class(rest) {
            let (class, n) = r?;
            items.push(Sequence::Class(class));
            rest = &rest[n..];
            continue;
        }
        // 5. `[=c=]`
        if let Some(r) = parse_char_equal(&dec, rest) {
            let (seq, n) = r?;
            items.push(seq);
            rest = &rest[n..];
            continue;
        }
        // NOTE: this must be the last one — one character, escape or literal.
        let Some((b, n)) = parse_char(&dec, rest) else {
            break;
        };
        items.push(Sequence::Char(b));
        rest = &rest[n..];
    }
    Ok(items)
}

/// One character: an escape or a literal byte (upstream's `parse_backslash_or_char`).
fn parse_char(dec: &EscapeDecoder, input: &[u8]) -> Option<(u8, usize)> {
    let unit = dec.next_unit(input).ok()?;
    match unit.piece {
        gnu::Piece::Literal(b) | gnu::Piece::Escaped(b) => Some((b, unit.len)),
        // `tr`'s dialect decodes every escape to bytes, so these two cannot appear; they
        // are named so no piece of an operand is ever dropped silently.
        gnu::Piece::Char(c) => c
            .encode_utf8(&mut [0u8; 4])
            .as_bytes()
            .first()
            .copied()
            .map(|b| (b, unit.len)),
        gnu::Piece::Verbatim(v) => v.first().copied().map(|b| (b, unit.len)),
        gnu::Piece::Stop => None,
    }
}

/// `a-z`: a character, an unescaped `-`, a character (upstream's `parse_char_range`; an
/// escaped `-` decodes to a character and is not a separator, so `a\-z` is the three
/// characters `a`, `-`, `z` — as the reference has it, and as upstream's `take`-based rule
/// gives it).
fn parse_char_range(dec: &EscapeDecoder, input: &[u8]) -> Option<((u8, usize), (u8, usize))> {
    let (a, n1) = parse_char(dec, input)?;
    if input.get(n1) != Some(&b'-') {
        return None;
    }
    let (b, n2) = parse_char(dec, &input[n1 + 1..])?;
    Some(((a, n1), (b, n2)))
}

/// `[c*]` (upstream's `parse_char_star`).
fn parse_char_star(dec: &EscapeDecoder, input: &[u8]) -> Option<(u8, usize)> {
    if input.first() != Some(&b'[') {
        return None;
    }
    let (c, n) = parse_char(dec, &input[1..])?;
    let tail = input.get(1 + n..)?;
    if tail.starts_with(b"*]") {
        Some((c, 1 + n + 2))
    } else {
        None
    }
}

/// `[c*n]` (upstream's `parse_char_repeat`, including its `take_till (']' | '\\')` rule for
/// where the count ends).
fn parse_char_repeat(
    dec: &EscapeDecoder,
    input: &[u8],
) -> Option<Result<(Sequence, usize), BadSequence>> {
    if input.first() != Some(&b'[') {
        return None;
    }
    let (c, n) = parse_char(dec, &input[1..])?;
    let count_at = 1 + n + 1;
    if input.get(1 + n) != Some(&b'*') {
        return None;
    }
    let rest = &input[count_at..];
    let end = rest
        .iter()
        .position(|&b| b == b']' || b == b'\\')
        .unwrap_or(rest.len());
    if rest.get(end) != Some(&b']') {
        return None;
    }
    let consumed = count_at + end + 1;
    match parse_repeat_count(&rest[..end]) {
        Ok(0) => Some(Ok((Sequence::CharStar(c), consumed))),
        Ok(count) => Some(Ok((Sequence::CharRepeat(c, count), consumed))),
        Err(e) => Some(Err(e)),
    }
}

/// The count of `[c*n]`, read the way `find_bracketed_repeat` reads it (tr.c:795-812):
/// `xstrtoumax (digit_str, &d_end, *digit_str == '0' ? 8 : 10, …)`, which means
///
/// * the **first byte of the text** picks the base: a `0` means octal, and a leading blank
///   or `+` before that `0` does not change it — `[b*010]` is eight, `[b* 010]` is ten
///   (measured with `tr '[b* 010]x' '1234567890YZ'`, which pairs `x` with the 11th
///   character); the same rule makes `[b* 08]` eight where `[b*08]` is an error;
/// * leading white space and a `+` are skipped, a `-` is not (`[b*-1]` and `[b*-0]` are
///   errors, because the value is unsigned), and the whole text must be consumed — so
///   `[b*3 4]`, `[b*0x10]` and a trailing blank are errors;
/// * the value must fit `uintmax_t` **and** not exceed `REPEAT_COUNT_MAXIMUM` (tr.c:802):
///   `[b*18446744073709551614]` = 2⁶⁴−2 is a count, 2⁶⁴−1 is `invalid repeat count`;
/// * everything above 2⁶⁴−2, and anything that is not a number at all, is
///   `invalid repeat count ‘<the whole text>’`.
fn parse_repeat_count(text: &[u8]) -> Result<Count, BadSequence> {
    let invalid = || BadSequence::InvalidRepeatCount(text.to_vec());
    // tr.c:799: the base is picked by `*digit_str`, the first byte of the text, before
    // `xstrtoumax` skips anything.
    let radix = if text.first() == Some(&b'0') { 8 } else { 10 };
    let digits = {
        let t = text.trim_ascii_start();
        t.strip_prefix(b"+").unwrap_or(t)
    };
    if digits.is_empty() || !digits.iter().all(|c| c.is_ascii_digit()) {
        return Err(invalid());
    }
    let Ok(count) = Count::from_str_radix(std::str::from_utf8(digits).unwrap_or("x"), radix) else {
        return Err(invalid());
    };
    // tr.c:802 `|| REPEAT_COUNT_MAXIMUM < *repeat_count`.
    if count > REPEAT_COUNT_MAXIMUM {
        return Err(invalid());
    }
    Ok(count)
}

/// `[:name:]` (upstream's `parse_class`).
fn parse_class(input: &[u8]) -> Option<Result<(Class, usize), BadSequence>> {
    if !input.starts_with(b"[:") {
        return None;
    }
    let rest = &input[2..];
    let end = rest.windows(2).position(|w| w == b":]")?;
    let name = &rest[..end];
    let consumed = 2 + end + 2;
    if name.is_empty() {
        return Some(Err(BadSequence::MissingCharClassName));
    }
    match Class::named(name) {
        Some(c) => Some(Ok((c, consumed))),
        // The name is searched for in the unquoted string (tr.c:1349) and reported through
        // `make_printable_str` of the unquoted bytes (tr.c:900-903), so `[:\101[:space:]`
        // names the class `A[:space`, not `\101[:space`.
        None => Some(Err(BadSequence::InvalidCharClass(unquoted(name)))),
    }
}

/// `[=c=]` (upstream's `parse_char_equal`).
fn parse_char_equal(
    dec: &EscapeDecoder,
    input: &[u8],
) -> Option<Result<(Sequence, usize), BadSequence>> {
    if !input.starts_with(b"[=") {
        return None;
    }
    let rest = &input[2..];
    if rest.starts_with(b"=]") {
        return Some(Err(BadSequence::MissingEquivalentClassChar));
    }
    let (c, n) = parse_char(dec, rest)?;
    let after = &rest[n..];
    let end = after.windows(2).position(|w| w == b"=]")?;
    let extra = &after[..end];
    let consumed = 2 + n + end + 2;
    if extra.is_empty() {
        Some(Ok((Sequence::EquivClass(c), consumed)))
    } else {
        // The message quotes the whole operand: `make_printable_str` of its unquoted bytes
        // (tr.c:918-922) — the character and whatever followed it.
        Some(Err(BadSequence::MultipleCharInEquivalence(unquoted(
            &rest[..n + end],
        ))))
    }
}

/// The warnings GNU emits while expanding a set operand: an ambiguous octal escape (`\400`)
/// and a backslash at the end of the string. GNU prints them from `expand()`, which walks
/// the whole operand, and prints them even when the set is rejected afterwards:
/// `tr 'a\' '[b*][c*]'` prints the warning and then the error (both forms measured with
/// `cargo xtask gnu-run tr`). Upstream checks only the *first* operand's trailing backslash
/// and gets the octal warnings from its parser; `UPSTREAM.md` records the difference.
pub fn set_warnings(operand: &[u8]) -> Vec<String> {
    EscapeDecoder::tr()
        .decode(operand)
        .warnings
        .iter()
        .map(|w| format!("warning: {w}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `main`'s order (tr.c:1764-1776): `parse_str` for SET1, then for SET2 — each one
    /// `unquote` then `build_spec_list` (tr.c:1346-1349) — and only then `validate`. The
    /// tests write operands, so they go through this.
    fn parse_both(
        set1: &[u8],
        set2: Option<&[u8]>,
    ) -> Result<(Vec<Sequence>, Option<Vec<Sequence>>), BadSequence> {
        let s1 = parse_set(set1)?;
        let s2 = set2.map(parse_set).transpose()?;
        Ok((s1, s2))
    }

    fn validate_strs(
        set1: &[u8],
        set2: Option<&[u8]>,
        complement: bool,
        truncate_set1: bool,
        translating: bool,
    ) -> Result<Sets, BadSequence> {
        let (s1, s2) = parse_both(set1, set2)?;
        validate(s1, s2, complement, truncate_set1, translating)
    }
    use Sequence as Seq;

    /// The items a set text parses to, asserting it is accepted.
    fn items(s: &str) -> Vec<Sequence> {
        parse_set(s.as_bytes()).unwrap_or_else(|e| panic!("{s:?} must parse: {}", e.message()))
    }

    /// The message a rejected set *text* produces (a parse error, before any pair of sets
    /// is compared).
    fn bad(s: &str) -> String {
        parse_set(s.as_bytes())
            .expect_err("must be rejected")
            .message()
    }

    /// The message `validate` gives for one SET with these flags.
    fn err1(set1: &str, complement: bool, translating: bool) -> String {
        validate_strs(set1.as_bytes(), None, complement, false, translating)
            .expect_err("must be rejected")
            .message()
    }

    /// The message `validate` gives for a SET1/SET2 pair.
    fn err2(set1: &str, set2: &str, complement: bool, truncate: bool, translating: bool) -> String {
        validate_strs(
            set1.as_bytes(),
            Some(set2.as_bytes()),
            complement,
            truncate,
            translating,
        )
        .expect_err("must be rejected")
        .message()
    }

    /// A pair `validate` accepts.
    fn sets(set1: &str, set2: &str, complement: bool, truncate: bool, translating: bool) -> Sets {
        validate_strs(
            set1.as_bytes(),
            Some(set2.as_bytes()),
            complement,
            truncate,
            translating,
        )
        .unwrap_or_else(|e| panic!("{set1:?} {set2:?}: {}", e.message()))
    }

    /// The 256-byte translation table a translating pair produces (tr.c:1836-1877).
    fn table(set1: &str, set2: &str, complement: bool, truncate: bool) -> Vec<u8> {
        translation_table(&sets(set1, set2, complement, truncate, true)).to_vec()
    }

    /// The same with no flags.
    fn t(set1: &str, set2: &str) -> Vec<u8> {
        table(set1, set2, false, false)
    }

    /// A construct list as the plain character list it stands for, as `get_next` would hand
    /// it over (capped at 1024: these tests only use small sets, and the whole point of the
    /// representation is that such a list is never built).
    fn expand(items: &[Sequence]) -> Vec<u8> {
        const CAP: usize = 1024;
        let mut out = Vec::new();
        let mut c = Cursor::new(items);
        while out.len() < CAP {
            let Some(v) = c.peek() else { break };
            out.push(v);
            c.advance(1);
        }
        out
    }

    /// The characters a set holds, in ascending order — a membership table read back.
    fn members(items: &[Sequence]) -> Vec<u8> {
        membership(items)
            .iter()
            .enumerate()
            .filter_map(|(i, &on)| on.then_some(i as u8))
            .collect()
    }

    #[test]
    fn plain_characters_and_ranges_are_items() {
        assert_eq!(
            items("abc"),
            vec![Seq::Char(b'a'), Seq::Char(b'b'), Seq::Char(b'c')]
        );
        assert_eq!(items("a-z"), vec![Seq::CharRange(b'a', b'z')]);
        assert_eq!(items("\\t-\\n"), vec![Seq::CharRange(0x09, 0x0a)]);
        assert_eq!(
            parse_set(b"\\n-\\t").unwrap_err().message(),
            "range-endpoints of '\\012-\\011' are in reverse collating sequence order"
        );
        // an escaped `-` is a character, not a range separator (as the reference reads it)
        assert_eq!(
            items("a\\-z"),
            vec![Seq::Char(b'a'), Seq::Char(b'-'), Seq::Char(b'z')]
        );
        // … but an escaped character may be a range endpoint
        assert_eq!(items("\\a-z"), vec![Seq::CharRange(0x07, b'z')]);
        assert_eq!(items("a-\\z"), vec![Seq::CharRange(b'a', b'z')]);
    }

    #[test]
    fn escapes_follow_gnus_octal_rules() {
        assert_eq!(items("\\101"), vec![Seq::Char(b'A')]);
        assert_eq!(items("\\0"), vec![Seq::Char(0)]);
        assert_eq!(items("\\777"), vec![Seq::Char(0x3f), Seq::Char(b'7')]);
        // an ambiguous octal escape is read as two digits, and warns
        assert_eq!(items("\\400"), vec![Seq::Char(0x20), Seq::Char(b'0')]);
        assert_eq!(
            set_warnings(b"\\400"),
            vec![
                "warning: the ambiguous octal escape \\400 is being\n\tinterpreted as the 2-byte sequence \\040, 0"
            ]
        );
        assert_eq!(
            set_warnings(b"a\\"),
            vec!["warning: an unescaped backslash at end of string is not portable"]
        );
        // two backslashes are one literal backslash: no warning
        assert!(set_warnings(b"a\\\\").is_empty());
        assert_eq!(items("\\\\"), vec![Seq::Char(b'\\')]);
        // an unknown escape is the character itself (`tr` has no `\e`, `\x` or `\c`)
        assert_eq!(
            items("\\q\\e\\x\\c"),
            vec![
                Seq::Char(b'q'),
                Seq::Char(b'e'),
                Seq::Char(b'x'),
                Seq::Char(b'c')
            ]
        );
    }

    /// The class tables, and the order `get_next` yields their characters in: tr.c walks
    /// `for (i = 0; i < N_CHARS; i++)` (tr.c:1069-1071, tr.c:1262-1265), so a class is its
    /// members in ascending byte order. That is what pairs `[:lower:]` with `[:upper:]`
    /// letter for letter, and it is observable wherever SET2 is shorter than SET1 —
    /// measured with `tr '[:print:]' 'ABCD'`, whose first three members are the space, `!`
    /// and `"`.
    #[test]
    fn every_class_is_its_ascii_members_in_ascending_order() {
        let cases: &[(&str, &[u8])] = &[
            (
                "alnum",
                b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz",
            ),
            (
                "alpha",
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz",
            ),
            ("blank", b"\t "),
            ("digit", b"0123456789"),
            ("space", b"\t\n\x0b\x0c\r "),
            ("upper", b"ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
            ("lower", b"abcdefghijklmnopqrstuvwxyz"),
            ("xdigit", b"0123456789ABCDEFabcdef"),
            (
                "cntrl",
                b"\x00\x01\x02\x03\x04\x05\x06\x07\x08\t\n\x0b\x0c\r\x0e\x0e\x1f\x7f",
            ),
            ("punct", b"!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~"),
        ];
        for (name, want) in cases {
            let class = Class::named(name.as_bytes()).expect("a class name");
            let got: Vec<u8> = class.members().collect();
            for &b in *want {
                assert!(class.is_member(b), "{name} missing {b:?}");
                assert!(got.contains(&b), "{name} missing {b:?}");
            }
            assert_eq!(got, {
                let mut v = got.clone();
                v.sort();
                v
            });
        }
        // the counts GNU's tables have, and the two classes that differ by the space
        for (name, len, first) in [
            ("print", 95usize, b' '),
            ("graph", 94, b'!'),
            ("cntrl", 33, 0u8),
            ("punct", 32, b'!'),
            ("alpha", 52, b'A'),
            ("digit", 10, b'0'),
        ] {
            let class = Class::named(name.as_bytes()).expect("a class name");
            let got: Vec<u8> = class.members().collect();
            assert_eq!(got.len(), len, "{name}");
            assert_eq!(class.len(), len as Count, "{name}");
            assert_eq!(*got.first().unwrap(), first, "{name} first member");
            assert_eq!(class.nth(0), first, "{name} nth(0)");
        }
        // `[:print:]` is `[:graph:]` plus the space; `[:blank:]` is tab and space only
        assert!(Class::Print.is_member(0x20) && Class::Print.is_member(0x7e));
        assert!(!Class::Graph.is_member(0x20) && Class::Graph.is_member(0x7e));
        assert_eq!(
            members(&items("[:blank:]")),
            vec![unicode_table::HT, unicode_table::SPACE]
        );
        // and no class holds a non-ASCII byte: the reference's C.UTF-8 classes are ASCII
        for b in 0x80..=0xffu8 {
            for name in [
                "alnum", "alpha", "blank", "cntrl", "digit", "graph", "lower", "print", "punct",
                "space", "upper", "xdigit",
            ] {
                let class = Class::named(name.as_bytes()).expect("a class name");
                assert!(!class.is_member(b), "{name} holds {b:#04x}");
            }
        }
        // the same through `membership`, which is `set_initialize`
        assert_eq!(
            members(&items("[:graph:]")).len(),
            94,
            "set_initialize's table"
        );
        // the order the table build pairs in: the first members of `[:print:]` take the
        // first characters of SET2, and the rest of the class is padded with its last one
        // (`string2_extend`, tr.c:1404)
        let x = t("[:print:]", "ABCD");
        assert_eq!(
            (
                x[usize::from(b' ')],
                x[usize::from(b'!')],
                x[usize::from(b'"')],
                x[usize::from(b'#')],
                x[usize::from(b'0')]
            ),
            (b'A', b'B', b'C', b'D', b'D')
        );
    }

    #[test]
    fn equivalence_classes_name_one_character() {
        // `[=a=]` is `RE_EQUIV_CLASS` (tr.c:1089-1099): its own kind of construct, so that
        // `validate` can refuse it in SET2 (tr.c:1455-1458) even though it expands to one
        // character in this locale (tr.c:355-359).
        assert_eq!(items("[=a=]"), vec![Seq::EquivClass(b'a')]);
        assert_eq!(items("[=\\n=]"), vec![Seq::EquivClass(0x0a)]);
        assert_eq!(members(&items("[=a=]")), vec![b'a']);
        assert_eq!(
            parse_set(b"[==]").unwrap_err().message(),
            "missing equivalence class character '[==]'"
        );
        assert_eq!(
            parse_set(b"[=ab=]").unwrap_err().message(),
            "ab: equivalence class operand must be a single character"
        );
        assert_eq!(
            parse_set(b"[=a-b=]").unwrap_err().message(),
            "a-b: equivalence class operand must be a single character"
        );
        // the reference prints the bytes of a non-ASCII operand as octal escapes
        assert_eq!(
            parse_set(&[b'[', b'=', 0xc3, 0xa9, b'=', b']'])
                .unwrap_err()
                .message(),
            "\\303\\251: equivalence class operand must be a single character"
        );
        // `make_printable_str` of the *unquoted* operand, and no `quote` around it
        // (tr.c:918-922) — so the escapes keep one backslash, unlike the class message.
        for (operand, want) in [
            (
                b"[=\\101\\102=]" as &[u8],
                "AB: equivalence class operand must be a single character",
            ),
            (
                b"[=\\t\\n=]",
                "\\t\\n: equivalence class operand must be a single character",
            ),
            (
                b"[=\\\\\\\\=]",
                "\\\\: equivalence class operand must be a single character",
            ),
            (
                b"[=a\\[=]",
                "a[: equivalence class operand must be a single character",
            ),
        ] {
            assert_eq!(
                parse_set(operand).unwrap_err().message(),
                want,
                "{operand:?}"
            );
        }
        // A typed double backslash is one backslash, so that operand is the class of a
        // backslash. A `\=` is not an escape at all, so the single-backslash form is not a
        // class: the reference reads it as four characters (`tr '[=\=]' x` maps `=`, `[`
        // and `]`, measured).
        assert_eq!(
            parse_set(b"[=\\\\=]").unwrap(),
            vec![Seq::EquivClass(b'\\')]
        );
        assert_eq!(
            parse_set(br"[=\=]").unwrap(),
            vec![
                Seq::Char(b'['),
                Seq::Char(b'='),
                Seq::Char(b'='),
                Seq::Char(b']')
            ]
        );
    }

    #[test]
    fn a_class_name_is_an_error_but_not_a_valid_one() {
        assert_eq!(bad("[::]"), "missing character class name '[::]'");
        assert_eq!(bad(r"[:alpah:]"), "invalid character class ‘alpah’");
        assert_eq!(bad(r"[:a-b:]"), "invalid character class ‘a-b’");
        // The name goes through `make_printable_str` of the *unquoted* bytes and then
        // `quote` (tr.c:900-903): a control byte becomes a two-character escape, whose
        // backslash `quote` escapes again — hence the doubled backslashes. Measured.
        assert_eq!(bad(r"[:a\tb:]"), "invalid character class ‘a\\\\tb’");
        assert_eq!(bad(r"[:\012:]"), "invalid character class ‘\\\\n’");
        assert_eq!(bad(r"[:\377:]"), "invalid character class ‘\\\\377’");
        // `\101` unquotes to `A` first, so the class the reference names is `A[:space`;
        // `\0` unquotes to NUL, which prints as `\000`.
        assert_eq!(
            bad(r"[:\101[:space:]"),
            "invalid character class ‘A[:space’"
        );
        assert_eq!(
            bad(r"[:\0[:space:]"),
            "invalid character class ‘\\\\000[:space’"
        );
        assert_eq!(
            bad(r"[:a\nb\\c:]"),
            "invalid character class ‘a\\\\nb\\\\c’"
        );
        // an unterminated `[:` is not a class at all: the bracket is a character
        assert_eq!(items("[a"), vec![Seq::Char(b'['), Seq::Char(b'a')]);
    }

    /// The count of `[c*n]`: `find_bracketed_repeat` (tr.c:795-812) reads it with
    /// `xstrtoumax (digit_str, &d_end, *digit_str == '0' ? 8 : 10, …)` and then rejects
    /// anything above `REPEAT_COUNT_MAXIMUM` (tr.c:802). Every case here was measured with
    /// `cargo xtask gnu-run tr`; the base of `[b* 010]` and `[b* 08]` shows through the
    /// pairing (`tr '[b* 010]x' '1234567890YZ'` maps `x` to `Y`, the 11th character, while
    /// `[b*010]` maps it to `9`).
    #[test]
    fn repeat_counts_are_read_the_way_gnu_reads_them() {
        assert_eq!(items("a[b*3]")[1], Seq::CharRepeat(b'b', 3));
        assert_eq!(items("a[b*010]")[1], Seq::CharRepeat(b'b', 8));
        assert_eq!(items("a[b* 3]")[1], Seq::CharRepeat(b'b', 3));
        assert_eq!(items("a[b*+3]")[1], Seq::CharRepeat(b'b', 3));
        // the base is picked by the *first byte* of the text, before the blanks are skipped
        assert_eq!(items("a[b* 010]")[1], Seq::CharRepeat(b'b', 10));
        assert_eq!(items("a[b*+010]")[1], Seq::CharRepeat(b'b', 10));
        assert_eq!(items("a[b* 08]")[1], Seq::CharRepeat(b'b', 8));
        assert_eq!(items("a[b*0000003]")[1], Seq::CharRepeat(b'b', 3));
        // a count is a `uintmax_t` up to `REPEAT_COUNT_MAXIMUM` = 2⁶⁴−2 (tr.c:46, 64, 802),
        // not up to `INTMAX_MAX`
        assert_eq!(
            items("a[b*9223372036854775807]")[1],
            Seq::CharRepeat(b'b', i64::MAX as Count)
        );
        assert_eq!(
            items("a[b*9223372036854775808]")[1],
            Seq::CharRepeat(b'b', i64::MAX as Count + 1)
        );
        assert_eq!(
            items("a[b*18446744073709551614]")[1],
            Seq::CharRepeat(b'b', REPEAT_COUNT_MAXIMUM)
        );
        // `[c*0]` is `[c*]`: it pads, it does not delete (as the reference does)
        assert_eq!(items("a[b*0]")[1], Seq::CharStar(b'b'));
        assert_eq!(items("a[b*+0]")[1], Seq::CharStar(b'b'));
        for (text, msg) in [
            ("[b*08]", "invalid repeat count ‘08’ in [c*n] construct"),
            ("[b*x]", "invalid repeat count ‘x’ in [c*n] construct"),
            ("[b*3x]", "invalid repeat count ‘3x’ in [c*n] construct"),
            ("[b*3 4]", "invalid repeat count ‘3 4’ in [c*n] construct"),
            ("[b*0x10]", "invalid repeat count ‘0x10’ in [c*n] construct"),
            (
                "[b*3\t]",
                "invalid repeat count ‘3\\\\t’ in [c*n] construct",
            ),
            ("[b*-1]", "invalid repeat count ‘-1’ in [c*n] construct"),
            ("[b*-0]", "invalid repeat count ‘-0’ in [c*n] construct"),
            (
                // 2⁶⁴−1: over `REPEAT_COUNT_MAXIMUM`, and the octal spelling is too
                "[b*18446744073709551615]",
                "invalid repeat count ‘18446744073709551615’ in [c*n] construct",
            ),
            (
                "[b*01777777777777777777777]",
                "invalid repeat count ‘01777777777777777777777’ in [c*n] construct",
            ),
            (
                "[b*99999999999999999999]",
                "invalid repeat count ‘99999999999999999999’ in [c*n] construct",
            ),
        ] {
            assert_eq!(bad(text), msg, "{text}");
        }
        // an escape may be the repeated character (`tr 'a' '[\010*3]'` is the reference's)
        assert_eq!(items("a[\\n*3]")[1], Seq::CharRepeat(0x0a, 3));
        assert_eq!(items("a[\\010*3]")[1], Seq::CharRepeat(0x08, 3));
        // an escaped character inside the count ends the construct search (tr.c:781
        // `!es->escaped[i]`), so `[b*\9]` is not a repeat at all — the reference reads it
        // as the characters `[`, `b`, `*`, `9`, `]`, and so do we
        assert_eq!(
            items("a[b*\\9]"),
            vec![
                Seq::Char(b'a'),
                Seq::Char(b'['),
                Seq::Char(b'b'),
                Seq::Char(b'*'),
                Seq::Char(b'9'),
                Seq::Char(b']')
            ]
        );
        // an unterminated construct is characters, not a repeat
        assert_eq!(
            items("a[b*"),
            vec![
                Seq::Char(b'a'),
                Seq::Char(b'['),
                Seq::Char(b'b'),
                Seq::Char(b'*')
            ]
        );
    }

    #[test]
    fn backwards_ranges_are_named_as_gnu_names_them() {
        assert_eq!(
            bad("z-a"),
            "range-endpoints of 'z-a' are in reverse collating sequence order"
        );
        assert_eq!(
            bad("a-[:upper:]"),
            "range-endpoints of 'a-[' are in reverse collating sequence order"
        );
        assert_eq!(
            bad("[a-*]"),
            "range-endpoints of 'a-*' are in reverse collating sequence order"
        );
        // a non-printable endpoint is shown as an octal escape
        assert_eq!(
            parse_set(b"\\1-\\0").unwrap_err().message(),
            "range-endpoints of '\\001-\\000' are in reverse collating sequence order"
        );
        // … and a printable one is the character itself, with no escaping at all
        // (`make_printable_char`, tr.c:558-572). Measured: `tr '\\-[a]' x` and
        // `tr "a-\'" x`; upstream's `range_endpoint_to_string` would say `'\\-['` and
        // `'a-\''`.
        assert_eq!(
            bad("\\\\-[a]"),
            "range-endpoints of '\\-[' are in reverse collating sequence order"
        );
        assert_eq!(
            bad("a-\\'"),
            "range-endpoints of 'a-'' are in reverse collating sequence order"
        );
        assert_eq!(
            bad("a-\\`"),
            "range-endpoints of 'a-`' are in reverse collating sequence order"
        );
        // 0x7f is not printable, so it is an octal escape (tr.c:562-570)
        assert_eq!(
            bad("\\177-a"),
            "range-endpoints of '\\177-a' are in reverse collating sequence order"
        );
    }

    #[test]
    fn set2_shorter_than_set1_repeats_its_last_character() {
        // spec card §7.3; `string2_extend` (tr.c:1364-1408) is what makes this so
        let x = t("abc", "xy");
        assert_eq!(
            (x[b'a' as usize], x[b'b' as usize], x[b'c' as usize]),
            (b'x', b'y', b'y')
        );
        let x = t("0-9", "X");
        assert_eq!(x[b'5' as usize], b'X');
        // the extension repeats the character the last construct *ends* with, so a range
        // contributes its end (tr.c:1378): `tr 'abcdefghijklmnop' 'd-h'` is
        // `defghhhhhhhhhhhh` (measured)
        let x = t("abcdefghijklmnop", "d-h");
        assert_eq!(
            (
                x[b'a' as usize],
                x[b'e' as usize],
                x[b'f' as usize],
                x[b'p' as usize]
            ),
            (b'd', b'h', b'h', b'h')
        );
    }

    #[test]
    fn truncate_set1_cuts_it_to_the_length_of_set2() {
        // `tr -t abc xy` maps a→x, b→y, and leaves c alone (spec card `tr-t`). GNU does not
        // truncate anything: `-t` skips the length rules (tr.c:1470) and the pairing loop
        // ends when SET2 runs out (tr.c:1865).
        let x = table("abc", "xy", false, true);
        assert_eq!(
            (x[b'a' as usize], x[b'b' as usize], x[b'c' as usize]),
            (b'x', b'y', b'c')
        );
        // and `-t` with SET2 longer than SET1 changes nothing
        let x = table("ab", "xyz", false, true);
        assert_eq!((x[b'a' as usize], x[b'b' as usize]), (b'x', b'y'));
        // `-t` with a class in SET1 leaves the class's own order in play (tr.c:1845-1868):
        // only `A` is mapped, because that is where SET2 ends
        let x = table("[:alpha:]", "x", false, true);
        assert_eq!(
            (x[b'A' as usize], x[b'B' as usize], x[b'a' as usize]),
            (b'x', b'B', b'a')
        );
    }

    #[test]
    fn star_pads_set2_to_set1() {
        // `tr 'a-z' '[x*]'` (spec card §8, case `tr-repeat`)
        let x = t("a-z", "[x*]");
        assert_eq!(x[b'a' as usize], b'x');
        assert_eq!(x[b'z' as usize], b'x');
        assert_eq!(x[b'A' as usize], b'A');
        // `[c*]` in a pair with an explicit SET2 pads *after* it: `tr 'abcd' '[x*]y'`
        let x = t("abcd", "[x*]y");
        assert_eq!(
            (
                x[b'a' as usize],
                x[b'b' as usize],
                x[b'c' as usize],
                x[b'd' as usize]
            ),
            (b'x', b'x', b'x', b'y')
        );
        // the padding is `len_s1 - len_s2`, and a star is left at zero when there is
        // nothing to pad: `tr 'a' 'b[y*0]'` and `tr 'a' 'b[y*]'` are both `b` (measured)
        let s = sets("a", "b[y*0]", false, false, true);
        assert_eq!(
            expand(&s.set2),
            vec![b'b'],
            "an unpadded star contributes nothing (tr.c:1102-1107)"
        );
    }

    /// A `[c*]` that `get_s2_spec_stats` left at zero is not in SET2's membership table:
    /// `tr -s '' '[x*]'` squeezes nothing at all, because the padding count is
    /// `len_s1 - len_s2` = 0 (tr.c:1323-1325-1326) and `set_initialize` walks a construct with
    /// `repeat_count == 0` as if it were not there (tr.c:1102-1107). Measured: the `xx` at
    /// the end of `aAbZz19 \nxx\n` stays.
    #[test]
    fn an_unpadded_star_is_not_in_a_squeeze_set() {
        let s = sets("", "[x*]", false, false, true);
        assert!(
            membership(&s.set2).iter().all(|on| !on),
            "an empty SET2 table"
        );
        let s = sets("a", "b[x*]", false, false, true);
        assert_eq!(members(&s.set2), vec![b'b']);
        // the same with an explicit `[x*0]`, which is an indefinite repeat too (tr.c:1285)
        let s = sets("a", "b[x*0]", false, false, true);
        assert_eq!(members(&s.set2), vec![b'b']);
        // and with a padding count the star *does* get one character
        let s = sets("ab", "b[x*]", false, false, true);
        assert_eq!(members(&s.set2), vec![b'b', b'x']);
    }

    #[test]
    fn a_huge_repeat_stays_a_number() {
        // 08 §2: never allocate for a count. The reference materializes both sets and is
        // still running at the `xtask gnu-run` timeout (exit 124) for
        // `tr '[a*18446744073709551614]' x`; the bytes it would produce are these.
        let s = sets("ab", "[x*18446744073709551614]", false, false, true);
        assert_eq!(s.set2.len(), 1, "one construct");
        assert_eq!(s.set2[0].len(), REPEAT_COUNT_MAXIMUM);
        let x = translation_table(&s);
        assert_eq!((x[b'a' as usize], x[b'b' as usize]), (b'x', b'x'));

        // … and the same with the huge count in SET1, where SET2 is extended to match
        // (`string2_extend`, tr.c:1404) and its last character is what pairs with the run
        let s = sets("[a*18446744073709551614]", "xy", false, false, true);
        assert_eq!(s.set1[0].len(), REPEAT_COUNT_MAXIMUM);
        assert_eq!(s.set2[2].len(), REPEAT_COUNT_MAXIMUM - 2, "the padding");
        let x = translation_table(&s);
        assert_eq!(x[b'a' as usize], b'y');

        // a run paired against a shorter SET2 stops at its end, as `get_next` does: the
        // same shape at a count the reference can build, `tr '[a*13]b' 'pq'`, is `qq`
        // (measured) — every `a` pairs with the padding `q`, and so does the `b`
        let s = sets("[a*13]b", "pq", false, false, true);
        let x = translation_table(&s);
        assert_eq!((x[b'a' as usize], x[b'b' as usize]), (b'q', b'q'));
        let s = sets("[a*18446744073709551613]b", "pq", false, false, true);
        let x = translation_table(&s);
        assert_eq!((x[b'a' as usize], x[b'b' as usize]), (b'q', b'q'));
    }

    #[test]
    fn a_star_of_nul_pads_with_nul_bytes() {
        // upstream drops a `CharStar` whose character is NUL (it reads `[\0*]` as a star of
        // zero repetitions); the reference pads with NUL bytes, as `tr 'abc' '[\0*]'` shows.
        let x = t("abc", "[\\0*]");
        assert_eq!(
            (x[b'a' as usize], x[b'b' as usize], x[b'c' as usize]),
            (0, 0, 0)
        );
        // a zero count is the same star, and a star that needs no padding adds nothing
        let s = sets("a", "[\\0*0]", false, false, true);
        assert_eq!(expand(&s.set2), vec![0]);
        let s = sets("a", "x[\\0*]", false, false, true);
        assert_eq!(expand(&s.set2), vec![b'x']);
    }

    /// `set_initialize` with `-c` (tr.c:1672-1674) and `card_of_complement`
    /// (tr.c:1137-1148): a complemented SET1 is every byte it does not hold, and its
    /// *length* is the cardinality of that, not of what was typed.
    #[test]
    fn complement_replaces_the_set_with_every_byte_it_does_not_contain() {
        assert_eq!(members(&items("a")).len(), 1);
        assert_eq!(card_of_complement(&items("a")), 255);
        // a class counts its members once, however they were written: `a[:lower:]` is 26
        // characters and 230 are left over
        assert_eq!(
            members(&items("a[:lower:]")),
            (b'a'..=b'z').collect::<Vec<_>>()
        );
        assert_eq!(card_of_complement(&items("a[:lower:]")), 230);
        assert_eq!(card_of_complement(&items("[:alpha:]")), 204);
        assert_eq!(card_of_complement(&items("\\0-\\377")), 0);
        // the table itself: every byte but `a` takes the one character of SET2
        let x = table("a", "X", true, false);
        assert_eq!((x[b'a' as usize], x[b'b' as usize]), (b'a', b'X'));
        // and the complement is walked in ascending order (tr.c:1819-1833), so the first
        // byte not in SET1 pairs with SET2's first character
        let x = table("ab", "xy", true, false);
        assert_eq!(
            (x[0], x[b'c' as usize], x[b'a' as usize]),
            (b'x', b'y', b'a')
        );
    }

    #[test]
    fn the_repeat_construct_rules_are_gnus() {
        // tr.c:1441-1443
        assert_eq!(
            err2("[a*]", "b", false, false, true),
            "the [c*] repeat construct may not appear in string1"
        );
        // a *counted* repeat in SET1 is fine: `tr '[a*3]' q` maps `a`
        assert!(validate_strs(b"[a*3]", None, false, false, true).is_ok());
        // tr.c:1449-1451, checked before either `[c*]`-position rule
        assert_eq!(
            err2("a", "[b*][c*]", false, false, true),
            "only one [c*] repeat construct may appear in string2"
        );
        assert_eq!(
            err2("a", "[b*][c*]", false, false, false),
            "only one [c*] repeat construct may appear in string2",
            "…even when not translating, which is where the two rules meet"
        );
    }

    /// tr.c:1489-1496, the whole of `validate`'s not-translating branch. Without a
    /// translation there is no length to pad a `[c*]` to, so it is refused — but only it:
    /// the branch says nothing else, which is why `-ds 'a' '[:upper:]'` and
    /// `-ds 'ab' '[=a=]'` stay legal.
    #[test]
    fn a_star_in_set2_needs_translating() {
        for set2 in ["[x*]", "a[x*]", "[x*]y", "y[x*]", "[\\0*]", "[x*0]"] {
            assert_eq!(
                err2("b", set2, false, false, false),
                "the [c*] construct may appear in string2 only when translating",
                "-ds with {set2:?}"
            );
        }
        // `-s` with two sets *is* translating, so the padding applies
        let s = sets("b", "[x*]", false, false, true);
        assert_eq!(expand(&s.set2), vec![b'x']);
        // a counted repeat is not the construct in question
        assert!(validate_strs(b"b", Some(b"a[x*2]"), false, false, false).is_ok());
        // and with one SET there is no SET2 to check at all (tr.c:1445)
        assert!(validate_strs(b"[a*3]", None, false, false, false).is_ok());
        // nothing else in SET2 is looked at when not translating
        assert!(validate_strs(b"b", Some(b"[:upper:]"), false, false, false).is_ok());
        assert!(validate_strs(b"ab", Some(b"[=a=]"), false, false, false).is_ok());
        assert!(validate_strs(b"a", Some(b"[:digit:]"), false, false, false).is_ok());
    }

    /// tr.c:1455-1458: an equivalence class in SET2 is refused **first** among the
    /// translating rules — before the restricted-class check, before `validate_case_classes`
    /// and before every length rule. It stays legal when not translating (the point above)
    /// and in SET1 (any flag).
    #[test]
    fn an_equivalence_class_in_set2_needs_no_translating() {
        for (set1, set2, complement) in [
            ("ab", "[=a=]", false),
            ("", "[=a=]", false),
            ("a-f", "[=a=]", true),
            ("[:alpha:]", "[=a=]", false),
            ("[:alpha:]", "[:lower:][=a=]", true),
            ("ab", "[=a=][x*]", false),
            ("ab", "[b*][=a=]", false),
        ] {
            assert_eq!(
                err2(set1, set2, complement, false, true),
                "[=c=] expressions may not appear in string2 when translating",
                "{set1:?} {set2:?} -c:{complement}"
            );
        }
        // this error comes before "only character classes may appear in string2", even for a
        // pair that would give that one: `tr '[:alpha:]' '[:alpha:][=a=]'`
        assert_eq!(
            err2("[:alpha:]", "[:alpha:][=a=]", false, false, true),
            "[=c=] expressions may not appear in string2 when translating"
        );
        // … and before `tr 'a' '[=a=]'`'s own mapping, which is what SET1's `[=a=]` gives
        let x = t("[=a=]", "x");
        assert_eq!((x[b'a' as usize], x[b'b' as usize]), (b'x', b'b'));
        // `-s` with one SET never looks at SET2 at all
        assert!(validate_strs(b"[=a=]", None, false, false, false).is_ok());
    }

    #[test]
    fn set2_may_only_use_upper_and_lower_when_translating() {
        for class in [
            "digit", "alpha", "space", "punct", "cntrl", "graph", "print", "blank", "alnum",
            "xdigit",
        ] {
            assert_eq!(
                err2("a", &format!("[:{class}:]"), false, false, true),
                "when translating, the only character classes that may appear in\nstring2 are 'upper' and 'lower'",
                "{class}"
            );
        }
        // not when there is no translation: `-ds 'a' '[:upper:]'` works in the reference,
        // and so does it with a SET1 longer than the class (§ the length rules, which are
        // translation rules too)
        assert!(validate_strs(b"a", Some(b"[:upper:]"), false, false, false).is_ok());
        assert!(
            validate_strs(
                b"abcdefghijklmnopqrstuvwxyzAB",
                Some(b"[:upper:]"),
                false,
                false,
                false
            )
            .is_ok()
        );
        // and upper/lower are the two that stay
        assert!(validate_strs(b"[:lower:]", Some(b"[:upper:]"), false, false, true).is_ok());
    }

    /// `validate_case_classes` (tr.c:1162-1220), which is a *walk*: it pairs the two sets
    /// character by character and fails when SET2 starts a case class where SET1 does not
    /// start one at the same position. It returns at once for `-c` or when SET2 has no
    /// character class at all (tr.c:1174), and it stops when **either** set runs out
    /// (tr.c:1188) — so a class that is never reached is never misaligned.
    #[test]
    fn case_classes_are_matched_by_walking_both_sets() {
        for (set1, set2) in [
            ("a", "[:upper:]"),
            ("ab", "x[:upper:]"),
            ("x[:lower:]", "[:upper:]"),
            ("[:upper:][:lower:]", "X[:lower:]"),
            // tr.c:1196-1200 with the sets in either case order
            ("[:alpha:]", "[:upper:]"),
            ("[:alpha:]", "[:lower:]"),
            ("[:alpha:]", "[:lower:][x*3]"),
            ("[:lower:]", "[:upper:][:upper:]"),
            ("[:digit:][:lower:]", "x[:upper:]"),
            ("a-z", "[:upper:]a"),
            ("[:lower:]", "x[:upper:]"),
        ] {
            assert_eq!(
                err2(set1, set2, false, false, true),
                "misaligned [:upper:] and/or [:lower:] construct",
                "{set1:?} {set2:?}"
            );
        }
        // the walk stops with the first set that runs out, so these are accepted:
        // `tr '' '[x*3][:lower:]'` (SET1 is empty — tr.c:1188 ends at once),
        // `tr 'b' '\200-\377\000-\037[:lower:]'` (SET1 ends after one character), and
        // `tr -ts a '\377x[:lower:]'` (likewise, and `-t` skips the length rules).
        for (set1, set2, truncate) in [
            ("", "[x*3][:lower:]", false),
            ("b", "\\200-\\377\\000-\\037[:lower:]", false),
            ("a", "\\377x[:lower:]", true),
            // lined up: both classes begin at the same expanded position
            ("[:lower:]", "[:upper:]x", false),
            ("[:lower:][:digit:]", "[:upper:]x", false),
            ("a[:lower:]", "x[:upper:]", false),
        ] {
            assert!(
                validate_strs(
                    set1.as_bytes(),
                    Some(set2.as_bytes()),
                    false,
                    truncate,
                    true
                )
                .is_ok(),
                "{set1:?} {set2:?} must be accepted"
            );
        }
        // `-c` skips the walk entirely (tr.c:1174), which is why `-c 'a' '[:upper:]'` is
        // judged by the length rules instead — the reference's message, measured
        assert_eq!(
            err2("a", "[:upper:]", true, false, true),
            "when translating with string1 longer than string2,\nthe latter string must not end with a character class"
        );
        // the tables the accepted pairs give
        let x = t("[:lower:]", "[:upper:]");
        assert_eq!(
            (x[b'a' as usize], x[b'z' as usize], x[b'A' as usize]),
            (b'A', b'Z', b'A')
        );
        // SET1's own `a` is a member of `[:lower:]` too, and the later pairing wins
        let x = t("a[:lower:]", "x[:upper:]");
        assert_eq!((x[b'a' as usize], x[b'q' as usize]), (b'A', b'Q'));
        // the brackets of `[:lower:]` are syntax, not members of the set
        assert_eq!(x[0x5b], b'[', "the `[` of the class is not a member");
        // a class in SET1 that is not upper/lower is not a *case* class, so a case class at
        // the same position in SET2 is misaligned: `tr '[:digit:]' '[:upper:]'` (measured)
        assert_eq!(
            err2("[:digit:]", "[:upper:]", false, false, true),
            "misaligned [:upper:] and/or [:lower:] construct"
        );
    }

    /// The same walk also *discounts the two lengths* (tr.c:1207-1209): a case conversion
    /// counts as one element, because the number of upper/lower characters is locale
    /// business. That is what lets `tr '[:lower:][:digit:]' '[:upper:]x'` reach
    /// `string2_extend` with a 2-character SET2 rather than a 27-character one.
    #[test]
    fn a_case_pair_discounts_both_lengths() {
        // measured: `tr '[:lower:][:digit:]' '[:upper:]x'` on `xyz` is `XYZ` — the digits
        // take the padding `x`, and no length error appears
        let s = sets("[:lower:][:digit:]", "[:upper:]x", false, false, true);
        let x = translation_table(&s);
        assert_eq!(
            (
                x[b'x' as usize],
                x[b'0' as usize],
                x[b'9' as usize],
                x[b'A' as usize]
            ),
            (b'X', b'x', b'x', b'A')
        );
        // the discount is what makes `tr '[:upper:][:upper:]' '[:upper:]'` a *length* error
        // (SET2 ends with a class) rather than a misalignment
        assert_eq!(
            err2("[:upper:][:upper:]", "[:upper:]", false, false, true),
            "when translating with string1 longer than string2,\nthe latter string must not end with a character class"
        );
    }

    /// tr.c:1870-1875: after a pair whose SET2 side *is* a case class, both constructs are
    /// skipped. So a same-case pair maps only the class's first character, and the rest of
    /// the class keeps whatever an earlier element gave it. GNU's output wins here (spec
    /// card §7): POSIX calls `tr "[:upper:]" "[:upper:]"` undefined (tr.c:1155-1160).
    #[test]
    fn a_case_pair_maps_only_the_classs_first_character() {
        // `echo abcdefghijklmnopqrstuvwxyzABC | tr '[:alpha:][:lower:]' '[x*][:lower:]'`
        let x = t("[:alpha:][:lower:]", "[x*][:lower:]");
        assert_eq!(x[b'a' as usize], b'a', "the class pair maps only `a`");
        for b in b'b'..=b'z' {
            assert_eq!(x[usize::from(b)], b'x', "{b} keeps the earlier mapping");
        }
        for b in b'A'..=b'Z' {
            assert_eq!(x[usize::from(b)], b'x');
        }
        // `printf 'aAbZz' | tr '[:lower:][:lower:]' '[:upper:][:lower:]'` → `aABZZ`, and
        // the same table maps `a`→`a`, `b`→`B`, `z`→`Z`, `A`→`A` (measured: `aBZA`)
        let x = t("[:lower:][:lower:]", "[:upper:][:lower:]");
        assert_eq!(
            (
                x[b'a' as usize],
                x[b'b' as usize],
                x[b'z' as usize],
                x[b'A' as usize]
            ),
            (b'a', b'B', b'Z', b'A')
        );
        // `printf 'aAbZz' | tr 'b-d[:lower:]' '[x*][:lower:]'` → `aAxZz`
        let x = t("b-d[:lower:]", "[x*][:lower:]");
        assert_eq!(
            (
                x[b'a' as usize],
                x[b'b' as usize],
                x[b'd' as usize],
                x[b'z' as usize]
            ),
            (b'a', b'x', b'x', b'z')
        );
        // `printf 'xx' | tr '[x*3][:lower:]' 'b-d[:lower:]'` → `dd`
        let x = t("[x*3][:lower:]", "b-d[:lower:]");
        assert_eq!(x[b'x' as usize], b'd');
        // upper over upper, the row from `cases.txt`: only `A` is mapped to itself
        let x = t("[:upper:]", "[:upper:]");
        assert_eq!(
            (x[b'A' as usize], x[b'B' as usize], x[b'a' as usize]),
            (b'A', b'B', b'a')
        );
        // the two directions that *are* defined map the whole class, whatever the walk
        let x = t("[:lower:]", "[:upper:]");
        assert_eq!((x[b'a' as usize], x[b'z' as usize]), (b'A', b'Z'));
        let x = t("[:upper:]", "[:lower:]");
        assert_eq!((x[b'A' as usize], x[b'Z' as usize]), (b'a', b'z'));
    }

    #[test]
    fn a_longer_set1_may_not_end_with_a_class_in_set2() {
        // tr.c:1381-1386, reached through tr.c:1468-1481
        assert_eq!(
            err2("[:lower:]x", "[:upper:]", false, false, true),
            "when translating with string1 longer than string2,\nthe latter string must not end with a character class"
        );
        assert_eq!(
            err2("a-z", "[:upper:]", true, false, true),
            "when translating with string1 longer than string2,\nthe latter string must not end with a character class"
        );
        // `tr '[:alpha:]' '[:lower:]'` is a misalignment (the walk gets there first), while
        // `tr '[:alpha:]' 'x[:lower:]'` reaches the length rule: the walk never reaches the
        // class in SET1.
        assert_eq!(
            err2("[:alpha:]", "[:lower:]", false, false, true),
            "misaligned [:upper:] and/or [:lower:] construct"
        );
        assert_eq!(
            err2("[:alpha:]", "x[:lower:]", false, false, true),
            "misaligned [:upper:] and/or [:lower:] construct"
        );
        // `-t` skips the whole block, and the pairing ends where SET2 does (tr.c:1470)
        let s = sets("[:alpha:]", "x", false, true, true);
        let x = translation_table(&s);
        assert_eq!((x[b'A' as usize], x[b'B' as usize]), (b'x', b'B'));
    }

    #[test]
    fn a_complemented_class_maps_the_domain_to_one_character() {
        // tr.c:1483-1487: with `-c` and a class in SET1, SET2 must cover the complement
        // exactly and hold one character. `card_of_complement` (tr.c:1137) is the number
        // the length rules compare.
        let x = table("[:digit:]", "X", true, false);
        assert_eq!((x[b'a' as usize], x[b'0' as usize]), (b'X', b'0'));
        for (set1, set2) in [
            ("[:digit:]", "XY"),
            ("[:upper:]", "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNO"),
        ] {
            assert_eq!(
                err2(set1, set2, true, false, true),
                "when translating with complemented character classes,\nstring2 must map all characters in the domain to one",
                "{set1} {set2}"
            );
        }
        // a `[c*]` in SET2 is one unique character, so it is allowed: `-c '[:digit:]' [X*3]`
        let x = table("[:digit:]", "[X*3]", true, false);
        assert_eq!((x[b'a' as usize], x[b'9' as usize]), (b'X', b'9'));
        // `-ct` reaches the same rule: `-t` only skips the length block
        assert_eq!(
            err2("[:digit:]", "X", true, true, true),
            "when translating with complemented character classes,\nstring2 must map all characters in the domain to one"
        );
        // without a class in SET1, a complement may map to many
        let x = table("ab", "xy", true, false);
        assert_eq!(x[b'c' as usize], b'y');
        // and `-c` never runs the case-class walk (tr.c:1174), so a class pair that would
        // be misaligned without `-c` is judged by the length rules instead
        assert_eq!(
            err2("[:digit:]", "[:lower:]", true, false, true),
            "when translating with string1 longer than string2,\nthe latter string must not end with a character class"
        );
    }

    #[test]
    fn an_empty_set2_is_only_allowed_with_truncate_or_an_empty_set1() {
        // tr.c:1475-1478 — `validate` raises this, not the table build
        assert_eq!(
            err2("a", "", false, false, true),
            "when not truncating set1, string2 must be non-empty"
        );
        // `-t` leaves nothing to translate: the pairing ends at once (tr.c:1865)
        let s = sets("ab", "", false, true, true);
        let x = translation_table(&s);
        assert!(x.iter().enumerate().all(|(i, &v)| v == i as u8));
        // an empty SET1 with an empty SET2 is the identity
        let s = sets("", "", false, false, true);
        let x = translation_table(&s);
        assert!(x.iter().enumerate().all(|(i, &v)| v == i as u8));
    }

    /// tr.c:1300-1305: a set's length is checked *as it is built*, and a length above
    /// `REPEAT_COUNT_MAXIMUM` is `too many characters in set`. The count of a single
    /// `[c*n]` may reach 2⁶⁴−2 (the row above), but a set may not describe more than that
    /// in total — whichever constructs add up to it, and whether or not it translates.
    #[test]
    fn a_set_may_describe_at_most_2_pow_64_2_characters() {
        let too_long = "too many characters in set";
        assert_eq!(
            err2("ab", "[x*18446744073709551614]yz", false, false, true),
            too_long
        );
        assert_eq!(
            err1("[a*18446744073709551614][b*5]", false, false),
            too_long
        );
        assert_eq!(
            err1(
                "[a*9223372036854775807][b*9223372036854775807][c*9]",
                false,
                false
            ),
            too_long,
            "-d: the length of SET1 is still checked (tr.c:1440)"
        );
        // this check belongs to the set statistics, so it runs before the `[c*]`-in-SET1
        // rule it would seem to follow (tr.c:1440 then tr.c:1441)
        assert_eq!(
            err1(
                "a[x*][b*9223372036854775807][c*9223372036854775807]",
                false,
                true
            ),
            too_long
        );
        // and for SET2 it runs after SET1 was measured (tr.c:1447)
        assert_eq!(
            err2("[a*]", "[b*18446744073709551614][c*9]", false, false, true),
            "the [c*] repeat construct may not appear in string1"
        );
        // the exact bound is accepted: one construct at 2⁶⁴−2, or several that add up to it
        assert!(validate_strs(b"a", Some(b"[x*18446744073709551614]"), false, false, true).is_ok());
        let s = sets("ab", "[x*18446744073709551612]yz", false, false, true);
        assert_eq!(
            s.set2.iter().map(Sequence::len).sum::<Count>(),
            REPEAT_COUNT_MAXIMUM
        );
        // a count just above it is a parse error instead (tr.c:802)
        assert_eq!(
            bad("[b*18446744073709551615]"),
            "invalid repeat count ‘18446744073709551615’ in [c*n] construct"
        );
    }

    /// [`Cursor`] is the reference's `get_next`/`skip_construct` pair: it must walk a
    /// construct list exactly as a materialized list of characters would, and stop where
    /// `get_next` returns -1.
    #[test]
    fn a_cursor_walks_the_reference_get_next_walk() {
        // 'a-d[y*3]' is tr.c:1005-1007's own example: a, b, c, d, y, y, y, -1
        let s = items("a-d[y*3]");
        assert_eq!(expand(&s), b"abcdyyy");
        // a class is its members in ascending order; an equivalence class is its character
        let s = items("[=q=][:blank:]");
        assert_eq!(expand(&s), vec![b'q', b'\t', b' ']);
        // an unpadded `[c*]` yields nothing at all (tr.c:1102-1107)
        let s = items("[c*]");
        assert!(expand(&s).is_empty());
        assert_eq!(s[0].len(), 0);

        // `skip_construct` (tr.c:990-993) drops the rest of the current construct
        let s = items("a-q[z*9]");
        let mut c = Cursor::new(&s);
        assert_eq!(c.next().unwrap(), (b'a', UlClass::None));
        assert!(!c.at_construct_start(), "mid-way through the range `a-q`");
        c.skip_construct();
        assert!(
            c.at_construct_start(),
            "now at the first character of `[z*9]`"
        );
        assert_eq!(c.next().unwrap(), (b'z', UlClass::None));
        assert!(!c.at_construct_start(), "mid-way through `[z*9]`");
        c.skip_construct();
        assert_eq!(c.next(), None);
        assert_eq!(c.peek(), None);
        assert_eq!(c.peek_class(), UlClass::None);

        // `constant_run` is the only run a caller may walk in one step
        let s = items("[b*5]c-z");
        let mut c = Cursor::new(&s);
        assert_eq!(c.constant_run(), Some((b'b', 5)));
        c.advance(3);
        assert_eq!(c.constant_run(), Some((b'b', 2)));
        c.advance(2);
        assert_eq!(
            c.constant_run(),
            None,
            "a range changes character at every step"
        );
        assert_eq!(c.next().unwrap(), (b'c', UlClass::None));
        // … and the class case flags are what `get_next` reports (tr.c:1052-1065)
        let s = items("[:lower:][:digit:]");
        let mut c = Cursor::new(&s);
        assert_eq!(c.next().unwrap(), (b'a', UlClass::Lower));
        assert!(!c.at_construct_start());
        c.skip_construct();
        assert_eq!(c.next().unwrap(), (b'0', UlClass::None));
        assert_eq!(c.constant_run(), None);
    }

    #[test]
    fn a_pair_of_constructs_reports_its_length() {
        // `element_len` is `get_spec_stats`'s `len` (tr.c:1246-1293)
        for (text, len) in [
            ("a", 1),
            ("a-z", 26),
            ("[b*9]", 9),
            ("[b*0]", 0),
            ("[b*]", 0),
            ("[=q=]", 1),
            ("[:digit:]", 10),
            ("[:print:]", 95),
        ] {
            let s = items(text);
            assert_eq!(s.iter().map(Sequence::len).sum::<Count>(), len, "{text}");
        }
    }
}
