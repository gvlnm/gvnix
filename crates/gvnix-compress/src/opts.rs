//! glibc's `getopt_long` loop over the applet's own option table.
//!
//! The core has already refused what the table does not know (04 §8), so this only has to
//! give the options back in the order they were typed: `-q -v` is not `-v -q`.

use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

/// An option as typed: its letter, or its full long name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Name {
    Short(char),
    Long(String),
}

/// One option and its value.
pub type Given = (Name, Option<OsString>);

/// What the loop read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replay {
    pub options: Vec<Given>,
    pub operands: Vec<OsString>,
    /// getopt's own message, when it stopped at an option it does not know. Only the words of
    /// an environment variable (`GZIP`) can get here.
    pub error: Option<String>,
    /// The words had a `--`.
    pub dashes: bool,
}

/// `s` from byte `at` on; `at` follows an ASCII character, so the rest is whole.
fn tail(s: &OsStr, at: usize) -> OsString {
    os_from_bytes(&s.as_encoded_bytes()[at..])
}

/// A name from its bytes. `b` is a whole name or one cut next to an ASCII character.
#[cfg(unix)]
pub fn os_from_bytes(b: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStrExt as _;
    OsStr::from_bytes(b).to_os_string()
}

/// A name from its bytes: a stored name that is not UTF-8 is read as Latin-1, as the format
/// (RFC 1952) says it is.
#[cfg(not(unix))]
pub fn os_from_bytes(b: &[u8]) -> OsString {
    match std::str::from_utf8(b) {
        Ok(s) => s.into(),
        Err(_) => b.iter().map(|&c| c as char).collect::<String>().into(),
    }
}

/// Reads `args` as `getopt_long` does, operands and options in any order.
pub fn replay(args: &[OsString], table: &OptTable) -> Replay {
    let mut r = Replay::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let b = a.as_encoded_bytes();
        if b == b"--" {
            r.dashes = true;
            r.operands.extend(it.cloned());
            break;
        }
        if let Some(long) = b.strip_prefix(b"--") {
            let eq = memchr::memchr(b'=', long);
            let typed = String::from_utf8_lossy(&long[..eq.unwrap_or(long.len())]);
            let (name, kind) = match table.lookup_long(&typed) {
                LongMatch::Found(n, k) => (n, k),
                LongMatch::Ambiguous(c) => {
                    let list: Vec<String> = c.iter().map(|n| format!("'--{n}'")).collect();
                    r.error = Some(format!(
                        "option '--{typed}' is ambiguous; possibilities: {}",
                        list.join(" ")
                    ));
                    break;
                }
                LongMatch::None => {
                    r.error = Some(format!("unrecognized option '--{typed}'"));
                    break;
                }
            };
            let inline = eq.map(|i| tail(a, 2 + i + 1));
            let value = match (kind, inline) {
                (ValueKind::None, Some(_)) => {
                    r.error = Some(format!("option '--{name}' doesn't allow an argument"));
                    break;
                }
                (ValueKind::Required, None) => match it.next() {
                    Some(v) => Some(v.clone()),
                    None => {
                        r.error = Some(format!("option '--{name}' requires an argument"));
                        break;
                    }
                },
                (_, v) => v,
            };
            r.options.push((Name::Long(name), value));
            continue;
        }
        if b.len() < 2 || b[0] != b'-' {
            r.operands.push(a.clone());
            continue;
        }
        let mut k = 1;
        while k < b.len() {
            let c = b[k] as char;
            k += 1;
            let value = match table.short(c) {
                None => {
                    r.error = Some(format!("invalid option -- '{c}'"));
                    return r;
                }
                Some(ValueKind::None) => None,
                Some(_) if k < b.len() => {
                    let v = tail(a, k);
                    k = b.len();
                    Some(v)
                }
                Some(ValueKind::Optional) => None,
                Some(ValueKind::Required) => match it.next() {
                    Some(v) => Some(v.clone()),
                    None => {
                        r.error = Some(format!("option requires an argument -- '{c}'"));
                        return r;
                    }
                },
            };
            r.options.push((Name::Short(c), value));
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> OptTable {
        OptTable::new(
            &clap::Command::new("t")
                .infer_long_args(true)
                .arg(
                    Arg::new("q")
                        .short('q')
                        .long("quiet")
                        .action(ArgAction::SetTrue),
                )
                .arg(
                    Arg::new("v")
                        .short('v')
                        .long("verbose")
                        .action(ArgAction::SetTrue),
                )
                .arg(
                    Arg::new("S")
                        .short('S')
                        .long("suffix")
                        .action(ArgAction::Set),
                )
                .arg(Arg::new("f").num_args(0..)),
        )
    }

    fn go(args: &[&str]) -> Replay {
        let v: Vec<OsString> = args.iter().map(OsString::from).collect();
        replay(&v, &table())
    }

    #[test]
    fn the_typed_order_is_kept() {
        let r = go(&[
            "a",
            "-qv",
            "--verb",
            "-",
            "-S.x",
            "--suffix=.y",
            "-S",
            "-z",
            "--",
            "-q",
        ]);
        let s = |c| Name::Short(c);
        assert_eq!(
            r.options,
            vec![
                (s('q'), None),
                (s('v'), None),
                (Name::Long("verbose".into()), None),
                (s('S'), Some(".x".into())),
                (Name::Long("suffix".into()), Some(".y".into())),
                (s('S'), Some("-z".into())),
            ]
        );
        assert_eq!(r.operands, ["a", "-", "-q"]);
        assert!(r.dashes && r.error.is_none());
    }

    #[test]
    fn errors_are_getopts() {
        for (args, want) in [
            (&["-x"][..], "invalid option -- 'x'"),
            (&["--foo"], "unrecognized option '--foo'"),
            (&["-S"], "option requires an argument -- 'S'"),
            (&["--suffix"], "option '--suffix' requires an argument"),
            (&["--quiet=1"], "option '--quiet' doesn't allow an argument"),
        ] {
            assert_eq!(go(args).error.as_deref(), Some(want));
        }
    }
}
