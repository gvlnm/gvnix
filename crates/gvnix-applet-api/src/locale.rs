//! The run's character set, `LC_CTYPE`'s codeset by the locale's name (api-0.71; stat's CONTRACT_REQUEST §4, comm's review). It decides how a name is quoted:
//! in a UTF-8 locale `é` is printable and `quote()` uses `‘…’`; in the C locale, or in any
//! locale that cannot be loaded, every byte above 0x7f is escaped (`$'\303\251'`) and
//! `quote()` uses `'…'` (gnulib `gettext_quote`, lib/quotearg.c:197-231).
//!
//! The core sets the codeset of the stage being run ([`CodesetScope`]: around `parse`,
//! and around `run` with its final error report), from the stage's own environment. Code
//! that quotes without a context — [`crate::quote_name`], [`crate::gnu_error`] — reads
//! [`Codeset::current`]: the stage's, else the process environment's.

use std::cell::Cell;
use std::ffi::{OsStr, OsString};

/// The character set of `LC_CTYPE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codeset {
    /// UTF-8: multibyte characters, typographic quotation marks.
    Utf8,
    /// A single-byte set (the C locale's ASCII, or a locale that could not be loaded, which
    /// leaves C): a byte above 0x7f is not printable.
    SingleByte,
}

thread_local! {
    static CURRENT: Cell<Option<Codeset>> = const { Cell::new(None) };
}

impl Codeset {
    /// The codeset GNU would run with under this environment: the first non-empty of
    /// `LC_ALL`, `LC_CTYPE`, `LANG` (POSIX order), else `C`.
    pub fn from_env<F: Fn(&str) -> Option<OsString>>(get: F) -> Codeset {
        let name = ["LC_ALL", "LC_CTYPE", "LANG"]
            .into_iter()
            .filter_map(get)
            .find(|v| !v.is_empty());
        match name {
            Some(n) => Codeset::of_locale(&n),
            None => Codeset::of_locale(OsStr::new("C")),
        }
    }

    /// The codeset of one locale name, by its name, as 02 §11.1 decides for collation
    /// (owner, 2026-11-14): one answer everywhere, whatever locale data the host has.
    /// `C`, `POSIX` and a name with no codeset (`en_US`: glibc's default for it is
    /// ISO-8859-1) are single-byte; `C.UTF-8`, `en_US.UTF-8`, `de_DE.utf8@euro` are UTF-8;
    /// a name that is not shaped like a locale ([`crate::Collation::is_locale_name`]) makes
    /// `setlocale` fail and leaves C. Known difference: GNU in a UTF-8 locale the host has
    /// not installed runs in C (single-byte); gvnix quotes it as UTF-8.
    pub fn of_locale(name: &OsStr) -> Codeset {
        if cfg!(windows) {
            // no POSIX locales: names are UTF-16 and printed as UTF-8
            return Codeset::Utf8;
        }
        let Some(name) = name.to_str() else {
            return Codeset::SingleByte;
        };
        if !crate::Collation::is_locale_name(name) {
            return Codeset::SingleByte;
        }
        let base = name.split_once('@').map_or(name, |(b, _)| b);
        match base.split_once('.') {
            Some((_, cs)) if is_utf8_name(cs) => Codeset::Utf8,
            _ => Codeset::SingleByte,
        }
    }

    /// The codeset of the stage running on this thread, else of the process environment.
    pub fn current() -> Codeset {
        CURRENT
            .with(|c| c.get())
            .unwrap_or_else(|| *PROCESS.get_or_init(|| Codeset::from_env(|k| std::env::var_os(k))))
    }

    pub fn is_utf8(self) -> bool {
        self == Codeset::Utf8
    }
}

static PROCESS: std::sync::OnceLock<Codeset> = std::sync::OnceLock::new();

fn is_utf8_name(cs: &str) -> bool {
    let n: String = cs
        .chars()
        .filter(|c| *c != '-' && *c != '_')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    n == "utf8"
}

