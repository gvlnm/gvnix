//! The arguments of a checksum applet: GNU's option loop and the checks after it
//! (`src/digest.c` 9.4, `main`), for every program of the family (api-0.110; moved here from
//! `sha256sum`, whose behaviour is the reference and whose tests came with it).

use super::algo::{Algo, CKSUM_NAMES};
use super::cli::{self as up, options::*};
use super::report::CheckReport as Report;
use crate::prelude::*;

/// Which of GNU's programs this is: what `digest.c` is compiled as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// One algorithm: `md5sum`, `sha1sum`, `sha224sum` … `sha512sum`.
    Fixed(Algo),
    /// `b2sum`: BLAKE2b, `-l BITS`.
    Blake2b,
    /// `cksum`: `-a`, `-l`, `--base64`, `--raw`, `--untagged`, tagged by default.
    Cksum,
}

/// One program of the family, as its applet declares it.
#[derive(Clone, Copy, Debug)]
pub struct Program {
    pub name: &'static str,
    pub family: Family,
    /// `Usage: NAME [OPTION]... [FILE]...`
    pub usage: &'static str,
    pub about: &'static str,
    /// GNU's `--help` text, byte for byte.
    pub help: fn() -> String,
    /// gvnix's `--version` text.
    pub version: fn() -> String,
}

impl Program {
    fn is_cksum(&self) -> bool {
        self.family == Family::Cksum
    }

    fn takes_length(&self) -> bool {
        matches!(self.family, Family::Blake2b | Family::Cksum)
    }

    /// The algorithm when nothing on the command line chose one.
    fn default_algo(&self) -> Algo {
        match self.family {
            Family::Fixed(a) => a,
            Family::Blake2b => Algo::Blake2b {
                bits: Algo::BLAKE2B_MAX_BITS,
            },
            Family::Cksum => Algo::Crc,
        }
    }
}

/// The two GNU options that print and exit.
mod print {
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// What this invocation does. The two modes share nothing but the operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Print a digest for each operand: `<hex><marker><name>`, or the BSD form with `--tag`.
    Compute {
        /// `--tag` (and `cksum`'s default): `ALGO (name) = <digest>`.
        tagged: bool,
        /// The `-b`/`-t`/`--tag` marker: `'*'` or `' '`. The digest is the same either way:
        /// GNU consults the mode only under `O_BINARY`, which is 0 on a GNU system
        /// (`src/digest.c:973-983, 1596-1598`).
        binary: bool,
        /// `-z`: NUL line ends, and no file name escaping.
        zero: bool,
    },
    /// Check the checksum lists the operands hold.
    Check {
        ignore_missing: bool,
        strict: bool,
        report: Report,
    },
}

impl Mode {
    /// `Compute` with no options: text marker, newline line ends.
    pub const TEXT: Mode = Mode::Compute {
        tagged: false,
        binary: false,
        zero: false,
    };

    /// `Check` with no options: report everything, no `--strict`, no `--ignore-missing`.
    pub const CHECK: Mode = Mode::Check {
        ignore_missing: false,
        strict: false,
        report: Report::Normal,
    };

    /// The rows this mode produces.
    pub fn is_check(self) -> bool {
        matches!(self, Mode::Check { .. })
    }
}

/// How a digest is written (`cksum --base64`, `--raw`; hex otherwise).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Hex,
    Base64,
    Raw,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChecksumArgs {
    /// `--help` / `--version`: print and exit 0. glibc exits from inside its option loop,
    /// so nothing else is looked at.
    Display(Display),
    Run {
        operands: Vec<OsString>,
        mode: Mode,
        /// The algorithm: the program's, `-l`'s length for `b2sum`, `-a`'s for `cksum`.
        algo: Algo,
        /// `cksum -a` was given; without it, `cksum -c` takes each line's algorithm from
        /// its tag.
        algo_given: bool,
        /// `-l` was given (`b2sum`): only its length is accepted from a line's tag; without
        /// it the line's own length is.
        length_given: bool,
        encoding: Encoding,
    },
}

impl ChecksumArgs {
    /// The operands, in both modes: the files to hash, or the lists to read.
    pub fn operands(&self) -> &[OsString] {
        match self {
            ChecksumArgs::Display(_) => &[],
            ChecksumArgs::Run { operands, .. } => operands,
        }
    }

