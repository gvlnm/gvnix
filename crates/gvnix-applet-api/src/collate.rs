//! Locale collation (02 §11.1): the one order every applet uses where GNU calls `strcoll`.
//!
//! [`Collation::from_ctx`] reads `LC_ALL`, `LC_COLLATE`, `LANG` (the first non-empty one) from
//! the run context. `C`, `POSIX`, `C.<codeset>` or nothing → byte order, as glibc does for
//! `C.UTF-8`. Any other locale → ICU4X collation for its language and region, tuned to
//! glibc's `en_US.UTF-8`: tertiary strength, space/punctuation/symbols ignored at the first
//! three levels (`alternate = shifted`, `max_variable = symbol`), then a glibc-style
//! tie-break ([`tie_break`]), then bytes, so the order is total.

use icu_collator::options::{AlternateHandling, CollatorOptions, MaxVariable, Strength};
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};
use icu_locale_core::Locale;
use icu_properties::CodePointMapData;
use icu_properties::props::{GeneralCategory, GeneralCategoryGroup};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::ffi::OsStr;

use crate::RunCtx;

/// How text is ordered in this run. Cheap to clone the byte variant; the ICU one holds
/// static compiled data.
pub struct Collation(Inner);

enum Inner {
    Bytes,
    Icu(Box<CollatorBorrowed<'static>>),
}

impl std::fmt::Debug for Collation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.is_bytes() {
            "Collation(bytes)"
        } else {
            "Collation(locale)"
        })
    }
}

impl Collation {
    /// Byte order (`strcmp`): the C and POSIX locales, and `C.UTF-8`.
    pub fn bytes() -> Self {
        Collation(Inner::Bytes)
    }

    /// The collation of this run's locale (`LC_ALL`, `LC_COLLATE`, `LANG`).
    pub fn from_ctx(ctx: &RunCtx) -> Self {
        let pick = ["LC_ALL", "LC_COLLATE", "LANG"]
            .into_iter()
            .filter_map(|k| ctx.env(k))
            .find(|v| !v.is_empty());
        match pick {
            Some(v) => Self::for_locale(v),
            None => Self::bytes(),
        }
    }

    /// Whether `name` has the shape of a locale name `setlocale` could accept: `C`,
    /// `POSIX`, `C.<codeset>`, or `language[_TERRITORY][.codeset][@modifier]` with a
    /// 2- or 3-letter lowercase language and a 2-letter uppercase territory (api-0.64,
    /// from `sort`). A name of any other shape (`not-a-locale`) makes every `setlocale`
    /// fail, and GNU then runs in the C locale.
    pub fn is_locale_name(name: &str) -> bool {
        if name == "C" || name == "POSIX" || name.starts_with("C.") {
            return true;
        }
        let (base, _modifier) = name.split_once('@').unwrap_or((name, ""));
        let (lt, _codeset) = base.split_once('.').unwrap_or((base, ""));
        let (lang, terr) = lt.split_once('_').unwrap_or((lt, ""));
        (2..=3).contains(&lang.len())
            && lang.bytes().all(|c| c.is_ascii_lowercase())
            && (terr.is_empty()
                || (terr.len() == 2 && terr.bytes().all(|c| c.is_ascii_uppercase())))
    }

    /// The collation for a POSIX locale name such as `en_US.UTF-8` or `de_DE@euro`.
    /// api-0.64: a name that is not shaped like one ([`Collation::is_locale_name`]) is byte
    /// order, as GNU's failed `setlocale` leaves it; a well-shaped name gvnix has no data
    /// for is the CLDR root order (02 §11.1).
    pub fn for_locale(name: &OsStr) -> Self {
        let name = name.to_string_lossy();
        if !Self::is_locale_name(&name) {
            return Self::bytes();
        }
        // `lang_REGION.codeset@modifier`: only `lang_REGION` chooses an order.
        let base = name.split(['.', '@']).next().unwrap_or("");
        if base.is_empty() || base == "C" || base == "POSIX" {
            return Self::bytes();
        }
        let locale = Locale::try_from_str(&base.replace('_', "-")).unwrap_or(Locale::UNKNOWN);
        let mut o = CollatorOptions::default();
        o.strength = Some(Strength::Tertiary);
        o.alternate_handling = Some(AlternateHandling::Shifted);
        o.max_variable = Some(MaxVariable::Symbol);
        let prefs = CollatorPreferences::from(&locale);
        match Collator::try_new(prefs, o)
            .or_else(|_| Collator::try_new(CollatorPreferences::from(&Locale::UNKNOWN), o))
        {
            Ok(c) => Collation(Inner::Icu(Box::new(c))),
            Err(_) => Self::bytes(),
        }
    }

