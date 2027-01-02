//! Info-ZIP's way of reading a command line, which is not `getopt`'s: options of two letters
//! (`-nw`), and values that go on up to the next option (`-x a b c`).

use gvnix_applet_api::prelude::clap::{self, Arg, ArgAction, ValueHint};
use gvnix_applet_api::prelude::*;
use gvnix_compress::opts::os_from_bytes;

/// What follows an option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Takes {
    Nothing,
    One,
    /// Everything up to the next option or `@`.
    List,
}

#[derive(Debug)]
pub(super) struct Spec {
    pub short: &'static str,
    pub long: &'static str,
    pub takes: Takes,
    /// `None`: known and refused.
    pub help: Option<&'static str>,
}

/// An option that does something.
pub(super) const fn yes(
    short: &'static str,
    long: &'static str,
    takes: Takes,
    help: &'static str,
) -> Spec {
    Spec {
        short,
        long,
        takes,
        help: Some(help),
    }
}

/// An option of the original that is refused by its name.
pub(super) const fn no(short: &'static str, long: &'static str, takes: Takes) -> Spec {
    Spec {
        short,
        long,
        takes,
        help: None,
    }
}

impl Spec {
    /// The name for messages.
    pub fn name(&self) -> String {
        if self.short.is_empty() {
            format!("--{}", self.long)
        } else {
            format!("-{}", self.short)
        }
    }
}

#[derive(Debug)]
pub(super) enum Word {
    /// The option and its values.
    Option(&'static Spec, Vec<OsString>),
    Name(OsString),
}

/// What cannot be read.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Wrong {
    Short(String),
    Long(String),
    Several(String),
    NoValue(String),
    Value(String),
}

impl Wrong {
    pub fn text(&self) -> String {
        match self {
            Wrong::Short(s) => format!("short option '{s}' not supported"),
            Wrong::Long(s) => format!("long option '{s}' not supported"),
            Wrong::Several(s) => format!("long option '{s}' matches more than one option"),
            Wrong::NoValue(s) => format!("option {s} requires a value"),
            Wrong::Value(s) => format!("option {s} does not allow a value"),
        }
    }
}

fn text(b: &[u8]) -> String {
    super::text::string(&super::text::shown(b))
}

/// The options and names of a command line in the order they were typed.
pub(super) fn read(args: &[OsString], specs: &'static [Spec]) -> Result<Vec<Word>, Wrong> {
    let mut words = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let b = args[i].as_encoded_bytes();
        i += 1;
        if b == b"--" {
            words.extend(args[i..].iter().cloned().map(Word::Name));
            break;
        }
        if b == b"-" || !b.starts_with(b"-") {
            words.push(Word::Name(args[i - 1].clone()));
            continue;
        }
        if let Some(l) = b.strip_prefix(b"--") {
            let eq = memchr::memchr(b'=', l);
            let (name, value) = (&l[..eq.unwrap_or(l.len())], eq.map(|e| &l[e + 1..]));
            let exact = specs.iter().find(|s| s.long.as_bytes() == name);
            let mut fits = specs.iter().filter(|s| s.long.as_bytes().starts_with(name));
            let s = match (exact, fits.next(), fits.next()) {
                (Some(s), ..) | (None, Some(s), None) => s,
                (None, None, _) => return Err(Wrong::Long(text(name))),
                _ => return Err(Wrong::Several(text(name))),
            };
            if s.takes == Takes::Nothing && value.is_some() {
                return Err(Wrong::Value(format!("--{}", s.long)));
            }
            words.push(Word::Option(s, values(s, value, args, &mut i)?));
            continue;
        }
        let mut at = 1;
        while at < b.len() {
            let fits = |n: usize| {
                let typed = b.get(at..at + n)?;
                specs.iter().find(|s| s.short.as_bytes() == typed)
            };
            let Some(s) = fits(2).or_else(|| fits(1)) else {
                let n =
                    (1..=4).find(|n| std::str::from_utf8(&b[at..(at + n).min(b.len())]).is_ok());
                return Err(Wrong::Short(text(
                    &b[at..(at + n.unwrap_or(1)).min(b.len())],
                )));
            };
            at += s.short.len();
            if s.takes == Takes::Nothing {
                words.push(Word::Option(s, Vec::new()));
                continue;
            }
            let rest = &b[at..];
            let rest = rest.strip_prefix(b"=").unwrap_or(rest);
            let value = (at < b.len()).then_some(rest);
            words.push(Word::Option(s, values(s, value, args, &mut i)?));
            break;
        }
    }
    Ok(words)
}