    /// `None` for `--help`/`--version`, which write text rather than rows.
    pub fn mode(&self) -> Option<Mode> {
        match self {
            ChecksumArgs::Display(_) => None,
            ChecksumArgs::Run { mode, .. } => Some(*mode),
        }
    }

    /// The algorithm of a run (`None` for `--help`/`--version`).
    pub fn algo(&self) -> Option<Algo> {
        match self {
            ChecksumArgs::Display(_) => None,
            ChecksumArgs::Run { algo, .. } => Some(*algo),
        }
    }
}

fn flag(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
    let mut a = Arg::new(id)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help);
    if let Some(c) = short {
        a = a.short(c);
    }
    a
}

/// The program's clap command, its long options in GNU's `long_options` order
/// (`src/digest.c:373-406`), which decides the wording of an ambiguous abbreviation.
pub fn command(p: &Program) -> clap::Command {
    let cmd = clap::Command::new(p.name)
        .override_usage(p.usage)
        .about(p.about)
        // GNU has no `-h`/`-V`, and `--help` prints GNU's text, not clap's (`Program::help`),
        // so clap's own two are off. The core still treats a flag with the id `help` or
        // `version` as ending option processing (api-0.4).
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        // GNU takes any option again (`-c -c l`, `-b -b f`); clap's default is to refuse a
        // second occurrence of a flag.
        .args_override_self(true);
    let cmd = if p.takes_length() {
        cmd.arg(up::length())
    } else {
        cmd
    };
    let cmd = up::check_and_opts().into_iter().fold(cmd, |c, a| c.arg(a));
    let mut cmd = cmd.arg(up::tag()).arg(up::zero());
    if p.is_cksum() {
        cmd = cmd.arg(up::algorithm());
        cmd = up::cksum_flags().into_iter().fold(cmd, |c, a| c.arg(a));
        // accepted, not listed: `cksum --binary f` works, `--help` does not name them
        cmd = cmd.arg(up::binary().hide(true)).arg(up::text().hide(true));
    } else {
        cmd = cmd.arg(up::binary()).arg(up::text());
    }
    cmd.arg(flag(
        print::HELP,
        None,
        "help",
        "display this help and exit",
    ))
    .arg(flag(
        print::VERSION,
        None,
        "version",
        "output version information and exit",
    ))
    .arg(up::files())
}

/// The position of the last occurrence of a flag that was actually given, or `None`.
///
/// A flag that was never given has an index all the same — clap records one for its
/// implicit `false` default value, after every real argument — so `get_flag` gates it:
/// measured on `--tag -t --tag`, which gives `tag` at 3 (its last occurrence), `text` at 2
/// and `binary`, never given, at 4.
fn at(m: &ArgMatches, id: &str) -> Option<usize> {
    if !m.get_flag(id) {
        return None;
    }
    m.indices_of(id).and_then(|mut v| v.next_back())
}

/// Whether a flag the command may not have was given.
fn given(m: &ArgMatches, id: &str) -> bool {
    matches!(m.try_get_one::<bool>(id), Ok(Some(true)))
}

/// `error (0, 0, …)` lines then `error (EXIT_FAILURE, 0, …)`: `<prog>: <line>` each, no
/// Try line, status 1.
fn fatal(lines: &[String]) -> UsageError {
    let (last, earlier) = lines.split_last().expect("one line at least");
    let mut e = UsageError::fatal(last.clone(), 1);
    e.earlier = earlier.to_vec();
    e
}

/// `-l BITS` as GNU's option loop reads it (`xdectoumax` then `% 8`).
fn length_of(v: &OsStr) -> Result<u64, UsageError> {
    let s = v.to_string_lossy(); // lint: allow(lossy) quoted back in a message
    let bad = || fatal(&[format!("invalid length: {}", quote_arg(&s))]);
    let n: u64 = if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    } else {
        s.parse().map_err(|_| bad())?
    };
    if n % 8 != 0 {
        return Err(fatal(&[
            format!("invalid length: {}", quote_arg(&s)),
            "length is not a multiple of 8".into(),
        ]));
    }
    Ok(n)
}

