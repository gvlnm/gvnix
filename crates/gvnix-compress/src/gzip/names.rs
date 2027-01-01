//! File names: which suffix a name has, and the name on the other side (`gzip.c`'s
//! `get_suffix` and `make_ofname`).

use crate::opts::os_from_bytes;
use gvnix_applet_api::prelude::*;

/// The longest `-S` suffix gzip takes.
pub const MAX_SUFFIX: usize = 30;

const KNOWN: [&str; 7] = [".gz", ".z", ".taz", ".tgz", "-gz", "-z", "_z"];

/// Where the suffix of `name` starts: the one of `-S`, or one gzip knows, in any case. A name
/// that is nothing but a suffix has none.
pub fn suffix_at(name: &[u8], own: &[u8]) -> Option<usize> {
    let own = own.to_ascii_lowercase();
    // `-S z`: the longer suffixes that end with it are looked for first
    let last = KNOWN
        .iter()
        .any(|k| own.len() < k.len() && k.as_bytes().ends_with(&own));
    let known = KNOWN.iter().map(|k| k.as_bytes());
    let mut all: Vec<&[u8]> = known.collect();
    all.insert(if last { all.len() } else { 0 }, &own);
    all.into_iter().find_map(|s| {
        let at = name.len().checked_sub(s.len()).filter(|&at| at > 0)?;
        let slash = name[at - 1] == b'/' || (cfg!(windows) && name[at - 1] == b'\\');
        (!slash && name[at..].eq_ignore_ascii_case(s)).then_some(at)
    })
}

/// The name of the packed file.
pub fn packed(name: &Path, suffix: &OsStr) -> PathBuf {
    let mut n = name.as_os_str().to_os_string();
    n.push(suffix);
    n.into()
}

/// The name of the unpacked file, `None` when `name` has no suffix.
pub fn unpacked(name: &Path, own: &OsStr) -> Option<PathBuf> {
    let b = name.as_os_str().as_encoded_bytes();
    let at = suffix_at(b, own.as_encoded_bytes())?;
    let mut n = b[..at].to_vec();
    if b[at..].eq_ignore_ascii_case(b".tgz") || b[at..].eq_ignore_ascii_case(b".taz") {
        n.extend_from_slice(b".tar");
    }
    Some(os_from_bytes(&n).into())
}

/// `name` with its last part replaced by a name from inside the file (`-N`). `None` when that
/// is not the name of a file: empty, `.` or `..`. The caller has cut off its directories.
pub fn stored(name: &Path, inside: &[u8]) -> Option<PathBuf> {
    if matches!(inside, b"" | b"." | b"..") {
        return None;
    }
    Some(name.with_file_name(os_from_bytes(inside)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn un(name: &str, own: &str) -> Option<String> {
        unpacked(Path::new(name), OsStr::new(own)).map(|p| p.display().to_string())
    }

    #[test]
    fn suffixes() {
        for (name, own, want) in [
            ("a.gz", ".gz", Some("a")),
            ("d/a.GZ", ".gz", Some("d/a")),
            ("a.tgz", ".gz", Some("a.tar")),
            ("a.TAZ", ".gz", Some("a.tar")),
            ("a-gz", ".gz", Some("a")),
            ("a_z", ".gz", Some("a")),
            ("a.Z", ".gz", Some("a")),
            ("a", ".gz", None),
            (".gz", ".gz", None),
            ("d/.gz", ".gz", None),
            ("a.foo", ".foo", Some("a")),
            ("a.gz", ".foo", Some("a")),
            // `-S z` takes what is left when no longer suffix fits
            ("a.gz", "z", Some("a")),
            ("abcz", "z", Some("abc")),
            ("", ".gz", None),
        ] {
            assert_eq!(un(name, own).as_deref(), want, "{name} -S {own}");
        }
    }

    #[test]
    fn stored_names() {
        let n = |s: &str| stored(Path::new("d/a"), s.as_bytes());
        assert_eq!(n("b"), Some("d/b".into()));
        for bad in ["", ".", ".."] {
            assert_eq!(n(bad), None, "{bad:?}");
        }
        assert_eq!(stored(Path::new("a"), b"b"), Some("b".into()));
    }
}
