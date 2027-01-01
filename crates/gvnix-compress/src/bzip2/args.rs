//! bzip2's options (`bzip2.c`, `main`): those of the variables `BZIP2` and `BZIP`, then those
//! typed; first all the letters, then all the long names.

use super::Program;
use gvnix_applet_api::getopt::{LongMatch, OptTable};
use gvnix_applet_api::prelude::*;

/// What is printed instead of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Help,
    Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Pack,
    Unpack,
    Test,
}

#[derive(Clone, Debug)]
pub struct Bzip2Args {
    pub show: Option<Show>,
    pub mode: Mode,
    pub to_stdout: bool,
    pub force: bool,
    pub keep: bool,
    pub small: bool,
    pub quiet: bool,
    pub verbose: bool,
    /// The block size in 100 kB.
    pub level: u8,
    /// How soon the slower sort takes over (`--exponential`).
    pub work: u32,
    pub operands: Vec<OsString>,
    /// Lines for stderr before the work starts.
    pub warnings: Vec<String>,
    pub stdin_tty: bool,
    pub stdout_tty: bool,
}

const OPTIONS: [(&str, char, &str); 12] = [
    ("help", 'h', "print this message"),
    ("decompress", 'd', "force decompression"),
    ("compress", 'z', "force compression"),
    ("keep", 'k', "keep (don't delete) input files"),
    ("force", 'f', "overwrite existing output files"),
    ("test", 't', "test compressed file integrity"),
    ("stdout", 'c', "output to standard out"),
    ("quiet", 'q', "suppress noncritical error messages"),
    ("verbose", 'v', "be verbose"),
    ("license", 'L', "display software version & license"),
    ("version", 'V', "display software version & license"),
    ("small", 's', "use less memory (at most 2500k)"),
];

/// The options, in the order of `bzip2 --help`.
pub fn command(p: &Program) -> clap::Command {
    let flag = |id: &'static str| Arg::new(id).action(ArgAction::Count);
    let mut c = clap::Command::new(p.name)
        .about(match (p.decompress, p.to_stdout) {
            (false, _) => "A block-sorting file compressor: packs or unpacks files in place.",
            (_, false) => "Unpacks files packed by bzip2, in place.",
            _ => "Unpacks files packed by bzip2 to the standard output.",
        })
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true);
    for (long, short, help) in OPTIONS {
        c = c.arg(flag(long).short(short).long(long).help(help));
    }
    c = c
        .arg(flag("1").short('1').long("fast").help("blocks of 100k"))
        .arg(
            flag("9")
                .short('9')
                .long("best")
                .help("blocks of 900k (the default)"),
        );
    for (id, n) in [
        ("2", '2'),
        ("3", '3'),
        ("4", '4'),
        ("5", '5'),
        ("6", '6'),
        ("7", '7'),
        ("8", '8'),
    ] {
        c = c.arg(flag(id).short(n).help("block size").hide(true));
    }
    for id in ["exponential", "repetitive-best", "repetitive-fast"] {
        c = c.arg(flag(id).long(id).help("of old versions").hide(true));
    }
    c.arg(
        Arg::new("file")
            .num_args(0..)
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .value_hint(clap::ValueHint::FilePath),
    )
}