/// `cksum -a TYPE` as argmatch reads it: exact names only, GNU's list on a miss.
fn algorithm_of(v: &OsStr) -> Result<Algo, UsageError> {
    let s = v.to_string_lossy(); // lint: allow(lossy) quoted back in a message
    if let Some(a) = Algo::from_cksum_name(&s) {
        return Ok(a);
    }
    let mut m = format!(
        "invalid argument {} for {}\nValid arguments are:",
        quote_arg(&s),
        quote_arg("--algorithm")
    );
    for n in CKSUM_NAMES {
        m.push_str(&format!("\n  - {}", quote_arg(n)));
    }
    Err(usage(&m))
}

/// `parse()`: GNU's option loop (`main`, `src/digest.c:1379-1469`) and the checks that
/// follow it (1520-1591), in that order.
pub fn parse(p: &Program, m: &clap::ArgMatches, _c: &ParseCtx) -> Result<ChecksumArgs, UsageError> {
    if m.get_flag(print::HELP) {
        return Ok(ChecksumArgs::Display(Display::Help));
    }
    if m.get_flag(print::VERSION) {
        return Ok(ChecksumArgs::Display(Display::Version));
    }
    if p.is_cksum() && given(m, DEBUG) {
        // the spec card's §3: which hardware implementation ran has no meaning here
        return Err(UsageError::unsupported("--debug"));
    }

    // The two options the loop checks where it meets them (`-a`'s argmatch, `-l`'s
    // `xdectoumax` and `% 8`), in argv order.
    let mut algo = p.default_algo();
    let mut algo_given = false;
    let mut length: u64 = 0;
    let mut length_given = false;
    let mut valued: Vec<(usize, u8, OsString)> = Vec::new();
    for (id, k) in [(ALGORITHM, 0u8), (LENGTH, 1)] {
        let has = if k == 0 {
            p.is_cksum()
        } else {
            p.takes_length()
        };
        if !has {
            continue;
        }
        if let (Ok(Some(vals)), Some(idx)) = (
            m.try_get_raw(id),
            m.indices_of(id).map(|i| i.collect::<Vec<_>>()),
        ) {
            for (v, i) in vals.zip(idx) {
                valued.push((i, k, v.to_os_string()));
            }
        }
    }
    valued.sort_by_key(|(i, _, _)| *i);
    for (_, k, v) in valued {
        if k == 0 {
            algo = algorithm_of(&v)?;
            algo_given = true;
        } else {
            length = length_of(&v)?;
            length_given = true;
        }
    }

    // GNU's loop, in argv order. Three options write one `int binary`: `-b` sets 1
    // (digest.c:1415-1417), `-t` sets 0 (1418-1420), `--tag` sets 1 (1448-1451); `--tag` also
    // sets `prefix_tag`, `cksum`'s `--untagged` clears it. Three more write one reporting
    // state: `--status` (1410-1414), `-w` (1421-1425) and `--quiet` (1429-1433) each set their
    // own flag and clear the other two. So what each ends with is what its last occurrence
    // wrote, and that is replayed here in argv order.
    let mut ordered: Vec<(usize, u8)> = Vec::new();
    for (id, k) in [
        (BINARY, 0u8),
        (TEXT, 1),
        (TAG, 2),
        (STATUS, 3),
        (WARN, 4),
        (QUIET, 5),
        (UNTAGGED, 6),
    ] {
        if given(m, id)
            && let Some(i) = at(m, id)
        {
            ordered.push((i, k));
        }
    }
    ordered.sort_unstable();
    // `cksum` prints tagged lines unless `--untagged` (`prefix_tag = true` for it)
    let mut tagged = p.is_cksum();
    let mut binary: Option<bool> = None; // GNU's `int binary`, -1 when none of the three came
    let (mut status, mut quiet, mut warn) = (false, false, false);
    for (_, k) in ordered {
        match k {
            0 => binary = Some(true),
            1 => binary = Some(false),
            2 => {
                binary = Some(true);
                tagged = true;
            }
            3 => {
                status = true;
                quiet = false;
                warn = false;
            }
            4 => {
                status = false;
                quiet = false;
                warn = true;
            }
            5 => {
                status = false;
                quiet = true;
                warn = false;
            }
            _ => tagged = false,
        }
    }
    let report = Report::new(status, quiet, warn);

    let check = m.get_flag(CHECK);
    let zero = m.get_flag(ZERO);
    let ignore_missing = m.get_flag(IGNORE_MISSING);
    let strict = m.get_flag(STRICT);
    let base64 = p.is_cksum() && given(m, BASE64);
    let raw = p.is_cksum() && given(m, RAW);

    // `cksum`'s and `b2sum`'s checks of the algorithm and the length (digest.c:1489-1518)
    if p.is_cksum() && length_given && !matches!(algo, Algo::Blake2b { .. }) {
        return Err(fatal(&[
            "--length is only supported with --algorithm=blake2b".into(),
        ]));
    }
    if length > u64::from(Algo::BLAKE2B_MAX_BITS) {
        let shown = m
            .get_one::<OsString>(LENGTH)
            .map(|v| v.to_string_lossy().into_owned()) // lint: allow(lossy) quoted back in a message
            .unwrap_or_default();
        return Err(fatal(&[
            format!("invalid length: {}", quote_arg(&shown)),
            format!(
                "maximum digest length for {} is {} bits",
                quote_arg("BLAKE2b"),
                Algo::BLAKE2B_MAX_BITS
            ),
        ]));
    }
    if let Algo::Blake2b { bits } = &mut algo
        && length != 0
    {
        *bits = length as u16;
    }
    if p.is_cksum() && check && algo_given && algo.is_checksum() {
        return Err(fatal(&[
            "--check is not supported with --algorithm={bsd,sysv,crc}".into(),
        ]));
    }
    if base64 && raw {
        return Err(usage("--base64 and --raw are mutually exclusive"));
    }

    // The nine checks after the loop, in GNU's order (digest.c:1520-1591), each of them
    // `usage (EXIT_FAILURE)`: status 1, not 2.
    if tagged && binary == Some(false) {
        return Err(usage(if p.is_cksum() {
            "--text mode is only supported with --untagged"
        } else {
            "--tag does not support --text mode"
        }));
    }
    if zero && check {
        return Err(usage(
            "the --zero option is not supported when verifying checksums",
        ));
    }
    if tagged && check && !p.is_cksum() {
        return Err(usage(
            "the --tag option is meaningless when verifying checksums",
        ));
    }
    if binary.is_some() && check {
        return Err(usage(
            "the --binary and --text options are meaningless when verifying checksums",
        ));
    }
    if ignore_missing && !check {
        return Err(usage(
            "the --ignore-missing option is meaningful only when verifying checksums",
        ));
    }
    if status && !check {
        return Err(usage(
            "the --status option is meaningful only when verifying checksums",
        ));
    }
    if warn && !check {
        return Err(usage(
            "the --warn option is meaningful only when verifying checksums",
        ));
    }
    if quiet && !check {
        return Err(usage(
            "the --quiet option is meaningful only when verifying checksums",
        ));
    }
    if strict && !check {
        return Err(usage(
            "the --strict option is meaningful only when verifying checksums",
        ));
    }

    let operands: Vec<OsString> = m
        .get_many::<OsString>(FILE)
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    if raw && operands.len() > 1 {
        // measured: `cksum --raw f g`, no Try line, status 1
        return Err(fatal(&[
            "the --raw option is not supported with multiple files".into(),
        ]));
    }
    let mode = if check {
        Mode::Check {
            ignore_missing,
            strict,
            report,
        }
    } else {
        Mode::Compute {
            tagged,
            // `if (!O_BINARY && binary < 0) binary = 0;` (digest.c:1593): an option-less run
            // is text mode, and only `-b` (or `--tag`) gives the `*`.
            binary: binary.unwrap_or(false),
            zero,
        }
    };
    let encoding = if raw {
        Encoding::Raw
    } else if base64 {
        Encoding::Base64
    } else {
        Encoding::Hex
    };
    Ok(ChecksumArgs::Run {
        operands,
        mode,
        algo,
        algo_given,
        length_given,
        encoding,
    })
}

