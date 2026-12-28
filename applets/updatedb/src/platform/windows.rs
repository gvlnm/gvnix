//! Byte strings back to `OsString`/`OsStr`. The bytes are pieces of
//! `OsStr::as_encoded_bytes` cut at ASCII `\\`; without a byte API they go through UTF-8
//! (lossy only for names that are not Unicode).

use std::ffi::OsString;

/// `b` as an `OsString`.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned()) // lint: allow(lossy) no byte API here
}

/// `b` as an `OsStr` (an owned copy here: no byte API).
pub fn os_ref(b: &[u8]) -> std::borrow::Cow<'_, std::ffi::OsStr> {
    std::borrow::Cow::Owned(os_from_bytes(b))
}

/// What stands between the parts of a path.
pub const SEP: u8 = b'\\';

/// The root of the walk as its rows begin: `C:\Users`, not the `\\?\C:\Users` that Windows
/// answers, which no other program takes from a list.
pub fn root_bytes(p: &std::path::Path) -> Vec<u8> {
    plain(p.as_os_str().as_encoded_bytes())
}

fn plain(b: &[u8]) -> Vec<u8> {
    if let Some(share) = b.strip_prefix(br"\\?\UNC\") {
        return [br"\\", share].concat();
    }
    match b.strip_prefix(br"\\?\") {
        Some(rest) if rest.get(1) == Some(&b':') => rest.to_vec(),
        _ => b.to_vec(),
    }
}

/// Whether two paths name the same directory: either slash, in any case, with or without one at
/// the end.
pub fn same_path(a: &[u8], b: &[u8]) -> bool {
    let form = |p: &[u8]| {
        let mut v: Vec<u8> = p
            .iter()
            .map(|c| {
                if *c == b'/' {
                    b'\\'
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        while v.len() > 1 && v.last() == Some(&b'\\') {
            v.pop();
        }
        v
    };
    form(a) == form(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_as_people_write_them() {
        assert_eq!(plain(br"\\?\C:\"), br"C:\");
        assert_eq!(plain(br"\\?\UNC\s\d"), br"\\s\d");
        assert_eq!(plain(br"D:\x"), br"D:\x");
        assert!(same_path(br"C:\Users", b"c:/users/"));
        assert!(!same_path(br"C:\Users", br"C:\Users\a"));
    }
}