/// The values of `s`: `first` was attached to it.
fn values(
    s: &Spec,
    first: Option<&[u8]>,
    args: &[OsString],
    i: &mut usize,
) -> Result<Vec<OsString>, Wrong> {
    let mut v: Vec<OsString> = first.map(os_from_bytes).into_iter().collect();
    match s.takes {
        Takes::Nothing => {}
        Takes::One => {
            if v.is_empty() {
                v.push(
                    args.get(*i)
                        .ok_or_else(|| Wrong::NoValue(s.name()))?
                        .clone(),
                );
                *i += 1;
            }
        }
        Takes::List => {
            while let Some(a) = args.get(*i) {
                let b = a.as_encoded_bytes();
                if b == b"@" {
                    *i += 1;
                    break;
                }
                if b.len() > 1 && b.starts_with(b"-") {
                    break;
                }
                v.push(a.clone());
                *i += 1;
            }
            if v.is_empty() {
                return Err(Wrong::NoValue(s.name()));
            }
        }
    }
    Ok(v)
}

/// The command as the core sees it: the options for the help and for completion, and a place
/// for everything else, since the command line is read by [`read`].
pub(super) fn command(
    name: &'static str,
    version: &'static str,
    about: &'static str,
    specs: &'static [Spec],
) -> clap::Command {
    let mut c = clap::Command::new(name)
        .version(version)
        .about(about)
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true);
    let mut used = std::collections::BTreeSet::new();
    for s in specs {
        let id = if s.long.is_empty() { s.short } else { s.long };
        let mut a = Arg::new(id);
        if s.long == "help" {
            a = a.action(ArgAction::Help);
        } else if s.long == "version" {
            a = a.action(ArgAction::Version);
        } else if s.takes == Takes::Nothing {
            a = a.action(ArgAction::SetTrue);
        } else {
            a = a
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(clap::value_parser!(OsString));
            if s.long == "directory" {
                a = a.value_hint(ValueHint::DirPath);
            }
        }
        let mut letters = s.short.chars();
        if s.long == "help" {
            // `-Zh` is something else, so only the applet can tell; `--help` is the core's
            used.insert('h');
            c = c.arg(
                Arg::new("h")
                    .short('h')
                    .action(ArgAction::SetTrue)
                    .help("the same as --help"),
            );
        } else if let (Some(l), None) = (letters.next(), letters.next())
            && used.insert(l)
        {
            a = a.short(l);
        }
        if !s.long.is_empty() {
            a = a.long(s.long);
        }
        a = match s.help {
            Some(h) => a.help(h),
            None => a.help("not supported by gvnix yet").hide(true),
        };
        c = c.arg(a);
    }
    c.arg(
        Arg::new("args")
            .hide(true)
            .num_args(0..)
            .allow_hyphen_values(true)
            .trailing_var_arg(true)
            .value_hint(ValueHint::AnyPath)
            .value_parser(clap::value_parser!(OsString)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    static SPECS: [Spec; 7] = [
        yes("r", "recurse", Takes::Nothing, ""),
        yes("q", "quiet", Takes::Nothing, ""),
        yes("nw", "no-wild", Takes::Nothing, ""),
        yes("n", "suffixes", Takes::One, ""),
        yes("x", "exclude", Takes::List, ""),
        no("e", "encrypt", Takes::Nothing),
        no("", "exact", Takes::Nothing),
    ];

    fn words(args: &[&str]) -> Result<Vec<String>, Wrong> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        Ok(read(&args, &SPECS)?
            .iter()
            .map(|w| match w {
                Word::Name(n) => n.to_string_lossy().into_owned(), // lint: allow(lossy) test
                Word::Option(s, v) => format!("{}{v:?}", s.name()),
            })
            .collect())
    }

    #[test]
    fn options_in_their_order() {
        assert_eq!(
            words(&["-rq", "a", "-"]).unwrap(),
            ["-r[]", "-q[]", "a", "-"]
        );
        assert_eq!(words(&["-rnw"]).unwrap(), ["-r[]", "-nw[]"]);
        assert_eq!(
            words(&["-n.gz", "-n", "-r"]).unwrap(),
            [r#"-n[".gz"]"#, r#"-n["-r"]"#]
        );
        assert_eq!(
            words(&["-x", "a", "b", "@", "c"]).unwrap(),
            [r#"-x["a", "b"]"#, "c"]
        );
        assert_eq!(
            words(&["-xa", "b", "-r", "c"]).unwrap(),
            [r#"-x["a", "b"]"#, "-r[]", "c"]
        );
        assert_eq!(words(&["--excl=a", "b"]).unwrap(), [r#"-x["a", "b"]"#]);
        assert_eq!(words(&["--", "-r"]).unwrap(), ["-r"]);
    }

    #[test]
    fn what_cannot_be_read() {
        assert_eq!(words(&["-rY"]), Err(Wrong::Short("Y".into())));
        assert_eq!(words(&["-ä"]), Err(Wrong::Short("ä".into())));
        assert_eq!(words(&["--foo"]), Err(Wrong::Long("foo".into())));
        assert_eq!(words(&["--e"]), Err(Wrong::Several("e".into())));
        assert_eq!(words(&["-x"]), Err(Wrong::NoValue("-x".into())));
        assert_eq!(words(&["-x", "-r"]), Err(Wrong::NoValue("-x".into())));
        assert_eq!(words(&["--quiet=1"]), Err(Wrong::Value("--quiet".into())));
    }
}
