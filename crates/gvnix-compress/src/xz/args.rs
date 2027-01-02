//! xz's options (`args.c`): those of the variables `XZ_DEFAULTS` and `XZ_OPT`, then those
//! typed. The last one of a kind wins.

use super::Program;
use crate::opts::{Given, Name, os_from_bytes, replay};
use gvnix_applet_api::getopt::OptTable;
use gvnix_applet_api::prelude::*;
use lzma_rust2::CheckType;

/// What is printed instead of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Help,
    LongHelp,
    Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Pack,
    Unpack,
    Test,
    List,
}

/// `--format`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// What the data looks like; `.xz` when packing.
    Auto,
    Xz,
    /// `.lzma`, the older format.
    Lzma,
}

/// `--threads`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Threads {
    /// One, and one block.
    One,
    /// As many as there are processors (`-T0`).
    Auto,
    /// At most so many, working on blocks.
    Blocks(u32),
}

/// `--memlimit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    None,
    Bytes(u64),
    /// Of the machine's memory.
    Percent(u8),
}

/// Errors only, errors and warnings, a line for each file.
pub const ERRORS: u8 = 1;
pub const WARNINGS: u8 = 2;
pub const VERBOSE: u8 = 3;

#[derive(Clone, Debug)]
pub struct XzArgs {
    pub show: Option<Show>,
    pub mode: Mode,
    pub to_stdout: bool,
    pub keep: bool,
    pub force: bool,
    /// Only the first stream of a file.
    pub single: bool,
    pub format: Format,
    pub check: CheckType,
    /// `-S`: another suffix, besides the known ones.
    pub suffix: Option<OsString>,
    pub level: u32,
    pub extreme: bool,
    pub threads: Threads,
    /// Bytes of each block; 0: one block, or as `threads` needs them.
    pub block: u64,
    pub limit_pack: Limit,
    pub limit_unpack: Limit,
    /// Fewer threads and a smaller dictionary rather than an error.
    pub adjust: bool,
    /// 0: nothing; [`ERRORS`], [`WARNINGS`], [`VERBOSE`].
    pub verbosity: u8,
    /// A warning does not change the status.
    pub no_warn: bool,
    pub operands: Vec<OsString>,
    pub stdin_tty: bool,
    pub stdout_tty: bool,
}

const FLAGS: [(&str, Option<char>, &str); 16] = [
    ("compress", Some('z'), "force compression"),
    ("decompress", Some('d'), "force decompression"),
    ("test", Some('t'), "test compressed file integrity"),
    ("list", Some('l'), "list information about .xz files"),
    ("keep", Some('k'), "keep (don't delete) input files"),
    (
        "force",
        Some('f'),
        "force overwrite of output file and (de)compress links",
    ),
    (
        "stdout",
        Some('c'),
        "write to standard output and don't delete input files",
    ),
    (
        "single-stream",
        None,
        "decompress only the first stream, and silently ignore possible remaining input data",
    ),
    (
        "no-sparse",
        None,
        "do not create sparse files when decompressing",
    ),
    (
        "extreme",
        Some('e'),
        "try to improve compression ratio by using more CPU time",
    ),
    (
        "no-adjust",
        None,
        "give an error instead of adjusting the settings to the memory usage limit",
    ),
    (
        "quiet",
        Some('q'),
        "suppress warnings; specify twice to suppress errors too",
    ),
    ("verbose", Some('v'), "be verbose"),
    (
        "no-warn",
        Some('Q'),
        "make warnings not affect the exit status",
    ),
    ("help", Some('h'), "display the short help"),
    ("long-help", Some('H'), "display the long help"),
];