    /// True for byte order: callers may then skip any per-name work.
    pub fn is_bytes(&self) -> bool {
        matches!(self.0, Inner::Bytes)
    }

    /// Compare two names (or lines). Total: equal only for equal bytes.
    pub fn compare(&self, a: &[u8], b: &[u8]) -> Ordering {
        match &self.0 {
            Inner::Bytes => a.cmp(b),
            Inner::Icu(c) => {
                let (x, y) = (valid(a), valid(b));
                c.compare(&x, &y)
                    .then_with(|| tie_break(&x, &y))
                    .then_with(|| a.cmp(b))
            }
        }
    }

    /// `b`'s collated text, made once (api-0.75): a sort that compares each name
    /// `log n` times prepares it once and calls [`Collation::compare_prepared`].
    pub fn prepare<'a>(&self, b: &'a [u8]) -> Prepared<'a> {
        Prepared {
            raw: b,
            text: match &self.0 {
                Inner::Bytes => Cow::Borrowed(""),
                Inner::Icu(_) => valid(b),
            },
        }
    }

    /// [`Collation::compare`] of two prepared names: the same order.
    pub fn compare_prepared(&self, a: &Prepared<'_>, b: &Prepared<'_>) -> Ordering {
        match &self.0 {
            Inner::Bytes => a.raw.cmp(b.raw),
            Inner::Icu(c) => c
                .compare(&a.text, &b.text)
                .then_with(|| tie_break(&a.text, &b.text))
                .then_with(|| a.raw.cmp(b.raw)),
        }
    }
}

/// A name made ready for [`Collation::compare_prepared`].
#[derive(Clone, Debug)]
pub struct Prepared<'a> {
    raw: &'a [u8],
    text: Cow<'a, str>,
}

/// The text glibc collates: bytes that are not UTF-8 are skipped (measured: a name of
/// control characters and invalid bytes around `F@@8@` sorts between `du` and `fooocus`).
fn valid(b: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(b) {
        Ok(s) => Cow::Borrowed(s),
        Err(_) => Cow::Owned(b.utf8_chunks().map(|c| c.valid()).collect()),
    }
}

/// glibc's last level, approximated: walking both strings, an ignored character (space,
/// punctuation, a non-currency symbol, a control) sorts before a real one; two ignored
/// characters compare by code point; two real ones are equal here (the collator already
/// ordered them). The shorter string wins when one is a prefix of the other.
fn tie_break(a: &str, b: &str) -> Ordering {
    let key = |c: char| (if ignored(c) { 0u8 } else { 1u8 }, c as u32);
    let (mut x, mut y) = (a.chars(), b.chars());
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => {
                let (kp, kq) = (key(p), key(q));
                let o = if kp.0 == 1 && kq.0 == 1 {
                    Ordering::Equal
                } else {
                    kp.cmp(&kq)
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
        }
    }
}

/// The characters the collator shifts (`max_variable = symbol`): separators, punctuation,
/// symbols except currency; controls are ignored outright.
fn ignored(c: char) -> bool {
    let gc = CodePointMapData::<GeneralCategory>::new().get(c);
    if gc == GeneralCategory::CurrencySymbol {
        return false;
    }
    GeneralCategoryGroup::Separator.contains(gc)
        || GeneralCategoryGroup::Punctuation.contains(gc)
        || GeneralCategoryGroup::Symbol.contains(gc)
        || gc == GeneralCategory::Control
}

#[cfg(test)]
mod tests {
    use super::*;

    /// api-0.64 (comm's review): `sort`, `comm` and `ls` share one rule for a locale name
    /// GNU's `setlocale` rejects.
    #[test]
    fn a_name_that_is_no_locale_is_byte_order() {
        for n in ["not-a-locale", "en-US", "EN_us", "english", "x", "en_USA"] {
            assert!(!Collation::is_locale_name(n), "{n}");
            assert!(Collation::for_locale(OsStr::new(n)).is_bytes(), "{n}");
        }
        for n in [
            "C",
            "POSIX",
            "C.UTF-8",
            "en_US.UTF-8",
            "de_DE@euro",
            "xx_YY",
            "fil_PH",
        ] {
            assert!(Collation::is_locale_name(n), "{n}");
        }
        assert!(!Collation::for_locale(OsStr::new("en_US.UTF-8")).is_bytes());
        // well shaped, no data: the CLDR root order, not bytes (02 §11.1)
        assert!(!Collation::for_locale(OsStr::new("xx_YY")).is_bytes());
    }

