//! zstd's options (`zstdcli.c`): one loop over the words, in which a letter can take the rest
//! of its word as a number and the letters after the number go on.

use super::Program;
use super::codec::max_level;
use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

/// What is printed instead of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// `-h`.
    Short,
    /// `-H`, `--help`.
    Help,
    Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Pack,
    Unpack,
    Test,
    List,
}

/// Where the output goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// A file next to each source.
    Beside,
    Stdout,
    /// `-o`: everything into this one.
    File(OsString),
}

pub const WELCOME: &str = "*** Zstandard CLI (64-bit) v1.5.5, by Yann Collet ***";

/// What is told: errors; also results, warnings and questions.
pub const ERRORS: i32 = 1;
pub const RESULTS: i32 = 2;

#[derive(Clone, Debug)]
pub struct ZstdArgs {
    pub show: Option<Show>,
    pub mode: Mode,
    pub out: Out,
    /// `--rm`.
    pub remove: bool,
    pub force: bool,
    /// Links are followed, devices read, the terminal used.
    pub follow: bool,
    /// What is not packed is copied; `None`: with `-f` to the standard output.
    pub pass: Option<bool>,
    pub recursive: bool,
    pub level: i32,
    /// Threads that pack; 0: as many as there are processors.
    pub workers: u32,
    /// Bytes for each thread at a time.
    pub job: u32,
    /// `--long`: the power of two of the window.
    pub long: Option<u32>,
    pub check: bool,
    pub content_size: bool,
    /// The largest window when unpacking, in bytes.
    pub memory: u64,
    /// Files with the suffix of a packed one are left alone.
    pub exclude: bool,
    pub verbosity: i32,
    /// A link that is passed over is told, also when results are not because of `-c`.
    pub links: bool,
    /// Lines for stderr before the work.
    pub warnings: Vec<String>,
    pub operands: Vec<OsString>,
    pub stdin_tty: bool,
    pub stdout_tty: bool,
}

/// Long name, letter, help.
const FLAGS: [(&str, Option<char>, &str); 24] = [
    ("keep", Some('k'), "preserve the input files (default)"),
    (
        "rm",
        None,
        "remove the input files after successful (de)compression",
    ),
    ("compress", Some('z'), "perform compression"),
    ("decompress", Some('d'), "perform decompression"),
    ("test", Some('t'), "test the integrity of compressed files"),
    (
        "list",
        Some('l'),
        "print information about Zstandard-compressed files",
    ),
    (
        "force",
        Some('f'),
        "disable input and output checks: overwrite files, follow links, use the terminal",
    ),
    (
        "stdout",
        Some('c'),
        "write to STDOUT and keep the input files",
    ),
    ("verbose", Some('v'), "enable verbose output"),
    (
        "quiet",
        Some('q'),
        "suppress warnings; pass twice to suppress errors",
    ),
    ("recursive", Some('r'), "operate recursively on directories"),
    (
        "check",
        Some('C'),
        "add XXH64 integrity checksums during compression (default)",
    ),
    ("no-check", None, "no checksums"),
    (
        "ultra",
        None,
        "enable levels beyond 19, up to 22; requires more memory",
    ),
    (
        "single-thread",
        None,
        "share a single thread for I/O and compression",
    ),
    (
        "exclude-compressed",
        None,
        "only compress files that are not already compressed",
    ),
    (
        "pass-through",
        None,
        "pass through uncompressed files as-is",
    ),
    (
        "no-pass-through",
        None,
        "do not pass through uncompressed files",
    ),
    (
        "content-size",
        None,
        "write the size of the data into the header (default)",
    ),
    (
        "no-content-size",
        None,
        "do not write the size of the data into the header",
    ),
    ("no-progress", None, "hide the progress counter"),
    ("sparse", None, "accepted: gvnix makes no sparse files"),
    ("no-sparse", None, "do not make sparse files"),
    ("help", Some('H'), "display the full help"),
];

/// Accepted without an effect, and not shown.
const IGNORED: [&str; 5] = [
    "asyncio",
    "no-asyncio",
    "no-dictID",
    "mmap-dict",
    "no-mmap-dict",
];