const VALUES: [(&str, Option<char>, &str, &str); 8] = [
    (
        "suffix",
        Some('S'),
        ".SUF",
        "use the suffix `.SUF' on compressed files",
    ),
    (
        "format",
        Some('F'),
        "FMT",
        "file format to encode or decode: auto, xz or lzma",
    ),
    (
        "check",
        Some('C'),
        "CHECK",
        "integrity check type: none, crc32, crc64 (default) or sha256",
    ),
    (
        "threads",
        Some('T'),
        "NUM",
        "use at most NUM threads; the default is 1; 0: as many as processor cores",
    ),
    (
        "block-size",
        None,
        "SIZE",
        "start a new .xz block after every SIZE bytes of input",
    ),
    (
        "memlimit-compress",
        None,
        "LIMIT",
        "memory usage limit for compression: bytes, % of RAM, or 0",
    ),
    (
        "memlimit-decompress",
        None,
        "LIMIT",
        "memory usage limit for decompression",
    ),
    (
        "memlimit",
        Some('M'),
        "LIMIT",
        "memory usage limit for both",
    ),
];

/// Options of the original that are refused (LIMITATIONS).
const REFUSED: [&str; 14] = [
    "ignore-check",
    "block-list",
    "flush-timeout",
    "files",
    "files0",
    "robot",
    "info-memory",
    "lzma1",
    "lzma2",
    "x86",
    "arm",
    "arm64",
    "powerpc",
    "delta",
];
const REFUSED_TOO: [&str; 3] = ["armthumb", "ia64", "sparc"];

/// The options, in the order of `xz --long-help`.
pub fn command(p: &Program) -> clap::Command {
    let flag = |id: &'static str| Arg::new(id).long(id).action(ArgAction::Count);
    let mut c = clap::Command::new(p.name)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true);
    for (long, short, help) in FLAGS {
        let mut a = flag(long).help(help);
        if let Some(s) = short {
            a = a.short(s);
        }
        a = match long {
            "decompress" => a.visible_alias("uncompress"),
            "stdout" => a.visible_alias("to-stdout"),
            _ => a,
        };
        c = c.arg(a);
    }
    for (long, short, name, help) in VALUES {
        let mut a = Arg::new(long)
            .long(long)
            .value_name(name)
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .allow_hyphen_values(true)
            .help(help);
        if let Some(s) = short {
            a = a.short(s);
        }
        a = match long {
            "memlimit" => a.alias("memory"),
            _ => a,
        };
        c = c.arg(a);
    }
    c = c
        .arg(
            Arg::new("memlimit-mt-decompress")
                .long("memlimit-mt-decompress")
                .value_name("LIMIT")
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true)
                .hide(true)
                .help("accepted: unpacking uses one thread"),
        )
        .arg(
            Arg::new("version")
                .long("version")
                .short('V')
                .action(ArgAction::Count)
                .help("display the version number"),
        );
    for (id, short) in DIGITS {
        let a = Arg::new(id)
            .short(short)
            .action(ArgAction::Count)
            .help("compression preset; default is 6");
        c = c.arg(match short {
            '0' => a.long("fast"),
            '9' => a.long("best"),
            _ => a.hide(true),
        });
    }
    for id in REFUSED.into_iter().chain(REFUSED_TOO) {
        let a = Arg::new(id).long(id).hide(true);
        c = c.arg(match id {
            "ignore-check" | "robot" | "info-memory" => a.action(ArgAction::Count),
            "block-list" | "flush-timeout" => a
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
            _ => a
                .action(ArgAction::Append)
                .num_args(0..=1)
                .require_equals(true)
                .value_parser(value_parser!(OsString)),
        });
    }
    c.arg(
        Arg::new("file")
            .num_args(0..)
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .value_hint(clap::ValueHint::FilePath),
    )
}

const DIGITS: [(&str, char); 10] = [
    ("0", '0'),
    ("1", '1'),
    ("2", '2'),
    ("3", '3'),
    ("4", '4'),
    ("5", '5'),
    ("6", '6'),
    ("7", '7'),
    ("8", '8'),
    ("9", '9'),
];

/// The line after an option error.
pub fn usage_hint(name: &str) -> String {
    format!("{name}: Try `{name} --help' for more information.\n")
}

