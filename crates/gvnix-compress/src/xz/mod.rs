//! `xz`, `unxz` and `xzcat`, as xz 5.4.5.
//!
//! An applet declares a [`Program`] and passes its calls on: [`command`], [`parse`],
//! [`actions`], [`describe`], [`run`], [`formatter`], [`usage_hint`].

mod args;
mod codec;
mod index;
mod list;
mod run;

pub use crate::program::Program;
pub use args::{Format, Limit, Mode, Show, Threads, XzArgs, command, parse, usage_hint};
pub use codec::{Decoder, Fail, Settings, Sizes, Unpack, encode, preset};
pub use index::{Info, info};
pub use list::{describe, formatter};
pub use lzma_rust2::CheckType;
pub use run::run;

use crate::opts::os_from_bytes;
use crate::program::Plan;
use gvnix_applet_api::prelude::*;

/// The known suffixes, and what takes their place.
const SUFFIXES: [(&str, &str); 5] = [
    (".xz", ""),
    (".txz", ".tar"),
    (".lzma", ""),
    (".tlz", ".tar"),
    (".lz", ""),
];

/// `name` without `suffix`. There must be something before it.
fn without<'a>(name: &'a [u8], suffix: &[u8]) -> Option<&'a [u8]> {
    let sep = |b: &u8| *b == b'/' || (cfg!(windows) && matches!(b, b'\\' | b':'));
    name.strip_suffix(suffix)
        .filter(|n| n.last().is_some_and(|b| !sep(b)))
}

/// The name of the packed file, or the suffix the file has already.
pub fn packed(name: &Path, a: &XzArgs) -> Result<PathBuf, OsString> {
    let b = name.as_os_str().as_encoded_bytes();
    let known: &[&str] = match a.format {
        Format::Lzma => &[".lzma", ".tlz"],
        _ => &[".xz", ".txz"],
    };
    let own = a.suffix.as_deref();
    if let Some(s) = known
        .iter()
        .map(OsStr::new)
        .chain(own)
        .find(|s| without(b, s.as_encoded_bytes()).is_some())
    {
        return Err(s.to_os_string());
    }
    let mut n = name.as_os_str().to_os_string();
    n.push(own.unwrap_or(OsStr::new(known[0])));
    Ok(n.into())
}

/// The name of the unpacked file; `None`: the suffix is unknown.
pub fn unpacked(name: &Path, a: &XzArgs) -> Option<PathBuf> {
    let b = name.as_os_str().as_encoded_bytes();
    let (n, new) = SUFFIXES
        .iter()
        .find_map(|(s, new)| Some((without(b, s.as_bytes())?, *new)))
        .or_else(|| Some((without(b, a.suffix.as_deref()?.as_encoded_bytes())?, "")))?;
    Some(os_from_bytes(&[n, new.as_bytes()].concat()).into())
}

/// The actions of an invocation (the cards' §5).
pub fn actions(p: &Program, a: &XzArgs) -> Vec<Action> {
    Plan {
        operands: &a.operands,
        recursive: false,
        in_place: matches!(a.mode, Mode::Pack | Mode::Unpack) && !a.to_stdout && a.show.is_none(),
        keep: a.keep,
        force: a.force,
    }
    .actions(p, |o| match a.mode {
        Mode::Pack => packed(Path::new(o), a).map_or_else(|_| o.clone(), Into::into),
        _ => unpacked(Path::new(o), a).map_or_else(|| o.clone(), Into::into),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> XzArgs {
        let p = Program {
            name: "xz",
            decompress: false,
            to_stdout: false,
            help: "",
            version: String::new,
            actions: ["r", "w", "d", "o"],
        };
        let c = ParseCtx {
            args: words.iter().map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        parse(&p, &c).unwrap()
    }

    #[test]
    fn names() {
        let plain = args(&["-d"]);
        let own = args(&["-d", "-S", ".q"]);
        for (n, a, want) in [
            ("a.xz", &plain, Some("a")),
            ("d/a.txz", &plain, Some("d/a.tar")),
            ("a.tlz", &plain, Some("a.tar")),
            ("a.lzma", &plain, Some("a")),
            (".xz", &plain, None),
            ("d/.xz", &plain, None),
            ("a.q", &plain, None),
            ("a.q", &own, Some("a")),
            ("a.xz", &own, Some("a")),
            (".q", &own, None),
        ] {
            let got = unpacked(Path::new(n), a);
            assert_eq!(got.as_deref(), want.map(Path::new), "{n}");
        }
        let old = args(&["-Flzma"]);
        for (n, a, want) in [
            ("a", &plain, Ok("a.xz")),
            ("a.lzma", &plain, Ok("a.lzma.xz")),
            ("a.txz", &plain, Err(".txz")),
            (".xz", &plain, Ok(".xz.xz")),
            ("a", &own, Ok("a.q")),
            ("a.q", &own, Err(".q")),
            ("a", &old, Ok("a.lzma")),
            ("a.xz", &old, Ok("a.xz.lzma")),
        ] {
            let got = packed(Path::new(n), a);
            assert_eq!(got, want.map(PathBuf::from).map_err(OsString::from), "{n}");
        }
    }
}
