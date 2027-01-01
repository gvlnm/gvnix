//! `bzip2`, `bunzip2` and `bzcat`, as bzip2 1.0.8.
//!
//! An applet declares a [`Program`] and passes its calls on: [`command`], [`parse`],
//! [`actions`], [`run`], [`usage_hint`].

mod args;
mod codec;
mod run;

pub use crate::program::Program;
pub use args::{Bzip2Args, Mode, Show, command, parse, usage_hint};
pub use codec::{Decoded, Encoded, Fail, decode, encode};
pub use run::run;

use crate::opts::os_from_bytes;
use crate::program::Plan;
use gvnix_applet_api::prelude::*;

/// The suffixes, and what takes their place.
const SUFFIXES: [(&str, &str); 4] = [
    (".bz2", ""),
    (".bz", ""),
    (".tbz2", ".tar"),
    (".tbz", ".tar"),
];

/// The suffix of `name` and what replaces it.
pub fn suffix(name: &Path) -> Option<(&'static str, &'static str)> {
    let b = name.as_os_str().as_encoded_bytes();
    SUFFIXES
        .into_iter()
        .find(|(s, _)| b.ends_with(s.as_bytes()))
}

/// The name of the packed file.
pub fn packed(name: &Path) -> PathBuf {
    let mut n = name.as_os_str().to_os_string();
    n.push(".bz2");
    n.into()
}

/// The name of the unpacked file; `NAME.out`, and `false`, when `name` has no suffix.
pub fn unpacked(name: &Path) -> (PathBuf, bool) {
    let b = name.as_os_str().as_encoded_bytes();
    let (len, new, known) = match suffix(name) {
        Some((s, new)) => (b.len() - s.len(), new, true),
        None => (b.len(), ".out", false),
    };
    let mut n = b[..len].to_vec();
    n.extend_from_slice(new.as_bytes());
    (os_from_bytes(&n).into(), known)
}

/// The actions of an invocation (the cards' §5).
pub fn actions(p: &Program, a: &Bzip2Args) -> Vec<Action> {
    Plan {
        operands: &a.operands,
        recursive: false,
        in_place: a.mode != Mode::Test && !a.to_stdout && a.show.is_none(),
        keep: a.keep,
        force: a.force,
    }
    .actions(p, |o| match a.mode {
        Mode::Pack => packed(Path::new(o)).into(),
        _ => unpacked(Path::new(o)).0.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (name, want, known) in [
            ("a.bz2", "a", true),
            ("d/a.bz", "d/a", true),
            ("a.tbz2", "a.tar", true),
            ("a.tbz", "a.tar", true),
            ("a.BZ2", "a.BZ2.out", false),
            ("a", "a.out", false),
            ("", ".out", false),
        ] {
            assert_eq!(unpacked(Path::new(name)), (want.into(), known), "{name}");
        }
        assert_eq!(packed(Path::new("d/a")), Path::new("d/a.bz2"));
    }
}
