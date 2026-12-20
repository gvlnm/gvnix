// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// How `-I`, `-R` and `--rfc-3339` pick their `strftime` format, and the default format.
//
// upstream: src/uu/date/src/date.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`make_format_string`, `Iso8601Format`, `Rfc3339Format`, `rfc_email_format`), copied
// with the I/O and the localization removed. Two changes are marked `// gvnix:`: the
// `-I`/`--rfc-3339` format strings are GNU's own (date.c's `iso_8601_format` and
// `rfc_3339_format` tables) instead of upstream's `%F`-based spellings, which differ for
// years outside 0000..9999 (see UPSTREAM.md, "Upstream bugs found"), and the `Default`
// arm returns the C-locale format because gvnix pins the locale to C.UTF-8.
//
// The two `From<&str>` impls of upstream are NOT copied: GNU matches these values as
// unique prefixes (gnulib's `argmatch`), which an exact-name `From` cannot express.
// `crate::args::argmatch` does it, with GNU's diagnostics.

/// The format of plain `date`, from GNU date.c:117-121 (`DATE_FMT_LANGINFO()` is empty in
/// the C/POSIX locale, so the literal below is what is used).
// gvnix: the C.UTF-8 constant, not `locale::get_locale_default_format()`.
pub const DEFAULT_FORMAT: &str = "%a %b %e %H:%M:%S %Z %Y";

/// The format of `-R` (`--rfc-email`, `--rfc-822`, `--rfc-2822`).
// upstream: src/uu/date/src/date.rs (`rfc_email_format`), verbatim.
pub const RFC_EMAIL_FORMAT: &str = "%a, %d %b %Y %H:%M:%S %z";

/// The precision `-I[FMT]` asks for.
// upstream: src/uu/date/src/date.rs (`Iso8601Format`), verbatim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Iso8601Format {
    Date,
    Hours,
    Minutes,
    Seconds,
    Ns,
}

/// The precision `--rfc-3339=FMT` asks for.
// upstream: src/uu/date/src/date.rs (`Rfc3339Format`), verbatim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rfc3339Format {
    Date,
    Seconds,
    Ns,
}

/// The `-I[FMT]` output format.
// upstream: src/uu/date/src/date.rs (`make_format_string`), `// gvnix:` GNU's own
// `iso_8601_format` strings (date.c:455-469) in place of upstream's `%F`/`%FT…` forms.
pub fn iso_8601_format(f: Iso8601Format) -> &'static str {
    match f {
        Iso8601Format::Date => "%Y-%m-%d",
        Iso8601Format::Hours => "%Y-%m-%dT%H%:z",
        Iso8601Format::Minutes => "%Y-%m-%dT%H:%M%:z",
        Iso8601Format::Seconds => "%Y-%m-%dT%H:%M:%S%:z",
        Iso8601Format::Ns => "%Y-%m-%dT%H:%M:%S,%N%:z",
    }
}

/// The `--rfc-3339=FMT` output format.
// upstream: src/uu/date/src/date.rs (`make_format_string`), `// gvnix:` GNU's own
// `rfc_3339_format` strings (date.c:443-447).
pub fn rfc_3339_format(f: Rfc3339Format) -> &'static str {
    match f {
        Rfc3339Format::Date => "%Y-%m-%d",
        Rfc3339Format::Seconds => "%Y-%m-%d %H:%M:%S%:z",
        Rfc3339Format::Ns => "%Y-%m-%d %H:%M:%S.%N%:z",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table of GNU date.c:442-469, directive for directive.
    #[test]
    fn the_format_tables_are_gnus() {
        assert_eq!(iso_8601_format(Iso8601Format::Date), "%Y-%m-%d");
        assert_eq!(iso_8601_format(Iso8601Format::Hours), "%Y-%m-%dT%H%:z");
        assert_eq!(iso_8601_format(Iso8601Format::Minutes), "%Y-%m-%dT%H:%M%:z");
        assert_eq!(
            iso_8601_format(Iso8601Format::Seconds),
            "%Y-%m-%dT%H:%M:%S%:z"
        );
        assert_eq!(
            iso_8601_format(Iso8601Format::Ns),
            "%Y-%m-%dT%H:%M:%S,%N%:z"
        );
        assert_eq!(rfc_3339_format(Rfc3339Format::Date), "%Y-%m-%d");
        assert_eq!(
            rfc_3339_format(Rfc3339Format::Seconds),
            "%Y-%m-%d %H:%M:%S%:z"
        );
        assert_eq!(
            rfc_3339_format(Rfc3339Format::Ns),
            "%Y-%m-%d %H:%M:%S.%N%:z"
        );
        assert_eq!(RFC_EMAIL_FORMAT, "%a, %d %b %Y %H:%M:%S %z");
        assert_eq!(DEFAULT_FORMAT, "%a %b %e %H:%M:%S %Z %Y");
    }
}