/// The text after an option error, and that of `--help`.
pub fn usage_hint(name: &str) -> String {
    format!(
        "bzip2, a block-sorting file compressor.  Version 1.0.8, 13-Jul-2019.

   usage: {name} [flags and input files in any order]

   -h --help           print this message
   -d --decompress     force decompression
   -z --compress       force compression
   -k --keep           keep (don't delete) input files
   -f --force          overwrite existing output files
   -t --test           test compressed file integrity
   -c --stdout         output to standard out
   -q --quiet          suppress noncritical error messages
   -v --verbose        be verbose (a 2nd -v gives more)
   -L --license        display software version & license
   -V --version        display software version & license
   -s --small          use less memory (at most 2500k)
   -1 .. -9            set block size to 100k .. 900k
   --fast              alias for -1
   --best              alias for -9

   If invoked as `bzip2', default action is to compress.
              as `bunzip2',  default action is to decompress.
              as `bzcat', default action is to decompress to stdout.

   If no file names are given, bzip2 compresses or decompresses
   from standard input to standard output.  You can combine
   short flags, so `-v -4' means the same as -v4 or -4v, &c.

"
    )
}

fn bad_flag(name: &str, flag: &OsStr) -> UsageError {
    UsageError::raw(
        format!(
            "{name}: Bad flag `{}'\n{}",
            flag.display(),
            usage_hint(name)
        ),
        1,
    )
}

pub fn parse(p: &Program, c: &ParseCtx) -> Result<Bzip2Args, UsageError> {
    let mut words: Vec<OsString> = Vec::new();
    for v in ["BZIP2", "BZIP"] {
        if let Some(v) = c.env.get(OsStr::new(v)) {
            words.extend(
                v.as_encoded_bytes()
                    .split(u8::is_ascii_whitespace)
                    .filter(|w| !w.is_empty())
                    .map(crate::opts::os_from_bytes),
            );
        }
    }
    words.extend_from_slice(&c.args);
    // after the first `--` everything is a file, `-x` and `-` too; before it `-` is nothing
    let end = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let is_flag = |w: &&OsString| w.as_encoded_bytes().starts_with(b"-");
    let files = words[..end].iter().filter(|w| !is_flag(w));
    let operands = files.chain(words[end..].iter().skip(1)).cloned().collect();
    let (long, short): (Vec<&OsString>, Vec<&OsString>) = words[..end]
        .iter()
        .filter(is_flag)
        .partition(|w| w.as_encoded_bytes().starts_with(b"--"));

    let mut a = Bzip2Args {
        show: None,
        mode: if p.decompress {
            Mode::Unpack
        } else {
            Mode::Pack
        },
        to_stdout: p.to_stdout,
        force: false,
        keep: false,
        small: false,
        quiet: false,
        verbose: false,
        level: 9,
        work: 30,
        operands,
        warnings: Vec::new(),
        stdin_tty: c.stdin_tty,
        stdout_tty: c.stdout_tty,
    };
    for w in short {
        for &b in &w.as_encoded_bytes()[1..] {
            match b {
                b'1'..=b'9' => a.level = b - b'0',
                _ => {
                    let (name, ..) = OPTIONS
                        .iter()
                        .find(|(_, s, _)| *s == b as char)
                        .ok_or_else(|| bad_flag(p.name, w))?;
                    if let Some(s) = a.take(name) {
                        a.show = Some(s);
                        return Ok(a);
                    }
                }
            }
        }
    }
    let table = OptTable::new(&command(p));
    for w in long {
        let typed = String::from_utf8_lossy(&w.as_encoded_bytes()[2..]);
        let LongMatch::Found(name, _) = table.lookup_long(&typed) else {
            return Err(bad_flag(p.name, w));
        };
        match name.as_str() {
            "fast" => a.level = 1,
            "best" => a.level = 9,
            "exponential" => a.work = 1,
            "repetitive-best" | "repetitive-fast" => a
                .warnings
                .push(format!("--{name} is redundant in versions 0.9.5 and above")),
            _ => {
                if let Some(s) = a.take(&name) {
                    a.show = Some(s);
                    return Ok(a);
                }
            }
        }
    }
    if a.mode == Mode::Test && a.to_stdout {
        // `bzcat -t` without a file only tests its input, as the original
        if !a.operands.is_empty() || !p.to_stdout {
            return Err(UsageError::raw(
                format!("{}: -c and -t cannot be used together.\n", p.name),
                1,
            ));
        }
        a.to_stdout = false;
    }
    if a.mode == Mode::Pack && a.small {
        a.level = a.level.min(2);
    }
    Ok(a)
}

impl Bzip2Args {
    /// One option of [`OPTIONS`]. Something to show ends the command.
    fn take(&mut self, name: &str) -> Option<Show> {
        match name {
            "stdout" => self.to_stdout = true,
            "decompress" => self.mode = Mode::Unpack,
            "compress" => self.mode = Mode::Pack,
            "test" => self.mode = Mode::Test,
            "force" => self.force = true,
            "keep" => self.keep = true,
            "small" => self.small = true,
            "quiet" => self.quiet = true,
            "verbose" => self.verbose = true,
            "help" => return Some(Show::Help),
            _ => return Some(Show::Version),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn program(name: &'static str, decompress: bool, to_stdout: bool) -> Program {
        Program {
            name,
            decompress,
            to_stdout,
            help: "",
            version: String::new,
            actions: ["r", "w", "d", "o"],
        }
    }
    const BZIP2: Program = program("bzip2", false, false);
    const BZCAT: Program = program("bzcat", true, true);

    fn go(p: &Program, args: &[&str], var: Option<&str>) -> Result<Bzip2Args, UsageError> {
        let mut c = ParseCtx {
            args: args.iter().map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        if let Some(v) = var {
            c.env.insert("BZIP2".into(), v.into());
        }
        parse(p, &c)
    }

    #[test]
    fn the_command_is_valid() {
        command(&BZIP2).debug_assert();
        command(&BZCAT).debug_assert();
    }

    #[test]
    fn letters_come_before_long_names() {
        let a = go(&BZIP2, &["--fast", "-9", "a", "-kd", "--compress"], None).unwrap();
        assert_eq!((a.level, a.mode, a.keep), (1, Mode::Pack, true));
        assert_eq!(a.operands, ["a"]);
        let a = go(&BZIP2, &["-s", "-5"], None).unwrap();
        assert_eq!(a.level, 2);
    }

    #[test]
    fn a_dash_is_nothing_and_after_two_a_file() {
        let a = go(&BZIP2, &["-", "a", "-q", "--", "-", "-x", "--"], None).unwrap();
        assert_eq!(a.operands, ["a", "-", "-x", "--"]);
        assert!(a.quiet);
        assert!(go(&BZIP2, &["-"], None).unwrap().operands.is_empty());
    }

    #[test]
    fn the_variable_is_read_first_files_too() {
        let a = go(&BZIP2, &["-3", "b"], Some(" -v  -1\ta ")).unwrap();
        assert_eq!((a.level, a.verbose), (3, true));
        assert_eq!(a.operands, ["a", "b"]);
        let e = go(&BZIP2, &[], Some("-x")).unwrap_err();
        assert!(e.to_string().contains("Bad flag `-x'"), "{e}");
        assert!(go(&BZIP2, &[], Some("--nope")).is_err());
    }

    #[test]
    fn test_and_stdout() {
        assert!(go(&BZIP2, &["-tc"], None).is_err());
        assert!(go(&BZCAT, &["-t", "a"], None).is_err());
        let a = go(&BZCAT, &["-t"], None).unwrap();
        assert_eq!((a.mode, a.to_stdout), (Mode::Test, false));
    }

    #[test]
    fn help_ends_it() {
        let a = go(&BZIP2, &["-hx"], None).unwrap();
        assert_eq!(a.show, Some(Show::Help));
        let a = go(&BZIP2, &["--license", "--version"], None).unwrap();
        assert_eq!(a.show, Some(Show::Version));
    }
}