/// One of GNU's `usage (EXIT_FAILURE)` diagnostics: `<prog>: <message>`, the "Try" line, and
/// status 1 — the same status the getopt errors the core reports use (measured: `-x` and
/// `--tag --text` both exit 1, so `USAGE_EXIT` is 1 for every program of the family).
fn usage(message: &str) -> UsageError {
    UsageError::new(message.to_string()).with_code(1)
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// `sha256sum`, the program the moved tests were written for.
    pub const SHA256: Program = Program {
        name: "sha256sum",
        family: Family::Fixed(Algo::Sha256),
        usage: "Usage: sha256sum [OPTION]... [FILE]...",
        about: "Print or check SHA256 (256-bit) checksums.",
        help: String::new,
        version: String::new,
    };
    pub const B2: Program = Program {
        name: "b2sum",
        family: Family::Blake2b,
        usage: "Usage: b2sum [OPTION]... [FILE]...",
        about: "Print or check BLAKE2b (512-bit) checksums.",
        help: String::new,
        version: String::new,
    };
    pub const CKSUM: Program = Program {
        name: "cksum",
        family: Family::Cksum,
        usage: "Usage: cksum [OPTION]... [FILE]...",
        about: "Print or verify checksums.",
        help: String::new,
        version: String::new,
    };

    pub fn matches_for(p: &Program, args: &[&str]) -> ArgMatches {
        let argv: Vec<OsString> = std::iter::once(p.name)
            .chain(args.iter().copied())
            .map(OsString::from)
            .collect();
        command(p)
            .try_get_matches_from(argv)
            .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
    }

    pub fn ctx_for(p: &Program, args: &[&str]) -> ParseCtx {
        ParseCtx {
            prog: p.name.into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn p(args: &[&str]) -> ChecksumArgs {
        parse(
            &SHA256,
            &matches_for(&SHA256, args),
            &ctx_for(&SHA256, args),
        )
        .expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        err_for(&SHA256, args)
    }

    fn err_for(pr: &Program, args: &[&str]) -> UsageError {
        match parse(pr, &matches_for(pr, args), &ctx_for(pr, args)) {
            Ok(a) => panic!("{args:?} → {a:?}"),
            Err(e) => e,
        }
    }

    fn run(args: &[&str]) -> (Vec<OsString>, Mode) {
        match p(args) {
            ChecksumArgs::Run { operands, mode, .. } => (operands, mode),
            ChecksumArgs::Display(d) => panic!("{args:?} → display {d:?}"),
        }
    }

    fn mode(args: &[&str]) -> Mode {
        run(args).1
    }

    /// The default: compute mode, text marker, newline ends, no operand (which `run()` reads
    /// as the stage input, as GNU's `*operand_lim++ = bad_cast ("-")` does).
    #[test]
    fn defaults() {
        let (ops, m) = run(&[]);
        assert!(ops.is_empty());
        assert_eq!(m, Mode::TEXT);
    }

    /// Every in-scope flag on its own.
    #[test]
    fn each_flag_alone() {
        assert_eq!(
            mode(&["-b"]),
            Mode::Compute {
                tagged: false,
                binary: true,
                zero: false
            }
        );
        assert_eq!(mode(&["--binary"]), mode(&["-b"]));
        assert_eq!(mode(&["-t"]), Mode::TEXT);
        assert_eq!(
            mode(&["--tag"]),
            Mode::Compute {
                tagged: true,
                binary: true,
                zero: false
            }
        );
        assert_eq!(
            mode(&["-z"]),
            Mode::Compute {
                tagged: false,
                binary: false,
                zero: true
            }
        );
        assert_eq!(mode(&["--zero"]), mode(&["-z"]));
        assert_eq!(mode(&["-c"]), Mode::CHECK);
        assert_eq!(mode(&["--check"]), Mode::CHECK);
        assert_eq!(
            mode(&["-c", "--ignore-missing"]),
            Mode::Check {
                ignore_missing: true,
                strict: false,
                report: Report::Normal,
            }
        );
        assert_eq!(
            mode(&["-c", "--strict"]),
            Mode::Check {
                ignore_missing: false,
                strict: true,
                report: Report::Normal,
            }
        );
        assert_eq!(mode(&["-c", "-w"]).report(), Report::Warning);
        assert_eq!(mode(&["-c", "--quiet"]).report(), Report::Quiet);
        assert_eq!(mode(&["-c", "--status"]).report(), Report::Status);
    }

    /// Combined short flags, long options with `=`, `--`, and abbreviations. `-tb` and
    /// `-bt` differ, and GNU's answer for both was measured: `-tb f` prints `*f`,
    /// `-bt f` prints ` f`, because the last of them writes the shared `int binary`.
    #[test]
    fn clusters_abbreviations_and_end_of_options() {
        assert!(mode(&["-tb"]).is_binary());
        assert!(!mode(&["-bt"]).is_binary());
        assert!(!mode(&["-b", "-t"]).is_binary());
        assert!(mode(&["-t", "-b"]).is_binary());
        assert_eq!(mode(&["--ta"]), mode(&["--tag"]));
        assert_eq!(mode(&["--ze"]), mode(&["-z"]));
        assert_eq!(mode(&["--ch"]), Mode::CHECK);
        // `-c -b` is a usage error (GNU checks the options after the loop), and the cluster
        // means the same thing: the same error, from the same state.
        assert_eq!(err(&["-cb", "l"]).message, err(&["-c", "-b", "l"]).message);
        assert_eq!(run(&["--", "-x"]).0, vec![OsString::from("-x")]);
        assert_eq!(run(&["-c", "--", "list"]).0, vec![OsString::from("list")]);
    }

    /// The reporting trio: the last of `--status`, `-w`, `--quiet` is the whole state,
    /// because each clears the other two (digest.c:1410-1433). Measured: `-c --quiet
    /// --status l` prints the `WARNING:` line, so `--status` lost; `-c --status --quiet l`
    /// prints nothing, so `--quiet` lost.
    #[test]
    fn reporting_trio_last_one_wins() {
        assert_eq!(mode(&["-c", "--status", "--quiet"]).report(), Report::Quiet);
        assert_eq!(
            mode(&["-c", "--quiet", "--status"]).report(),
            Report::Status
        );
        assert_eq!(mode(&["-c", "--status", "-w"]).report(), Report::Warning);
        assert_eq!(mode(&["-c", "-w", "--status"]).report(), Report::Status);
        assert_eq!(
            mode(&["-c", "-w", "--quiet", "--status", "-w"]).report(),
            Report::Warning
        );
        assert_eq!(
            mode(&["-c", "--status", "--status"]).report(),
            Report::Status
        );
        assert_eq!(mode(&["-c"]).report(), Report::Normal);
    }

    /// `--tag` writes `binary = 1` where it appears, so it only conflicts with a `--text`
    /// that comes after it: measured `--tag --text` is the error, `--text --tag` and
    /// `--tag -t -b` are not, `-t --tag -t` is.
    #[test]
    fn tag_and_text_in_order() {
        assert_eq!(mode(&["--text", "--tag"]), mode(&["--tag"]));
        assert_eq!(mode(&["--tag", "-t", "-b"]), mode(&["--tag"]));
        assert_eq!(
            err(&["--tag", "--text"]).message,
            "--tag does not support --text mode"
        );
        assert_eq!(
            err(&["-t", "--tag", "-t"]).message,
            "--tag does not support --text mode"
        );
        assert_eq!(err(&["--tag", "-t"]).code, Some(1));
    }

    /// The check-mode-only options outside `-c`, the compute-only ones inside it, and the
    /// order of the nine checks (digest.c:1520-1591).
    #[test]
    fn mode_conflicts() {
        assert_eq!(
            err(&["--ignore-missing"]).message,
            "the --ignore-missing option is meaningful only when verifying checksums"
        );
        assert_eq!(
            err(&["--status"]).message,
            "the --status option is meaningful only when verifying checksums"
        );
        assert_eq!(
            err(&["-w"]).message,
            "the --warn option is meaningful only when verifying checksums"
        );
        assert_eq!(
            err(&["--quiet"]).message,
            "the --quiet option is meaningful only when verifying checksums"
        );
        assert_eq!(
            err(&["--strict"]).message,
            "the --strict option is meaningful only when verifying checksums"
        );
        assert_eq!(
            err(&["-z", "-c", "l"]).message,
            "the --zero option is not supported when verifying checksums"
        );
        assert_eq!(
            err(&["-c", "-z", "l"]).message,
            "the --zero option is not supported when verifying checksums"
        );
        assert_eq!(
            err(&["-c", "--tag", "l"]).message,
            "the --tag option is meaningless when verifying checksums"
        );
        assert_eq!(
            err(&["-c", "-b", "l"]).message,
            "the --binary and --text options are meaningless when verifying checksums"
        );
        assert_eq!(
            err(&["-c", "-t", "l"]).message,
            "the --binary and --text options are meaningless when verifying checksums"
        );
        // … and an earlier check wins over a later one, as it does in `main`.
        assert_eq!(
            err(&["--tag", "--text", "-z", "-c", "l"]).message,
            "--tag does not support --text mode"
        );
        assert_eq!(
            err(&["-z", "-c", "--tag", "l"]).message,
            "the --zero option is not supported when verifying checksums"
        );
        for e in [&["--status"][..], &["-c", "-b", "l"][..]] {
            assert_eq!(err(e).code, Some(1), "{e:?}");
            assert!(err(e).hint, "GNU prints the Try line");
        }
    }

    /// Operands keep their order and their bytes, `-` among them.
    #[test]
    fn operands() {
        let (ops, _) = run(&["a", "-", "b b"]);
        assert_eq!(
            ops,
            vec![
                OsString::from("a"),
                OsString::from("-"),
                OsString::from("b b")
            ]
        );
        assert_eq!(run(&["-c", "l1", "l2"]).0.len(), 2);
        assert_eq!(p(&["--help"]), ChecksumArgs::Display(Display::Help));
        assert_eq!(p(&["--version"]), ChecksumArgs::Display(Display::Version));
        // `--help` ends option processing, so a later conflict is never seen (api-0.4).
        assert_eq!(
            parse(
                &SHA256,
                &matches_for(&SHA256, &["--help", "--tag", "--text"]),
                &ctx_for(&SHA256, &["--help", "--tag", "--text"])
            )
            .expect("parse"),
            ChecksumArgs::Display(Display::Help)
        );
        // `--` as an operand: `sha256sum -- -` hashes the standard input named by `-`.
        assert_eq!(run(&["--", "-"]).0, vec![OsString::from("-")]);
    }

    /// Repeating an option is legal, as it is in GNU (`-c -c l`, `-b -b f`).
    #[test]
    fn repeats_are_allowed() {
        assert_eq!(mode(&["-c", "-c"]), Mode::CHECK);
        assert!(mode(&["-b", "-b"]).is_binary());
        assert_eq!(mode(&["--tag", "--tag"]), mode(&["--tag"]));
        assert_eq!(mode(&["-z", "-z"]), mode(&["-z"]));
        assert_eq!(mode(&["-c", "-c", "--strict"]).report(), Report::Normal);
    }

    fn longs(pr: &Program) -> Vec<String> {
        command(pr)
            .get_arguments()
            .filter_map(|a| a.get_long().map(str::to_string))
            .collect()
    }

    /// `command()` is a valid clap definition, and its long options are GNU's, in GNU's
    /// order — which is what makes the core's ambiguity message list `--status` before
    /// `--strict`, as glibc does.
    #[test]
    fn command_is_gnus_table_in_gnus_order() {
        command(&SHA256).debug_assert();
        assert_eq!(
            longs(&SHA256),
            [
                "check",
                "ignore-missing",
                "quiet",
                "status",
                "warn",
                "strict",
                "tag",
                "zero",
                "binary",
                "text",
                "help",
                "version"
            ]
        );
        command(&B2).debug_assert();
        assert_eq!(longs(&B2)[0], "length");
        command(&CKSUM).debug_assert();
        assert_eq!(
            &longs(&CKSUM)[..],
            [
                "length",
                "check",
                "ignore-missing",
                "quiet",
                "status",
                "warn",
                "strict",
                "tag",
                "zero",
                "algorithm",
                "base64",
                "debug",
                "raw",
                "untagged",
                "binary",
                "text",
                "help",
                "version"
            ]
        );
    }

    fn run_of(pr: &Program, args: &[&str]) -> ChecksumArgs {
        parse(pr, &matches_for(pr, args), &ctx_for(pr, args)).expect("parse")
    }

    /// `b2sum -l` (measured): a multiple of 8, at most 512, `0` for 512; the two-line errors.
    #[test]
    fn b2sum_length() {
        assert_eq!(
            run_of(&B2, &["-l", "256"]).algo(),
            Some(Algo::Blake2b { bits: 256 })
        );
        assert_eq!(
            run_of(&B2, &["-l", "0"]).algo(),
            Some(Algo::Blake2b { bits: 512 })
        );
        assert_eq!(run_of(&B2, &[]).algo(), Some(Algo::Blake2b { bits: 512 }));
        let e = err_for(&B2, &["-l", "7"]);
        assert_eq!(e.earlier.len(), 1);
        assert!(e.earlier[0].starts_with("invalid length: "));
        assert_eq!(e.message, "length is not a multiple of 8");
        assert!(!e.hint);
        let e = err_for(&B2, &["-l", "520"]);
        assert!(e.message.starts_with("maximum digest length for "), "{e:?}");
        assert!(e.message.ends_with(" is 512 bits"));
        let e = err_for(&B2, &["-l", "x"]);
        assert!(e.earlier.is_empty() && e.message.starts_with("invalid length: "));
    }

    /// `cksum` (measured): crc by default, tagged digests, `--untagged`, `-t` only with it,
    /// `-l` only with blake2b, no `-c` with the three checksums, `--base64` xor `--raw`.
    #[test]
    fn cksum_options() {
        let c = |a: &[&str]| run_of(&CKSUM, a);
        assert_eq!(c(&[]).algo(), Some(Algo::Crc));
        assert_eq!(
            c(&["-a", "md5"]).mode(),
            Some(Mode::Compute {
                tagged: true,
                binary: false,
                zero: false
            })
        );
        assert_eq!(c(&["-a", "md5", "--untagged"]).mode(), Some(Mode::TEXT));
        // `--tag --untagged`: `--tag` set binary, so the untagged line has ` *`
        assert_eq!(
            c(&["-a", "md5", "--tag", "--untagged"]).mode(),
            Some(Mode::Compute {
                tagged: false,
                binary: true,
                zero: false
            })
        );
        assert_eq!(
            err_for(&CKSUM, &["-t", "f"]).message,
            "--text mode is only supported with --untagged"
        );
        assert_eq!(
            err_for(&CKSUM, &["-l", "256", "f"]).message,
            "--length is only supported with --algorithm=blake2b"
        );
        assert_eq!(
            c(&["-a", "blake2b", "-l", "256"]).algo(),
            Some(Algo::Blake2b { bits: 256 })
        );
        assert_eq!(
            err_for(&CKSUM, &["-c", "-a", "crc", "f"]).message,
            "--check is not supported with --algorithm={bsd,sysv,crc}"
        );
        let e = err_for(&CKSUM, &["--base64", "--raw", "-a", "md5", "f"]);
        assert_eq!(e.message, "--base64 and --raw are mutually exclusive");
        assert!(e.hint);
        let e = err_for(&CKSUM, &["-a", "bogus", "f"]);
        assert!(e.message.starts_with("invalid argument "), "{e:?}");
        assert!(e.message.contains("\nValid arguments are:\n  - "));
        assert_eq!(e.message.lines().count(), 13);
        assert!(e.hint);
        // `-c` without `-a` reads the tags
        match c(&["-c", "l"]) {
            ChecksumArgs::Run { algo_given, .. } => assert!(!algo_given),
            _ => unreachable!(),
        }
        assert!(matches!(
            c(&["-a", "md5", "--base64"]),
            ChecksumArgs::Run {
                encoding: Encoding::Base64,
                ..
            }
        ));
        assert!(
            err_for(&CKSUM, &["--debug"])
                .message
                .contains("not supported by gvnix")
        );
    }

    impl Mode {
        fn is_binary(self) -> bool {
            matches!(self, Mode::Compute { binary: true, .. })
        }
        fn report(self) -> Report {
            match self {
                Mode::Check { report, .. } => report,
                Mode::Compute { .. } => Report::Normal,
            }
        }
    }
}
