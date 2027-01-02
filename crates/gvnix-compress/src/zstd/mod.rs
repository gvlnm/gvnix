//! `zstd`, `unzstd` and `zstdcat`, as zstd 1.5.5.
//!
//! An applet declares a [`Program`] and passes its calls on: [`command`], [`parse`],
//! [`actions`], [`describe`], [`run`], [`formatter`], [`usage_hint`].
//!
//! The codec is the C library: on Linux, and in the macOS and Windows builds with the
//! `desktop` feature. Elsewhere the options and the lists work, packing and unpacking do not.

mod args;
#[cfg(any(target_os = "linux", feature = "desktop"))]
mod codec;
#[cfg(not(any(target_os = "linux", feature = "desktop")))]
#[path = "no_codec.rs"]
mod codec;
mod header;
mod list;
mod run;

pub use crate::program::Program;
pub use args::{Mode, Out, Show, ZstdArgs, command, parse, usage_hint};
pub use codec::{Decoder, Settings, encode};
pub use header::{Info, info};
pub use list::{describe, formatter};
pub use run::run;

use crate::frame::Stop;
use crate::opts::os_from_bytes;
use crate::program::Plan;
use gvnix_applet_api::prelude::*;
use std::io;

/// Why packing or unpacking failed.
#[derive(Debug)]
pub enum Fail {
    /// There is no input at all.
    Empty,
    /// Less than the four bytes that tell the format.
    Short,
    /// No format zstd knows.
    Format,
    /// Another one, which the original can read: `gzip`, `xz/lzma`, `lz4`.
    Foreign(&'static str),
    /// The library's word for it.
    Library(&'static str),
    /// A frame that needs a window of so many bytes, more than the limit.
    Window(u64),
    /// The input ends in the middle.
    Ends,
    /// A file whose size changed while it was read.
    Changed,
    Read(io::Error),
    Stop(Stop),
}

impl From<Stop> for Fail {
    fn from(s: Stop) -> Fail {
        Fail::Stop(s)
    }
}

/// What went in and came out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sizes {
    pub packed: u64,
    pub size: u64,
    /// The input, or its end, was not packed and was copied: it does not count as unpacked.
    pub copied: bool,
}

/// How to unpack.
#[derive(Clone, Copy, Debug)]
pub struct Unpack {
    /// The largest window, in bytes.
    pub limit: u64,
    /// What is of no known format is copied.
    pub copy: bool,
}

/// The name of the packed file.
pub fn packed(name: &Path) -> PathBuf {
    let mut n = name.as_os_str().to_os_string();
    n.push(".zst");
    n.into()
}

/// The name of the unpacked file; `None`: the suffix is unknown.
pub fn unpacked(name: &Path) -> Option<PathBuf> {
    let b = name.as_os_str().as_encoded_bytes();
    let sep = |b: &u8| *b == b'/' || (cfg!(windows) && matches!(b, b'\\' | b':'));
    [(".zst", ""), (".tzst", ".tar"), (".zstd", "")]
        .iter()
        .find_map(|(s, new)| {
            let n = b.strip_suffix(s.as_bytes())?;
            n.last()
                .is_some_and(|b| !sep(b))
                .then(|| os_from_bytes(&[n, new.as_bytes()].concat()).into())
        })
}

/// The actions of an invocation (the cards' §5).
pub fn actions(p: &Program, a: &ZstdArgs) -> Vec<Action> {
    let works = matches!(a.mode, Mode::Pack | Mode::Unpack) && a.show.is_none();
    let plan = Plan {
        operands: &a.operands,
        recursive: a.recursive,
        in_place: works && a.out == Out::Beside,
        keep: !a.remove,
        force: a.force,
    };
    let mut v = plan.actions(p, |o| match a.mode {
        Mode::Pack => packed(Path::new(o)).into(),
        _ => unpacked(Path::new(o)).map_or_else(|| o.clone(), Into::into),
    });
    if let (true, Out::File(f)) = (works, &a.out) {
        let [_, write, remove, overwrite] = p.actions;
        v.push(Action::new(write).paths(std::slice::from_ref(f)));
        if let (true, [o]) = (a.remove, &a.operands[..])
            && o != "-"
        {
            v.push(Action::new(remove).paths(std::slice::from_ref(o)));
        }
        if a.force {
            v.push(Action::new(overwrite).paths(std::slice::from_ref(f)));
        }
    }
    v
}

/// A size as the messages have it: the number, and the unit with a space before it
/// (`UTIL_makeHumanReadableSize`). `all`: every digit, as with `-vv`.
pub(crate) fn human(n: u64, all: bool) -> (String, &'static str) {
    if all && n < 1 << 53 {
        return (n.to_string(), " B");
    }
    let (shift, unit) = [
        (60, " EiB"),
        (50, " PiB"),
        (40, " TiB"),
        (30, " GiB"),
        (20, " MiB"),
        (10, " KiB"),
        (0, " B"),
    ]
    .into_iter()
    .find(|(s, _)| n >> s > 0)
    .unwrap_or((0, " B"));
    let v = n as f64 / (1u64 << shift) as f64;
    let digits = match v {
        v if v >= 100.0 || v as u64 == n => 0,
        v if v >= 10.0 => 1,
        v if v > 1.0 => 2,
        _ => 3,
    };
    (format!("{v:.digits$}"), unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (n, want) in [
            ("a.zst", Some("a")),
            ("d/a.tzst", Some("d/a.tar")),
            ("a.zstd", Some("a")),
            ("a.b.zst", Some("a.b")),
            (".zst", None),
            ("d/.zst", None),
            ("a.gz", None),
            ("a", None),
        ] {
            let got = unpacked(Path::new(n));
            assert_eq!(got.as_deref(), want.map(Path::new), "{n}");
        }
        assert_eq!(packed(Path::new("a.zst")), Path::new("a.zst.zst"));
    }

    #[test]
    fn sizes() {
        for (n, want) in [
            (0, "0 B"),
            (999, "999 B"),
            (1023, "1023 B"),
            (1024, "1.000 KiB"),
            (1536, "1.50 KiB"),
            (20 << 10, "20.0 KiB"),
            (200 << 20, "200 MiB"),
            (3 << 60, "3.00 EiB"),
        ] {
            let (v, u) = human(n, false);
            assert_eq!(v + u, want);
        }
        assert_eq!(human(1536, true).0, "1536");
    }
}