/// Options of the original that are refused (LIMITATIONS): without and with a value.
const REFUSED: [&str; 7] = [
    "adapt",
    "compress-literals",
    "no-compress-literals",
    "no-row-match-finder",
    "row-match-finder",
    "rsyncable",
    "show-default-cparams",
];
const REFUSED_WITH: [&str; 17] = [
    "dictID",
    "filelist",
    "maxdict",
    "output-dir-flat",
    "output-dir-mirror",
    "patch-from",
    "priority",
    "progress",
    "size-hint",
    "stream-size",
    "target-compressed-block-size",
    "trace",
    "train",
    "train-cover",
    "train-fastcover",
    "train-legacy",
    "zstd",
];
/// Letters that are refused: the dictionary and the benchmarks.
const REFUSED_LETTERS: [char; 8] = ['D', 'b', 'e', 'i', 'S', 's', 'p', 'P'];

/// The options, in the order of `zstd --help`.
pub fn command(p: &Program) -> clap::Command {
    let mut c = clap::Command::new(p.name)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true);
    c = c.arg(
        Arg::new("output")
            .short('o')
            .value_name("OUTPUT")
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .allow_hyphen_values(true)
            .value_hint(clap::ValueHint::FilePath)
            .help("write the output to a single file, OUTPUT"),
    );
    for (long, short, help) in FLAGS {
        let mut a = Arg::new(long)
            .long(long)
            .action(ArgAction::Count)
            .help(help);
        if let Some(s) = short {
            a = a.short(s);
        }
        if long == "decompress" {
            a = a.visible_alias("uncompress");
        }
        c = c.arg(a);
    }
    let value = |id: &'static str, name: &'static str| {
        Arg::new(id)
            .long(id)
            .value_name(name)
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .allow_hyphen_values(true)
    };
    let maybe = |a: Arg| a.num_args(0..=1).require_equals(true);
    c = c
        .arg(
            value("threads", "#")
                .help("spawn # compression threads (default: 1; 0: as many as processors)"),
        )
        .arg(
            maybe(
                Arg::new("T")
                    .short('T')
                    .value_name("#")
                    .action(ArgAction::Append)
                    .value_parser(value_parser!(OsString)),
            )
            .help("the same, in one word: -T4"),
        )
        .arg(
            value("auto-threads", "KIND")
                .help("physical or logical: accepted, -T0 takes the processors it may use"),
        )
        .arg(value("block-size", "#").help("set the job size of each thread to #"))
        .arg(
            maybe(
                Arg::new("B")
                    .short('B')
                    .value_name("#")
                    .action(ArgAction::Append)
                    .value_parser(value_parser!(OsString)),
            )
            .help("the same, in one word: -B1M"),
        )
        .arg(
            value("memory", "#")
                .aliases(["memlimit", "memlimit-decompress"])
                .help("the largest window when unpacking, in bytes (default: 128 MiB)"),
        )
        .arg(
            maybe(
                Arg::new("M")
                    .short('M')
                    .value_name("#")
                    .action(ArgAction::Append)
                    .value_parser(value_parser!(OsString)),
            )
            .help("the same, in one word: -M256M"),
        )
        .arg(maybe(value("fast", "#")).help("use very fast compression levels (default: 1)"))
        .arg(
            maybe(value("long", "#"))
                .help("enable long distance matching with window log # (default: 27)"),
        )
        .arg(value("format", "zstd").help("the only format is zstd"))
        .arg(
            Arg::new("short-help")
                .short('h')
                .action(ArgAction::Count)
                .help("display the short help"),
        )
        .arg(
            Arg::new("version")
                .long("version")
                .short('V')
                .action(ArgAction::Count)
                .help("display the version"),
        )
        .arg(
            Arg::new("no-name")
                .short('n')
                .action(ArgAction::Count)
                .hide(true),
        );
    for (i, l) in LEVELS.into_iter().enumerate() {
        c = c.arg(
            Arg::new(l)
                .short((b'0' + i as u8) as char)
                .action(ArgAction::Count)
                .hide(i != 3)
                .help("the level, 1 to 19 (default: 3)"),
        );
    }
    for id in IGNORED.into_iter().chain(REFUSED) {
        c = c.arg(Arg::new(id).long(id).action(ArgAction::Count).hide(true));
    }
    for id in REFUSED_WITH {
        c = c.arg(maybe(value(id, "#")).hide(true));
    }
    for (i, l) in REFUSED_LETTERS.into_iter().enumerate() {
        c = c.arg(
            Arg::new(LETTER_IDS[i])
                .short(l)
                .action(ArgAction::Count)
                .hide(true),
        );
    }
    c.arg(
        Arg::new("file")
            .num_args(0..)
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .value_hint(clap::ValueHint::FilePath),
    )
}

