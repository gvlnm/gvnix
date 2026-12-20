//! `-regex`/`-iregex`: GNU's dialects through the core's `gnu::posix_regex` (shared with
//! sed and grep). The match must cover the whole path, as GNU find requires.

use gvnix_applet_api::gnu::{Dialect, PosixOptions, PosixRegex, PosixRegexError};

/// Every name `-regextype` takes, in GNU's order (for the error message), and the dialect
/// this build uses for it.
pub const TYPES: &[(&str, Dialect)] = &[
    ("findutils-default", Dialect::Emacs),
    ("ed", Dialect::Basic),
    ("emacs", Dialect::Emacs),
    ("gnu-awk", Dialect::Extended),
    ("grep", Dialect::Basic),
    ("posix-awk", Dialect::Extended),
    ("awk", Dialect::Extended),
    ("posix-basic", Dialect::Basic),
    ("posix-egrep", Dialect::Extended),
    ("egrep", Dialect::Extended),
    ("posix-extended", Dialect::Extended),
    ("posix-minimal-basic", Dialect::Basic),
    ("sed", Dialect::Basic),
];

/// Compiles a find regex; the error is GNU find's wording.
pub fn compile(pat: &[u8], d: Dialect, fold: bool, utf8: bool) -> Result<PosixRegex, String> {
    let o = PosixOptions {
        dialect: d,
        icase: fold,
        utf8,
        ..Default::default()
    };
    PosixRegex::new(pat, &o).map_err(|e| match e {
        // GNU find 4.9 says this for an unclosed bracket (glibc's emacs syntax)
        PosixRegexError::Bracket => "Invalid regular expression".to_string(),
        e => e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_path_and_messages() {
        let r = compile(b".*\\.txt", Dialect::Emacs, false, true).unwrap();
        assert!(r.full_match(b"./a.txt"));
        assert!(!r.full_match(b"./a.txt~"));
        let r = compile(b".*\\.TXT", Dialect::Emacs, true, true).unwrap();
        assert!(r.full_match(b"./a.txt"));
        assert_eq!(
            compile(b"[", Dialect::Emacs, false, true).unwrap_err(),
            "Invalid regular expression"
        );
        assert_eq!(
            compile(b"\\(", Dialect::Emacs, false, true).unwrap_err(),
            "Unmatched ( or \\("
        );
    }
}