    fn sorted(c: &Collation, names: &[&str]) -> Vec<String> {
        let mut v: Vec<&str> = names.to_vec();
        v.sort_by(|a, b| c.compare(a.as_bytes(), b.as_bytes()));
        v.into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn c_posix_and_c_utf8_are_byte_order() {
        for l in ["C", "POSIX", "C.UTF-8", "C.utf8", ""] {
            assert!(Collation::for_locale(OsStr::new(l)).is_bytes(), "{l:?}");
        }
        assert!(!Collation::for_locale(OsStr::new("en_US.UTF-8")).is_bytes());
    }

    #[test]
    fn from_ctx_takes_the_first_non_empty_of_lc_all_lc_collate_lang() {
        let ctx = |kv: &[(&str, &str)]| {
            RunCtx::new(
                ".".into(),
                kv.iter().map(|(k, v)| (k.into(), v.into())).collect(),
                0,
                Default::default(),
            )
        };
        assert!(Collation::from_ctx(&ctx(&[])).is_bytes());
        assert!(!Collation::from_ctx(&ctx(&[("LANG", "en_US.UTF-8")])).is_bytes());
        assert!(Collation::from_ctx(&ctx(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "C")])).is_bytes());
        assert!(
            Collation::from_ctx(&ctx(&[("LC_COLLATE", "C.UTF-8"), ("LANG", "en_US.UTF-8")]))
                .is_bytes()
        );
        assert!(!Collation::from_ctx(&ctx(&[("LC_ALL", ""), ("LANG", "en_US.UTF-8")])).is_bytes());
    }

    /// `compare_prepared` is `compare` (api-0.75).
    #[test]
    fn prepared_names_compare_as_raw_ones() {
        let names: [&[u8]; 9] = [
            b"a",
            b"B",
            b"_x",
            b"a b",
            b"\xff\xfeZ",
            b"Zz",
            b"10",
            b"9",
            b"",
        ];
        for c in [
            Collation::bytes(),
            Collation::for_locale(OsStr::new("en_US.UTF-8")),
        ] {
            for x in names {
                for y in names {
                    assert_eq!(
                        c.compare(x, y),
                        c.compare_prepared(&c.prepare(x), &c.prepare(y)),
                        "{x:?} {y:?}"
                    );
                }
            }
        }
    }

    /// The order GNU `ls` printed on the reference host (glibc 2.39, `LC_ALL=en_US.UTF-8`) for these names.
    #[test]
    fn en_us_matches_glibc_on_symbols_case_and_accents() {
        let glibc = [
            "a", "a$b", "a€b", "a0", "a b", "a!b", "a#b", "a%b", "a&b", "a'b", "a(b", "a*b", "a+b",
            "a,b", "a-b", "a.b", "a;b", "a<b", "a=b", "a@b", "a^b", "a_b", "a|b", "a~b", "ab",
            "aB", "Ab", "ac", "aeb", "aéb", "afb",
        ];
        let mut shuffled = glibc.to_vec();
        shuffled.reverse();
        let c = Collation::for_locale(OsStr::new("en_US.UTF-8"));
        assert_eq!(sorted(&c, &shuffled), glibc);
    }

    #[test]
    fn en_us_ignores_leading_dots_and_plus_signs() {
        let c = Collation::for_locale(OsStr::new("en_US.UTF-8"));
        assert_eq!(
            sorted(
                &c,
                &[
                    "cftp3",
                    "c++filt",
                    "cc",
                    ".bashrc",
                    "Android",
                    "apfs",
                    ".Xauthority"
                ]
            ),
            [
                "Android",
                "apfs",
                ".bashrc",
                "cc",
                "c++filt",
                "cftp3",
                ".Xauthority"
            ]
        );
    }

    #[test]
    fn the_order_is_total_and_invalid_utf8_still_compares() {
        let c = Collation::for_locale(OsStr::new("en_US.UTF-8"));
        assert_eq!(c.compare(b"a", b"a"), Ordering::Equal);
        assert_ne!(c.compare(b"\xff", b"\xfe"), Ordering::Equal);
        assert_ne!(c.compare(b"ab", b"aB"), Ordering::Equal);
    }

    /// glibc skips bytes that are not UTF-8 (and ignores controls): measured in a home
    /// directory, this name sorts between `du` and `fooocus-data`.
    #[test]
    fn bytes_that_are_not_utf8_are_skipped() {
        let c = Collation::for_locale(OsStr::new("en_US.UTF-8"));
        let odd: &[u8] = b"\x01\x90F@@\xe8\xd7\x02@8\x08@";
        assert_eq!(c.compare(b"du", odd), Ordering::Less);
        assert_eq!(c.compare(odd, b"fooocus-data"), Ordering::Less);
    }

    #[test]
    fn an_unknown_locale_falls_back_to_the_root_order() {
        let c = Collation::for_locale(OsStr::new("xx_YY.UTF-8"));
        assert!(!c.is_bytes());
        assert_eq!(sorted(&c, &["b", "A", "a"]), ["a", "A", "b"]);
    }
}