const LEVELS: [&str; 10] = [
    "level-0", "level-1", "level-2", "level-3", "level-4", "level-5", "level-6", "level-7",
    "level-8", "level-9",
];
const LETTER_IDS: [&str; 8] = [
    "dictionary",
    "bench",
    "bench-last",
    "bench-time",
    "bench-each",
    "selectivity",
    "pause",
    "compressibility",
];

/// The line after an option error.
pub fn usage_hint(name: &str) -> String {
    format!("{name}: Try `{name} --help' for more information.\n")
}

/// The text of `-h`.
pub fn usage(name: &str) -> String {
    format!(
        "\
Compress or decompress the INPUT file(s); reads from STDIN if INPUT is `-` or not provided.

Usage: {name} [OPTIONS...] [INPUT... | -] [-o OUTPUT]

Options:
  -o OUTPUT                     Write output to a single file, OUTPUT.
  -k, --keep                    Preserve INPUT file(s). [Default] \n  \
  --rm                          Remove INPUT file(s) after successful (de)compression.

  -#                            Desired compression level, where `#` is a number between 1 and 19;
                                lower numbers provide faster compression, higher numbers yield
                                better compression ratios. [Default: 3]

  -d, --decompress              Perform decompression.

  -f, --force                   Disable input and output checks. Allows overwriting existing files,
                                receiving input from the console, printing output to STDOUT, and
                                operating on links, block devices, etc. Unrecognized formats will be
                                passed-through through as-is.

  -h                            Display short usage and exit.
  -H, --help                    Display full help and exit.
  -V, --version                 Display the program version and exit.

"
    )
}