/// The text of `--help`, and of `--long-help`, which has the options gvnix has.
pub fn help(name: &str, long: bool) -> String {
    let l = |s: &'static str| if long { s } else { "" };
    let tail = if long {
        "
  -h, --help          display the short help (lists only the basic options)
  -H, --long-help     display this long help and exit
"
    } else {
        "  -h, --help          display this short help and exit
  -H, --long-help     display the long help (lists also the advanced options)
"
    };
    [
        &format!("Usage: {name} [OPTION]... [FILE]...\n"),
        "Compress or decompress FILEs in the .xz format.\n\n",
        l("Mandatory arguments to long options are mandatory for short options too.\n\n Operation mode:\n\n"),
        "  -z, --compress      force compression
  -d, --decompress    force decompression
  -t, --test          test compressed file integrity
  -l, --list          list information about .xz files
",
        l("\n Operation modifiers:\n\n"),
        "  -k, --keep          keep (don't delete) input files
  -f, --force         force overwrite of output file and (de)compress links
  -c, --stdout        write to standard output and don't delete input files
",
        l("      --single-stream decompress only the first stream, and silently
                      ignore possible remaining input data
      --no-sparse     do not create sparse files when decompressing
  -S, --suffix=.SUF   use the suffix `.SUF' on compressed files

 Basic file format and compression options:

  -F, --format=FMT    file format to encode or decode; possible values are
                      `auto' (default), `xz' and `lzma'
  -C, --check=CHECK   integrity check type: `none' (use with caution),
                      `crc32', `crc64' (default), or `sha256'
"),
        "  -0 ... -9           compression preset; default is 6; take compressor *and*
                      decompressor memory usage into account before using 7-9!
  -e, --extreme       try to improve compression ratio by using more CPU time;
                      does not affect decompressor memory requirements
  -T, --threads=NUM   use at most NUM threads; the default is 1; set to 0
                      to use as many threads as there are processor cores
",
        l("      --block-size=SIZE
                      start a new .xz block after every SIZE bytes of input;
                      use this to set the block size for threaded compression
      --memlimit-compress=LIMIT
      --memlimit-decompress=LIMIT
      --memlimit-mt-decompress=LIMIT
  -M, --memlimit=LIMIT
                      set memory usage limit for compression, decompression,
                      threaded decompression, or all of these; LIMIT is in
                      bytes, % of RAM, or 0 for defaults
      --no-adjust     if compression settings exceed the memory usage limit,
                      give an error instead of adjusting the settings downwards

 Other options:

"),
        "  -q, --quiet         suppress warnings; specify twice to suppress errors too
  -v, --verbose       be verbose; specify twice for even more verbose
",
        l("  -Q, --no-warn       make warnings not affect the exit status\n"),
        tail,
        "  -V, --version       display the version number and exit

With no FILE, or when FILE is -, read standard input.

Report bugs to <xz@tukaani.org> (in English or Finnish).
XZ Utils home page: <https://tukaani.org/xz/>
",
    ]
    .concat()
}

/// An error that ends the command before it starts.
fn fatal(p: &Program, text: &str) -> UsageError {
    UsageError::raw(format!("{}: {text}\n", p.name), 1)
}

/// `str_to_uint64`.
fn number(p: &Program, name: &str, v: &str, min: u64, max: u64) -> Result<u64, UsageError> {
    let v = v.trim_start_matches([' ', '\t']);
    if v == "max" {
        return Ok(max);
    }
    let digits = v.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return Err(fatal(
            p,
            &format!("{v}: Value is not a non-negative decimal integer"),
        ));
    }
    let range = || {
        fatal(
            p,
            &format!("Value of the option `{name}' must be in the range [{min}, {max}]"),
        )
    };
    let (n, unit) = v.split_at(digits);
    let n: u64 = n.parse().map_err(|_| range())?;
    let shift = match unit.as_bytes() {
        [] => 0,
        [c, rest @ ..] => {
            let s = match c.to_ascii_lowercase() {
                b'k' => 10,
                b'm' => 20,
                b'g' => 30,
                _ => 0,
            };
            if s == 0 || !matches!(rest, b"" | b"i" | b"iB" | b"B") {
                let n = p.name;
                return Err(UsageError::raw(
                    format!(
                        "{n}: {unit}: Invalid multiplier suffix\n{n}: Valid suffixes are \
                         `KiB' (2^10), `MiB' (2^20), and `GiB' (2^30).\n"
                    ),
                    1,
                ));
            }
            s
        }
    };
    n.checked_mul(1 << shift)
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(range)
}

pub fn parse(p: &Program, c: &ParseCtx) -> Result<XzArgs, UsageError> {
    let mut a = XzArgs {
        show: None,
        mode: if p.decompress {
            Mode::Unpack
        } else {
            Mode::Pack
        },
        to_stdout: p.to_stdout,
        keep: false,
        force: false,
        single: false,
        format: Format::Auto,
        check: CheckType::Crc64,
        suffix: None,
        level: 6,
        extreme: false,
        threads: Threads::One,
        block: 0,
        limit_pack: Limit::None,
        limit_unpack: Limit::None,
        adjust: true,
        verbosity: WARNINGS,
        no_warn: false,
        operands: Vec::new(),
        stdin_tty: c.stdin_tty,
        stdout_tty: c.stdout_tty,
    };
    let table = OptTable::new(&command(p));
    let mut words: Vec<Vec<OsString>> = Vec::new();
    for v in ["XZ_DEFAULTS", "XZ_OPT"] {
        if let Some(v) = c.env.get(OsStr::new(v)) {
            words.push(
                v.as_encoded_bytes()
                    .split(u8::is_ascii_whitespace)
                    .filter(|w| !w.is_empty())
                    .map(os_from_bytes)
                    .collect(),
            );
        }
    }
    words.push(c.args.clone());
    for w in &words {
        let r = replay(w, &table);
        for g in &r.options {
            a.take(p, g)?;
            if a.show.is_some() {
                return Ok(a);
            }
        }
        if let Some(e) = r.error {
            return Err(UsageError::raw(
                format!("{}: {e}\n{}", p.name, usage_hint(p.name)),
                1,
            ));
        }
        // files in a variable are ignored
        a.operands = r.operands;
    }
    if a.mode == Mode::List {
        if a.format == Format::Lzma {
            return Err(fatal(
                p,
                "--list works only on .xz files (--format=xz or --format=auto)",
            ));
        }
        if a.verbosity >= VERBOSE {
            return Err(UsageError::unsupported("--list --verbose"));
        }
    }
    a.to_stdout |= a.mode == Mode::Test;
    a.keep |= a.to_stdout;
    if a.operands.is_empty() {
        a.operands.push("-".into());
    }
    if a.mode == Mode::Pack
        && a.stdout_tty
        && (a.to_stdout || (a.operands.len() == 1 && a.operands[0] == "-"))
    {
        return Err(UsageError::raw(
            format!(
                "{}: Compressed data cannot be written to a terminal\n{}",
                p.name,
                usage_hint(p.name)
            ),
            1,
        ));
    }
    Ok(a)
}

impl XzArgs {
    fn take(&mut self, p: &Program, g: &Given) -> Result<(), UsageError> {
        let (name, value) = g;
        let value = value.as_deref().unwrap_or_default();
        let text = value.to_string_lossy();
        let long;
        let name = match name {
            Name::Long(n) => n.as_str(),
            Name::Short(c) => {
                long = FLAGS
                    .iter()
                    .map(|f| (f.0, f.1))
                    .chain(VALUES.iter().map(|v| (v.0, v.1)))
                    .chain(DIGITS.iter().map(|d| (d.0, Some(d.1))))
                    .find(|(_, s)| s == &Some(*c));
                long.map_or("version", |(n, _)| n)
            }
        };
        match name {
            "compress" => self.mode = Mode::Pack,
            "decompress" | "uncompress" => self.mode = Mode::Unpack,
            "test" => self.mode = Mode::Test,
            "list" => self.mode = Mode::List,
            "keep" => self.keep = true,
            "force" => self.force = true,
            "stdout" | "to-stdout" => self.to_stdout = true,
            "single-stream" => self.single = true,
            // there are never any
            "no-sparse" => {}
            "extreme" => self.extreme = true,
            "no-adjust" => self.adjust = false,
            "quiet" => self.verbosity = self.verbosity.saturating_sub(1),
            "verbose" => self.verbosity = (self.verbosity + 1).min(VERBOSE + 1),
            "no-warn" => self.no_warn = true,
            "help" => self.show = Some(Show::Help),
            "long-help" => self.show = Some(Show::LongHelp),
            "version" => self.show = Some(Show::Version),
            "fast" => self.level = 0,
            "best" => self.level = 9,
            "suffix" => {
                let b = value.as_encoded_bytes();
                let sep = |c: &u8| *c == b'/' || (cfg!(windows) && matches!(c, b'\\' | b':'));
                if b.is_empty() || b.iter().any(sep) {
                    return Err(fatal(p, &format!("{text}: Invalid filename suffix")));
                }
                self.suffix = Some(value.to_os_string());
            }
            "format" => {
                self.format = match &*text {
                    "auto" => Format::Auto,
                    "xz" => Format::Xz,
                    "lzma" | "alone" => Format::Lzma,
                    "lzip" | "raw" => {
                        return Err(UsageError::unsupported(&format!("--format={text}")));
                    }
                    _ => return Err(fatal(p, &format!("{text}: Unknown file format type"))),
                }
            }
            "check" => {
                self.check = match &*text {
                    "none" => CheckType::None,
                    "crc32" => CheckType::Crc32,
                    "crc64" => CheckType::Crc64,
                    "sha256" => CheckType::Sha256,
                    _ => {
                        let t = format!("{text}: Unsupported integrity check type");
                        return Err(fatal(p, &t));
                    }
                }
            }
            "threads" => {
                let plain = text.strip_prefix('+');
                let n = number(p, name, plain.unwrap_or(&text), 0, 16384)?;
                self.threads = match n as u32 {
                    0 => Threads::Auto,
                    1 if plain.is_none() => Threads::One,
                    n => Threads::Blocks(n),
                };
            }
            "block-size" => self.block = number(p, name, &text, 0, u64::MAX / 2)?,
            "memlimit" | "memory" => {
                let l = limit(p, "memlimit", &text)?;
                (self.limit_pack, self.limit_unpack) = (l, l);
            }
            "memlimit-compress" => self.limit_pack = limit(p, name, &text)?,
            "memlimit-decompress" => self.limit_unpack = limit(p, name, &text)?,
            "memlimit-mt-decompress" => {
                limit(p, name, &text)?;
            }
            _ => match name.parse() {
                Ok(n) => self.level = n,
                Err(_) => return Err(UsageError::unsupported(&format!("--{name}"))),
            },
        }
        Ok(())
    }
}

fn limit(p: &Program, name: &str, v: &str) -> Result<Limit, UsageError> {
    if let Some(v) = v.strip_suffix('%') {
        let n = number(p, &format!("{name}%"), v, 1, 100)?;
        return Ok(Limit::Percent(n as u8));
    }
    Ok(match number(p, name, v, 0, u64::MAX)? {
        0 => Limit::None,
        n => Limit::Bytes(n),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const XZ: Program = Program {
        name: "xz",
        decompress: false,
        to_stdout: false,
        help: "",
        version: String::new,
        actions: ["r", "w", "d", "o"],
    };

    fn go(args: &[&str], env: &[(&str, &str)]) -> Result<XzArgs, String> {
        let mut c = ParseCtx {
            args: args.iter().map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        for (k, v) in env {
            c.env.insert((*k).into(), (*v).into());
        }
        parse(&XZ, &c).map_err(|e| e.to_string())
    }

    #[test]
    fn the_command_is_valid() {
        command(&XZ).debug_assert();
    }

    #[test]
    fn the_last_option_wins() {
        let a = go(&["-9", "-d", "-e", "-2", "-z", "a"], &[]).unwrap();
        assert_eq!((a.mode, a.level, a.extreme), (Mode::Pack, 2, true));
        let a = go(&["-qqq", "-v"], &[]).unwrap();
        assert_eq!((a.verbosity, a.operands), (1, vec!["-".into()]));
        let a = go(&["-t", "a"], &[]).unwrap();
        assert!(a.to_stdout && a.keep);
    }

    #[test]
    fn the_variables_come_first() {
        let env = [("XZ_DEFAULTS", " -T0 -9 b"), ("XZ_OPT", "-3e\t")];
        let a = go(&["-k", "a"], &env).unwrap();
        assert_eq!(
            (a.level, a.extreme, a.threads, a.keep),
            (3, true, Threads::Auto, true)
        );
        assert_eq!(a.operands, ["a"]);
        let e = go(&[], &[("XZ_OPT", "--nope")]).unwrap_err();
        assert!(
            e.contains("xz: unrecognized option '--nope'\nxz: Try"),
            "{e}"
        );
    }

    #[test]
    fn numbers() {
        let m = |v: &str| go(&["-M", v], &[]).map(|a| a.limit_pack);
        assert_eq!(m("0"), Ok(Limit::None));
        assert_eq!(m(" 12KiB"), Ok(Limit::Bytes(12 << 10)));
        assert_eq!(m("2mi"), Ok(Limit::Bytes(2 << 20)));
        assert_eq!(m("max"), Ok(Limit::Bytes(u64::MAX)));
        assert_eq!(m("50%"), Ok(Limit::Percent(50)));
        for (v, want) in [
            ("x", "x: Value is not a non-negative decimal integer"),
            ("1Q", "Q: Invalid multiplier suffix"),
            ("1KX", "KX: Invalid multiplier suffix"),
            ("101%", "`memlimit%' must be in the range [1, 100]"),
            (
                "99999999999999999999",
                "in the range [0, 18446744073709551615]",
            ),
            (
                "99999999999999999G",
                "in the range [0, 18446744073709551615]",
            ),
        ] {
            let e = m(v).unwrap_err();
            assert!(e.contains(want), "{v}: {e}");
        }
        let t = |v: &str| go(&["-T", v], &[]).map(|a| a.threads);
        assert_eq!(t("1"), Ok(Threads::One));
        assert_eq!(t("+1"), Ok(Threads::Blocks(1)));
        assert_eq!(t("3"), Ok(Threads::Blocks(3)));
        assert!(t("16385").is_err());
    }

    #[test]
    fn refused() {
        for o in REFUSED.into_iter().chain(REFUSED_TOO) {
            let v = if matches!(o, "block-list" | "flush-timeout") {
                "=1"
            } else {
                ""
            };
            let e = go(&[&format!("--{o}{v}")], &[]).unwrap_err();
            assert!(e.contains(&format!("'--{o}' is not supported")), "{e}");
        }
        for args in [&["-F", "raw"][..], &["-lv", "a"], &["-Flzip", "-d"]] {
            assert!(go(args, &[]).unwrap_err().contains("not supported"));
        }
        assert!(go(&["-l", "-Flzma"], &[]).is_err());
        assert!(go(&["-S", "a/b"], &[]).is_err());
        assert!(go(&["-F", "zip"], &[]).is_err());
        assert!(go(&["-C", "md5"], &[]).is_err());
    }

    #[test]
    fn a_terminal_gets_no_packed_data() {
        let mut c = ParseCtx {
            stdout_tty: true,
            ..ParseCtx::default()
        };
        assert!(parse(&XZ, &c).is_err());
        c.args = vec!["a".into()];
        assert!(parse(&XZ, &c).is_ok());
        c.args = vec!["-d".into()];
        assert!(parse(&XZ, &c).is_ok());
    }
}