/// Makes `cs` the [`Codeset::current`] of this thread until the scope is dropped, then
/// restores the one before (scopes nest: a nested applet run inside a stage).
#[must_use = "the codeset is restored when the scope is dropped"]
pub struct CodesetScope {
    prev: Option<Codeset>,
}

impl CodesetScope {
    pub fn set(cs: Codeset) -> CodesetScope {
        CodesetScope {
            prev: CURRENT.with(|c| c.replace(Some(cs))),
        }
    }

    /// The scope of a stage being run: the codeset of its environment.
    pub fn for_run(ctx: &crate::RunCtx) -> CodesetScope {
        Self::set(Codeset::from_env(|k| ctx.env(k).map(OsStr::to_os_string)))
    }

    /// The scope of a stage being parsed (`ParseCtx::env`, or a session's environment).
    pub fn for_env(env: &std::collections::BTreeMap<OsString, OsString>) -> CodesetScope {
        Self::set(Codeset::from_env(|k| env.get(OsStr::new(k)).cloned()))
    }
}

impl Drop for CodesetScope {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(self.prev));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(v: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |k| {
            v.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, x)| OsString::from(x))
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_codeset_comes_from_the_locale_name() {
        assert_eq!(Codeset::from_env(env(&[])), Codeset::SingleByte);
        assert_eq!(
            Codeset::from_env(env(&[("LC_ALL", "C")])),
            Codeset::SingleByte
        );
        assert_eq!(
            Codeset::from_env(env(&[("LC_ALL", "POSIX")])),
            Codeset::SingleByte
        );
        assert_eq!(
            Codeset::from_env(env(&[("LC_ALL", "C.UTF-8")])),
            Codeset::Utf8
        );
        assert_eq!(Codeset::from_env(env(&[("LANG", "C.utf8")])), Codeset::Utf8);
        // LC_ALL wins over LC_CTYPE over LANG; an empty one is skipped
        assert_eq!(
            Codeset::from_env(env(&[
                ("LC_ALL", ""),
                ("LC_CTYPE", "C"),
                ("LANG", "C.UTF-8")
            ])),
            Codeset::SingleByte
        );
        assert_eq!(
            Codeset::from_env(env(&[("LC_CTYPE", "C.UTF-8"), ("LANG", "C")])),
            Codeset::Utf8
        );
        assert_eq!(
            Codeset::from_env(env(&[("LANG", "en_US.UTF-8")])),
            Codeset::Utf8
        );
        assert_eq!(
            Codeset::from_env(env(&[("LANG", "de_DE.utf8@euro")])),
            Codeset::Utf8
        );
        assert_eq!(
            Codeset::from_env(env(&[("LANG", "en_US")])),
            Codeset::SingleByte
        );
        assert_eq!(
            Codeset::from_env(env(&[("LANG", "en_US.ISO-8859-1")])),
            Codeset::SingleByte
        );
        // by name, whether or not the host has the locale (02 §11.1)
        assert_eq!(
            Codeset::from_env(env(&[("LC_ALL", "xx_YY.UTF-8")])),
            Codeset::Utf8
        );
        // a name that is not a locale leaves C
        assert_eq!(
            Codeset::from_env(env(&[("LC_ALL", "not a locale")])),
            Codeset::SingleByte
        );
    }

    #[test]
    fn a_scope_sets_and_restores_the_threads_codeset() {
        let outer = Codeset::current();
        {
            let _a = CodesetScope::set(Codeset::SingleByte);
            assert_eq!(Codeset::current(), Codeset::SingleByte);
            {
                let _b = CodesetScope::set(Codeset::Utf8);
                assert_eq!(Codeset::current(), Codeset::Utf8);
            }
            assert_eq!(Codeset::current(), Codeset::SingleByte);
        }
        assert_eq!(Codeset::current(), outer);
    }
}