/// The text of `--help`: the options gvnix has.
pub fn help(name: &str) -> String {
    let pass = match name {
        "zstdcat" => "Enabled",
        _ => "Disabled",
    };
    format!(
        "\
{WELCOME}

{}Advanced options:
  -c, --stdout                  Write to STDOUT (even if it is a console) and keep the INPUT file(s).

  -v, --verbose                 Enable verbose output; pass multiple times to increase verbosity.
  -q, --quiet                   Suppress warnings; pass twice to suppress errors.

  --no-progress                 Hide the progress counter; gvnix has none.

  -r                            Operate recursively on directories.

  --[no-]check                  Add XXH64 integrity checksums during compression. [Default: Add, Validate]

  --                            Treat remaining arguments after `--` as files.

Advanced compression options:
  --ultra                       Enable levels beyond 19, up to 22; requires more memory.
  --fast[=#]                    Use to very fast compression levels. [Default: 1]
  --long[=#]                    Enable long distance matching with window log #. [Default: 27]

  -T#                           Spawn # compression threads. [Default: 1; pass 0 for core count.]
  --single-thread               Share a single thread for I/O and compression.

  -B#                           Set job size to #. [Default: 0 (automatic)]

  --exclude-compressed          Only compress files that are not already compressed.

  --format=zstd                 Compress files to the `.zst` format. [Default]

Advanced decompression options:
  -l                            Print information about Zstandard-compressed files.
  --test                        Test compressed file integrity.
  -M#                           Set the memory usage limit to # bytes (K, M: KiB, MiB).
  --[no-]pass-through           Pass through uncompressed files as-is. [Default: {pass}]
",
        usage(name)
    )
}

/// `errorOut`: a line, status 1.
fn fatal(text: &str) -> UsageError {
    UsageError::raw(format!("{text} \n"), 1)
}

fn bad(p: &Program) -> UsageError {
    UsageError::raw(format!("Incorrect parameters \n{}", usage(p.name)), 1)
}

/// `readU32FromChar`: the number at the start of `b`, and what follows it. `None`: too large.
fn number(b: &[u8]) -> Option<(u32, &[u8])> {
    let n = b.iter().take_while(|c| c.is_ascii_digit()).count();
    let mut v = b[..n].iter().try_fold(0u32, |v, c| {
        v.checked_mul(10)?.checked_add(u32::from(c - b'0'))
    })?;
    let mut rest = &b[n..];
    if let Some(shift) = match rest.first() {
        Some(b'K') => Some(10),
        Some(b'M') => Some(20),
        _ => None,
    } {
        v = v.checked_mul(1 << shift)?;
        rest = &rest[1..];
        rest = rest.strip_prefix(b"i").unwrap_or(rest);
        rest = rest.strip_prefix(b"B").unwrap_or(rest);
    }
    Some((v, rest))
}

fn read(b: &[u8]) -> Result<(u32, &[u8]), UsageError> {
    number(b).ok_or_else(|| fatal("error: numeric value overflows 32-bit unsigned int"))
}

/// A variable with a number; `low`: it can have a sign.
fn variable(a: &mut ZstdArgs, c: &ParseCtx, name: &str, low: bool) -> Option<i64> {
    let v = c.env.get(OsStr::new(name))?;
    let b = v.as_encoded_bytes();
    let (sign, digits) = match b {
        [b'-', d @ ..] if low => (-1, d),
        [b'+', d @ ..] if low => (1, d),
        d => (1, d),
    };
    let why = match number(digits) {
        _ if !digits.first().is_some_and(u8::is_ascii_digit) => "",
        None => "numeric value too large",
        Some((n, [])) => return Some(sign * i64::from(n)),
        Some(_) => "",
    };
    let why = match why {
        "" if low => "not a valid integer value",
        "" => "not a valid unsigned value",
        w => w,
    };
    a.warnings.push(format!(
        "Ignore environment variable setting {name}={}: {why} ",
        v.display()
    ));
    None
}

pub fn parse(p: &Program, c: &ParseCtx) -> Result<ZstdArgs, UsageError> {
    let mut a = ZstdArgs {
        show: None,
        mode: match p.decompress {
            true => Mode::Unpack,
            false => Mode::Pack,
        },
        out: match p.to_stdout {
            true => Out::Stdout,
            false => Out::Beside,
        },
        remove: false,
        force: p.to_stdout,
        follow: p.to_stdout,
        pass: p.to_stdout.then_some(true),
        recursive: false,
        level: 3,
        workers: 1,
        job: 0,
        long: None,
        check: true,
        content_size: true,
        memory: 0,
        exclude: false,
        verbosity: if p.to_stdout { ERRORS } else { RESULTS },
        links: true,
        warnings: Vec::new(),
        operands: Vec::new(),
        stdin_tty: c.stdin_tty,
        stdout_tty: c.stdout_tty,
    };
    if let Some(n) = variable(&mut a, c, "ZSTD_CLEVEL", true) {
        a.level = n.clamp(-131_072, 1 << 16) as i32;
    }
    if let Some(n) = variable(&mut a, c, "ZSTD_NBTHREADS", false) {
        a.workers = n as u32;
    }
    let mut l = Loop {
        p,
        a: &mut a,
        table: OptTable::new(&command(p)),
        words: c.args.iter(),
        ultra: false,
        single: false,
    };
    while let Some(w) = l.words.next() {
        l.word(w)?;
        if l.a.show.is_some() {
            return Ok(a);
        }
    }
    let (ultra, single) = (l.ultra, l.single);
    if a.mode == Mode::List && a.verbosity > RESULTS {
        return Err(UsageError::unsupported("--list --verbose"));
    }
    a.end(ultra, single);
    Ok(a)
}

struct Loop<'a> {
    p: &'a Program,
    a: &'a mut ZstdArgs,
    table: OptTable,
    words: std::slice::Iter<'a, OsString>,
    ultra: bool,
    single: bool,
}

impl<'a> Loop<'a> {
    fn unknown(&self, what: &str) -> UsageError {
        let n = self.p.name;
        UsageError::raw(format!("{n}: {what}\n{}", usage_hint(n)), 1)
    }

    /// `NEXT_FIELD`: the value is the next word, which is no option.
    fn next(&mut self) -> Result<&'a OsString, UsageError> {
        let v = self
            .words
            .next()
            .ok_or_else(|| fatal("error: missing command argument"))?;
        match v.as_encoded_bytes() {
            [b'-', ..] => Err(fatal(
                "error: command cannot be separated from its argument by another command",
            )),
            _ => Ok(v),
        }
    }

    fn word(&mut self, w: &'a OsString) -> Result<(), UsageError> {
        match w.as_encoded_bytes() {
            b"--" => self.a.operands.extend(self.words.by_ref().cloned()),
            [b'-', b'-', long @ ..] => return self.long(long),
            [b'-', letters @ ..] if !letters.is_empty() => return self.letters(letters),
            _ => self.a.operands.push(w.clone()),
        }
        Ok(())
    }

    fn long(&mut self, w: &'a [u8]) -> Result<(), UsageError> {
        let eq = memchr::memchr(b'=', w);
        let typed = String::from_utf8_lossy(&w[..eq.unwrap_or(w.len())]);
        let (name, kind) = match self.table.lookup_long(&typed) {
            LongMatch::Found(n, k) => (n, k),
            LongMatch::Ambiguous(c) => {
                let c: Vec<String> = c.iter().map(|n| format!("'--{n}'")).collect();
                return Err(self.unknown(&format!(
                    "option '--{typed}' is ambiguous; possibilities: {}",
                    c.join(" ")
                )));
            }
            LongMatch::None => {
                return Err(self.unknown(&format!("unrecognized option '--{typed}'")));
            }
        };
        let inline = eq.map(|i| &w[i + 1..]);
        let value = match (kind, inline) {
            (ValueKind::None, Some(_)) => {
                let t = format!("option '--{name}' doesn't allow an argument");
                return Err(self.unknown(&t));
            }
            (ValueKind::Required, None) => Some(self.next()?.as_encoded_bytes()),
            (_, v) => v,
        };
        let text = String::from_utf8_lossy(value.unwrap_or_default());
        // the value of most is a number and nothing else
        let whole = || match read(value.unwrap_or_default())? {
            (n, []) => Ok(n),
            _ => Err(fatal(
                "error: only numeric values with optional suffixes K, KB, KiB, M, MB, MiB are \
                 allowed",
            )),
        };
        match &*name {
            "rm" => self.a.remove = true,
            "no-check" => self.a.check = false,
            "ultra" => self.ultra = true,
            "single-thread" => (self.single, self.a.workers) = (true, 0),
            "exclude-compressed" => self.a.exclude = true,
            "pass-through" => self.a.pass = Some(true),
            "no-pass-through" => self.a.pass = Some(false),
            "content-size" => self.a.content_size = true,
            "no-content-size" => self.a.content_size = false,
            "no-progress" | "sparse" | "no-sparse" => {}
            n if IGNORED.contains(&n) => {}
            "recursive" => self.letter(b'r'),
            "help" => self.letter(b'H'),
            "version" => self.letter(b'V'),
            "uncompress" => self.letter(b'd'),
            "threads" => self.a.workers = whole()?,
            "block-size" => self.a.job = whole()?,
            "memory" | "memlimit" | "memlimit-decompress" => {
                self.a.memory = u64::from(whole()?);
            }
            "auto-threads" => {}
            "fast" => match value {
                None => self.a.level = -1,
                Some(v) => match read(v)? {
                    (0, _) => return Err(bad(self.p)),
                    (n, []) => self.a.level = -(n.min(131_072) as i32),
                    _ => return Err(bad(self.p)),
                },
            },
            "long" => match value {
                None => self.a.long = Some(27),
                Some(v) => match read(v)? {
                    (n @ 10..=31, []) => self.a.long = Some(n),
                    _ => return Err(bad(self.p)),
                },
            },
            "format" => match &*text {
                "zstd" => {}
                "gzip" | "xz" | "lzma" | "lz4" => {
                    return Err(UsageError::unsupported(&format!("--format={text}")));
                }
                _ => return Err(bad(self.p)),
            },
            n => match FLAGS.iter().find(|f| f.0 == n) {
                Some((_, Some(l), _)) => self.letter(*l as u8),
                _ => return Err(UsageError::unsupported(&format!("--{n}"))),
            },
        }
        Ok(())
    }

    fn letters(&mut self, mut w: &'a [u8]) -> Result<(), UsageError> {
        while let [c, rest @ ..] = w {
            if c.is_ascii_digit() {
                let (n, rest) = read(w)?;
                self.a.level = n.min(1 << 16) as i32;
                w = rest;
                continue;
            }
            w = rest;
            match c {
                b'T' => (self.a.workers, w) = read(w)?,
                b'B' => (self.a.job, w) = read(w)?,
                b'M' => {
                    let (n, rest) = read(w)?;
                    (self.a.memory, w) = (u64::from(n), rest);
                }
                b'o' => {
                    let v = match w {
                        [b'=', v @ ..] => {
                            w = &[];
                            crate::opts::os_from_bytes(v)
                        }
                        _ => self.next()?.clone(),
                    };
                    self.a.out = Out::File(v);
                }
                c if self.table.short(*c as char).is_none() => {
                    return Err(self.unknown(&format!("invalid option -- '{}'", *c as char)));
                }
                c if REFUSED_LETTERS.contains(&(*c as char)) => {
                    return Err(UsageError::unsupported(&format!("-{}", *c as char)));
                }
                c => self.letter(*c),
            }
            if self.a.show.is_some() {
                break;
            }
        }
        Ok(())
    }

    fn letter(&mut self, c: u8) {
        let a = &mut *self.a;
        match c {
            b'V' => a.show = Some(Show::Version),
            b'H' => a.show = Some(Show::Help),
            b'h' => a.show = Some(Show::Short),
            b'z' => a.mode = Mode::Pack,
            b'd' => a.mode = Mode::Unpack,
            b't' => a.mode = Mode::Test,
            b'l' => a.mode = Mode::List,
            b'c' => (a.out, a.remove) = (Out::Stdout, false),
            b'f' => (a.force, a.follow) = (true, true),
            b'v' => a.verbosity += 1,
            b'q' => a.verbosity -= 1,
            b'k' => a.remove = false,
            b'C' => a.check = true,
            b'r' => a.recursive = true,
            // -n: gzip's, for nothing
            _ => {}
        }
    }
}

impl ZstdArgs {
    /// What follows from the options together.
    fn end(&mut self, ultra: bool, single: bool) {
        self.links = self.verbosity >= RESULTS;
        // what was said about the variables is said whatever -q wants, as by the original
        let variables = self.warnings.len();
        if self.verbosity > RESULTS {
            self.warnings.push(WELCOME.into());
        }
        if self.mode == Mode::Unpack && !single && self.workers > 1 {
            let t = "Warning : decompression does not support multi-threading";
            self.warnings.push(t.into());
        }
        if single {
            self.workers = 1;
        }
        if matches!(self.mode, Mode::List | Mode::Test) {
            self.remove = false;
        }
        if self.operands.is_empty() && self.mode != Mode::List {
            self.operands.push("-".into());
        }
        if self.operands == ["-"] && self.out == Out::Beside {
            self.out = Out::Stdout;
        }
        let max = if ultra { max_level() } else { 19 };
        if self.level > max && self.mode != Mode::List {
            self.warnings.push(format!(
                "Warning : compression level higher than max, reduced to {max} "
            ));
            self.level = max;
        }
        if self.verbosity < RESULTS {
            self.warnings.truncate(variables);
        }
        if self.mode != Mode::Test && self.out == Out::Stdout {
            // no results when the output is the data, and the sources stay
            if self.verbosity == RESULTS {
                self.verbosity = ERRORS;
            }
            self.remove = false;
        }
        if self.memory == 0 {
            self.memory = 1 << self.long.unwrap_or(27);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZSTD: Program = Program {
        name: "zstd",
        decompress: false,
        to_stdout: false,
        help: "",
        version: String::new,
        actions: ["r", "w", "d", "o"],
    };
    const CAT: Program = Program {
        name: "zstdcat",
        decompress: true,
        to_stdout: true,
        ..ZSTD
    };

    fn with(p: &Program, args: &[&str], env: &[(&str, &str)]) -> Result<ZstdArgs, String> {
        let mut c = ParseCtx {
            args: args.iter().map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        for (k, v) in env {
            c.env.insert((*k).into(), (*v).into());
        }
        parse(p, &c).map_err(|e| e.to_string())
    }

    fn go(args: &[&str]) -> Result<ZstdArgs, String> {
        with(&ZSTD, args, &[])
    }

    #[test]
    fn the_command_is_valid() {
        command(&ZSTD).debug_assert();
    }

    #[test]
    fn letters_go_on_after_a_number() {
        let a = go(&["-12T4B1Mkf", "a"]).unwrap();
        assert_eq!((a.level, a.workers, a.job), (12, 4, 1 << 20));
        assert!(a.force && !a.remove);
        // -o takes the next word, whatever follows it in its own
        let a = go(&["-of", "out", "in"]).unwrap();
        assert_eq!(a.out, Out::File("out".into()));
        assert!(a.force && a.operands == ["in"]);
        let a = go(&["-o=x", "in"]).unwrap();
        assert_eq!(a.out, Out::File("x".into()));
        assert!(
            go(&["-o"])
                .unwrap_err()
                .contains("missing command argument")
        );
        assert!(go(&["-o", "-f"]).unwrap_err().contains("separated"));
        assert!(go(&["-oFILE"]).is_err());
    }

    #[test]
    fn long_options() {
        let a = go(&["--threads", "3", "--long=30", "--fast=7", "--rm", "a"]).unwrap();
        assert_eq!((a.workers, a.long, a.level), (3, Some(30), -7));
        assert!(a.remove && a.memory == 1 << 30);
        assert_eq!(go(&["--fast", "--long", "a"]).unwrap().level, -1);
        for bad in [
            &["--fast=0"][..],
            &["--long=5"],
            &["--long=x"],
            &["--threads=x"],
            &["--threads=99999999999"],
            &["--format=zip"],
            &["--nope"],
            &["--keep=1"],
            &["-x"],
            &["-D", "a"],
            &["--train", "a"],
            &["--format=gzip"],
        ] {
            assert!(go(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn what_follows_from_the_options() {
        let a = go(&["--rm", "-c", "a"]).unwrap();
        assert!(!a.remove && a.verbosity == ERRORS);
        let a = go(&["-c", "--rm", "a"]).unwrap();
        assert!(!a.remove);
        let a = go(&["--rm", "a"]).unwrap();
        assert!(a.remove && a.verbosity == RESULTS && a.out == Out::Beside);
        let a = go(&[]).unwrap();
        assert!(a.out == Out::Stdout && a.operands == ["-"]);
        let a = go(&["-22", "a"]).unwrap();
        assert!(a.level == 19 && a.warnings.len() == 1);
        assert_eq!(go(&["-22", "--ultra", "a"]).unwrap().level, 22);
        let a = with(&CAT, &["a"], &[]).unwrap();
        assert!(a.force && a.pass == Some(true) && a.mode == Mode::Unpack);
    }

    #[test]
    fn variables() {
        for (v, level, n) in [("7", 7, 0), ("-3", -3, 0), ("x", 3, 1), ("7x", 3, 1)] {
            let a = with(&ZSTD, &["a"], &[("ZSTD_CLEVEL", v)]).unwrap();
            assert_eq!((a.level, a.warnings.len()), (level, n), "{v}");
        }
        let a = with(&ZSTD, &["-2", "a"], &[("ZSTD_NBTHREADS", "4")]).unwrap();
        assert_eq!((a.level, a.workers), (2, 4));
    }
}
