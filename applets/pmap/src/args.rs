//! The command line (spec card §2, §3): the flags `pmap` takes, the operands it takes,
//! and the order in which the reference checks them.
//!
//! procps-ng 4.0.4's `pmap` reads its options with `getopt_long`, so options and operands
//! may come in any order, `-XX` is `-X` twice (glibc hands two `X` results out of one
//! token, and the reference counts them: `-X` once is more-extended, twice most-extended),
//! and every message below is the reference's own, measured with
//! `cargo xtask gnu-run pmap -- <args>` on 2026-12-07 (card §7).
//!
//! The check order is the reference's, measured (procps-4.0.4 `pmap.c` 1107-1141, 1168-1185;
//! review round 1, job 293):
//!
//! 1. `-A`'s value parses (`pmap -A zz -dx` prints the range error, not the mutual
//!    exclusion one);
//! 2. the mutually exclusive options (`-c`, `-C`, `-d`, `-n`, `-N`, `-x`, `-X`) are not
//!    combined;
//! 3. `-n`/`-N` with `-p`/`-q`: `pmap: options -p, -q are mutually exclusive with -n, -N`;
//! 4. `-n`/`-N` with any operand: `pmap: too many arguments`;
//! 5. the rc-file options `-n`/`-N` are refused (card §3: out of scope) — they sit where
//!    the reference creates an rc file, before the operand check;
//! 6. an operand is present: nothing on the command line at all prints the usage text,
//!    anything else prints `pmap: argument missing` (both measured: `pmap` prints the
//!    usage, `pmap --` and `pmap -p` print the one line);
//! 7. the rc-file options `-c`/`-C` are refused there too (the reference reads the rc
//!    file at that point);
//! 8. every operand parses as a pid (pmap.c 1168-1185): a `/proc/` prefix is stripped and
//!    an operand that then does not start with a digit is skipped; else the operand must
//!    be `strtoul(walk, &endp, 0)` in full (base 0: `0x…` hex, a leading `0` octal) with
//!    `1 <= pid <= 0x7fffffff`, and anything else prints the usage text; if no operand
//!    survives, `pmap: library failed pids statistics`.
//!
//! `-r` (a SunOS compatibility flag the reference warns about and ignores, pmap.c
//! 1060-1061) is a hidden flag: the warning rides on every error of this module, and a
//! run that gets this far prints it from `run()`.

use gvnix_applet_api::prelude::*;

/// The reference's usage text, verbatim (procps-ng 4.0.4, `pmap` with no arguments; the
/// leading blank line and the trailing newline are the reference's own — measured).
pub const USAGE: &str = "\
Usage:
 pmap [options] PID [PID ...]

Options:
 -x, --extended              show details
 -X                          show even more details
            WARNING: format changes according to /proc/PID/smaps
 -XX                         show everything the kernel provides
 -c, --read-rc               read the default rc
 -C, --read-rc-from=<file>   read the rc from file
 -n, --create-rc             create new default rc
 -N, --create-rc-to=<file>   create new rc to file
            NOTE: pid arguments are not allowed with -n, -N
 -d, --device                show the device format
 -q, --quiet                 do not display header and footer
 -p, --show-path             show path in the mapping
 -A, --range=<low>[,<high>]  limit results to the given range

 -h, --help     display this help and exit
 -V, --version  output version information and exit

For more details see pmap(1).
";

/// The output format (card §2): which table the mappings print in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// `ADDR KBYTES PERM MAPPING` lines and the ` total  NNNNK` trailer.
    Default,
    /// `-x`: the smaps numbers, RSS and Dirty columns and the `total kB` footer.
    Extended,
    /// `-d`: offset and device columns and the `mapped: …` footer.
    Device,
    /// `-X`: the smaps fields the preset enables.
    More,
    /// `-XX`: every field the kernel reported.
    Most,
}

/// What the run prints instead of a process table (review round 2, job 316 item 3):
/// procps prints the usage text from inside its option loop and exits 0. The core's
/// clap help is not procps's, so [`command`] disables the automatic help flag and
/// [`parse`] records the request here; `run()` prints the text (args::USAGE).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
}

#[derive(Clone, Debug)]
pub struct PmapArgs {
    /// The PID operands, parsed by [`parse_pid_operand`] (pmap.c 1168-1185); the header
    /// line prints the thread group id from `/proc/<pid>/status` (`run.rs`).
    pub pids: Vec<u32>,
    pub format: Format,
    /// `-q`: no header line and no trailer (card §7.3).
    pub quiet: bool,
    /// `-p`: the mapping column keeps its full path.
    pub show_path: bool,
    /// `-A LOW,HIGH`: the address range a mapping must fall in (default: all of it).
    pub range_low: u64,
    pub range_high: u64,
    /// `-r`: the reference warns and ignores it (pmap.c 1060-1061); `run()` prints the
    /// warning when the parse got this far.
    pub ignored_r: bool,
    /// `-h`/`--help`: print procps's usage text on stdout and exit 0 (review round 2,
    /// job 316 item 3).
    pub display: Option<Display>,
}

/// `-A`'s value, as the reference parses it (`range_arguments`, pmap.c 766-793): each
/// side of the one comma is a `strtoul(..., 16)` — leading blanks skipped, an optional
/// sign (a minus wraps, `-1` is `ULONG_MAX`), `0x`/`0X` allowed, and an overflow
/// saturates at `ULONG_MAX`. An empty side keeps its default (`0` low, all high); a
/// side with anything left over fails with the whole value in the message.
fn parse_range(range: &str) -> Result<(u64, u64), UsageError> {
    // No comma: both bounds read the same text (pmap.c: `arg2 = arg1`). More than one
    // comma: the high side keeps the second comma, which no strtoul gets past.
    let (low_text, high_text) = match range.split_once(',') {
        Some((low, high)) => (low, high),
        None => (range, range),
    };
    let low = if low_text.is_empty() {
        0
    } else {
        parse_range_side(low_text, range)?
    };
    let high = if high_text.is_empty() {
        u64::MAX
    } else {
        parse_range_side(high_text, range)?
    };
    Ok((low, high))
}

fn parse_range_side(side: &str, range: &str) -> Result<u64, UsageError> {
    let bad = || UsageError::raw(format!("pmap: failed to parse argument: '{range}'\n"), 1);
    let bytes = side.as_bytes();
    let mut i = 0;
    // glibc's strtoul skips leading blanks (`isspace` in the C locale).
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let negative = match bytes.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let mut rest = &side[i..];
    if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        rest = hex;
    }
    let mut value = 0u64;
    let mut digits = 0;
    for c in rest.chars() {
        let digit = c.to_digit(16).ok_or_else(bad)?;
        // glibc saturates at ULONG_MAX (errno ERANGE, which pmap ignores).
        value = value.saturating_mul(16).saturating_add(u64::from(digit));
        digits += 1;
    }
    if digits == 0 {
        return Err(bad());
    }
    // A minus wraps the saturated value (glibc negates what strtoul accumulated).
    Ok(if negative {
        value.wrapping_neg()
    } else {
        value
    })
}

/// One PID operand, as pmap.c 1168-1185 reads it. `Ok(None)`: skipped (a `/proc/`
/// operand that does not lead to a digit); `Err(())`: the usage text (`usage(stderr)`).
fn parse_pid_operand(word: &str) -> Result<Option<u32>, ()> {
    let walk = match word.strip_prefix("/proc/") {
        // "user allowed to do: pmap /proc/PID": anything else is skipped, silently.
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest,
        Some(_) => return Ok(None),
        None => word,
    };
    if !walk.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(());
    }
    let (pid, rest) = strtoul_base0(walk);
    // `pid < 1ul || pid > 0x7ffffffful || *endp`.
    if !rest.is_empty() || !(1..=0x7fff_ffff).contains(&pid) {
        return Err(());
    }
    Ok(Some(pid as u32)) // the bound above lets this through without a failure path
}

/// glibc's `strtoul(walk, &endp, 0)`, base 0: leading blanks, an optional sign, `0x…`
/// hex or a leading `0` octal, else decimal. The value wraps at 2^64 as strtoul does;
/// `endp` is the first character the conversion did not consume. (Underscores are not
/// accepted: the reference's glibc takes them only in some bases and no case needs one.)
fn strtoul_base0(word: &str) -> (u64, &str) {
    let bytes = word.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let negative = match bytes.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let rest = &word[i..];
    let (radix, rest) =
        if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
            (16, hex)
        } else if let Some(oct) = rest.strip_prefix('0') {
            if oct.is_empty() {
                (10, rest) // a lone "0": decimal, so the rest is ""
            } else {
                (8, oct)
            }
        } else {
            (10, rest)
        };
    let mut value = 0u64;
    let mut end = rest.len();
    for (k, c) in rest.char_indices() {
        let digit = match c.to_digit(radix) {
            Some(d) => u64::from(d),
            None => break,
        };
        value = value.wrapping_mul(u64::from(radix)).wrapping_add(digit);
        end = k + c.len_utf8();
    }
    let value = if negative {
        value.wrapping_neg()
    } else {
        value
    };
    (value, &rest[end..])
}

pub fn command() -> clap::Command {
    clap::Command::new("pmap")
        .about("Report the memory map of processes")
        .infer_long_args(true)
        // a repeated option keeps its last value, as glibc's getopt loop does.
        .args_override_self(true)
        // `-h`/`--help` are the reference's own (procps prints its usage text on stdout
        // and exits 0, review round 2 job 316 item 3), not clap's: the automatic help
        // flag is disabled and the `help` arg below records the request.
        .disable_help_flag(true)
        .arg(
            clap::Arg::new("pid")
                .help("Process ID")
                .num_args(0..)
                .value_parser(clap::value_parser!(String)),
        )
        .arg(
            clap::Arg::new("extended")
                .short('x')
                .long("extended")
                .help("show details")
                .action(clap::ArgAction::SetTrue),
        )
        // `-XX` and `-X -X` both reach this counter as two: glibc's getopt hands two `X`
        // results out of the one token `-XX`, and the reference counts them.
        .arg(
            clap::Arg::new("more-extended")
                .short('X')
                // `-XX` rides on the same option twice (glibc's getopt, the reference);
                // naming it here is what makes `-h` list it (card §2).
                .help("show even more details (twice: -XX)")
                .action(clap::ArgAction::Count),
        )
        .arg(
            clap::Arg::new("device")
                .short('d')
                .long("device")
                .help("show the device format")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new("quiet")
                .short('q')
                .long("quiet")
                .help("do not display header and footer")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new("show-path")
                .short('p')
                .long("show-path")
                .help("show path in the mapping")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new("range")
                .short('A')
                .long("range")
                .num_args(1)
                .help("limit results to the given range <low>[,<high>]"),
        )
        // `-r` (SunOS compatibility): the reference warns and ignores it (pmap.c
        // 1060-1061). Hidden, so the usage text stays procps's; the warning rides on
        // the errors of [`parse`] and on the run itself.
        .arg(
            clap::Arg::new("ignored-r")
                .short('r')
                .action(clap::ArgAction::SetTrue)
                .hide(true),
        )
        // Out of scope (card §3): declared so `-h` lists them and the table is procps's,
        // refused in [`parse`].
        .arg(
            clap::Arg::new("read-rc")
                .short('c')
                .long("read-rc")
                .help("read the default rc")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new("read-rc-from")
                .short('C')
                .long("read-rc-from")
                .num_args(1)
                .help("read the rc from file"),
        )
        .arg(
            clap::Arg::new("create-rc")
                .short('n')
                .long("create-rc")
                .help("create new default rc")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new("create-rc-to")
                .short('N')
                .long("create-rc-to")
                .num_args(1)
                .help("create new rc to file"),
        )
        .arg(
            clap::Arg::new("help")
                .short('h')
                .long("help")
                .help("display this help and exit")
                .action(clap::ArgAction::SetTrue),
        )
}

/// The reference's `usage(stderr)` (pmap.c's `usage()` = the whole usage text): the same
/// raw error the no-operand case prints.
fn usage_error() -> UsageError {
    UsageError::raw(format!("\n{USAGE}"), 1)
}

/// The usage text after an option error (review round 1, job 293 item 8): the reference
/// prints its whole usage text there (`usage (stderr)` from getopt's error case), in
/// place of the core's "Try" line — the same shape as `applets/pgrep`.
pub fn usage_hint() -> Option<String> {
    Some(format!("\n{USAGE}"))
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<PmapArgs, UsageError> {
    let _ = c;
    // `-h`/`--help` first, as procps's option loop prints the usage text from inside
    // it and exits 0 before any check below (review round 2, job 316 item 3).
    if m.get_flag("help") {
        return Ok(PmapArgs {
            pids: Vec::new(),
            format: Format::Default,
            quiet: false,
            show_path: false,
            range_low: 0,
            range_high: u64::MAX,
            ignored_r: m.get_flag("ignored-r"),
            display: Some(Display::Help),
        });
    }
    // `-r`'s warning first on every error of this loop (pmap.c prints it while getopt
    // reads the line, before any check below).
    let warn_r = |e: UsageError| -> UsageError {
        if m.get_flag("ignored-r") {
            let mut e = e;
            e.message = format!(
                "pmap: option -r is ignored as SunOS compatibility\n{}",
                e.message
            );
            e
        } else {
            e
        }
    };
    let range: Option<&str> = m.get_one::<String>("range").map(String::as_str);
    let (range_low, range_high) = match range {
        Some(r) => parse_range(r).map_err(warn_r)?,
        None => (0, u64::MAX),
    };

    let extended = m.get_flag("extended");
    let x_count = m.get_count("more-extended");
    let device = m.get_flag("device");
    let quiet = m.get_flag("quiet");
    let show_path = m.get_flag("show-path");
    let read_rc = m.get_flag("read-rc");
    let read_rc_from = m.get_one::<String>("read-rc-from").is_some();
    let create_rc = m.get_flag("create-rc");
    let create_rc_to = m.get_one::<String>("create-rc-to").is_some();

    // The reference's order, measured (see the module docs). The seven options are
    // counted individually: two of *any* of them (including two rc options, `-c -C`) are
    // the mutual exclusion message.
    let exclusive = [
        read_rc,
        read_rc_from,
        device,
        create_rc,
        create_rc_to,
        extended,
        x_count > 0,
    ]
    .iter()
    .filter(|b| **b)
    .count();
    if exclusive >= 2 {
        return Err(warn_r(UsageError::raw(
            "pmap: options -c, -C, -d, -n, -N, -x, -X are mutually exclusive\n",
            1,
        )));
    }

    let operands: Vec<String> = m
        .get_many::<String>("pid")
        .map(|v| v.cloned().collect())
        .unwrap_or_default();

    // pmap.c 1110-1114: the rc-create options do not combine with -p/-q, and take no
    // operand; these checks come before the rc refusal and before the operand check.
    if (create_rc || create_rc_to) && (quiet || show_path) {
        return Err(warn_r(UsageError::raw(
            "pmap: options -p, -q are mutually exclusive with -n, -N\n",
            1,
        )));
    }
    if (create_rc || create_rc_to) && !operands.is_empty() {
        return Err(warn_r(UsageError::raw("pmap: too many arguments\n", 1)));
    }
    // `-n`/`-N` sit where the reference creates an rc file: refused before the operand
    // check (pmap.c 1116-1137), so `-n` alone is the refusal and `-c` alone is below.
    if create_rc || create_rc_to {
        return Err(warn_r(UsageError::raw(
            "pmap: config files are not supported\n",
            1,
        )));
    }

    if operands.is_empty() {
        // Nothing on the command line at all: the usage text. Anything else: the one line.
        return Err(warn_r(if c.args.is_empty() {
            usage_error()
        } else {
            UsageError::raw("pmap: argument missing\n", 1)
        }));
    }

    // `-c`/`-C` sit where the reference reads the rc file (pmap.c 1145-1160): after the
    // operand check, so `-c` alone is `argument missing` like the reference's.
    if read_rc || read_rc_from {
        return Err(warn_r(UsageError::raw(
            "pmap: config files are not supported\n",
            1,
        )));
    }

    // pmap.c 1163-1185: every operand is a pid or the usage text; a `/proc/…` operand
    // that does not lead to a digit is skipped, and if none survives the pids library
    // has nothing to fetch.
    let mut pids = Vec::new();
    for word in &operands {
        match parse_pid_operand(word) {
            Ok(Some(pid)) => pids.push(pid),
            Ok(None) => {}
            Err(()) => return Err(warn_r(usage_error())),
        }
    }
    if pids.is_empty() {
        return Err(warn_r(UsageError::raw(
            "pmap: library failed pids statistics\n",
            1,
        )));
    }

    let format = if extended {
        Format::Extended
    } else if device {
        Format::Device
    } else if x_count >= 2 {
        Format::Most
    } else if x_count == 1 {
        Format::More
    } else {
        Format::Default
    };

    Ok(PmapArgs {
        pids,
        format,
        quiet,
        show_path,
        range_low,
        range_high,
        ignored_r: m.get_flag("ignored-r"),
        display: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(argv: &[&str]) -> Result<PmapArgs, UsageError> {
        let m = command().try_get_matches_from(argv).expect("clap");
        // The core fills `args` with the words clap was given, without argv[0]; the
        // "nothing on the command line" test below needs them.
        let ctx = ParseCtx {
            args: argv[1..].iter().map(|w| OsString::from(*w)).collect(),
            ..ParseCtx::default()
        };
        parse(&m, &ctx)
    }

    /// The reference's flags, in the shapes glibc's getopt takes them.
    #[test]
    fn the_in_scope_flags_reach_the_args() {
        let a = parse_args(&["pmap", "-x", "-q", "-p", "-A", "1000,2000", "7"]).unwrap();
        assert_eq!(a.format, Format::Extended);
        assert!(a.quiet && a.show_path);
        assert_eq!((a.range_low, a.range_high), (0x1000, 0x2000));
        assert_eq!(a.pids, [7u32]);

        let a = parse_args(&["pmap", "-d", "7"]).unwrap();
        assert_eq!(a.format, Format::Device);
        let a = parse_args(&["pmap", "-X", "7"]).unwrap();
        assert_eq!(a.format, Format::More);
        // `-XX` is `-X` twice (glibc hands two `X` results out of one token).
        let a = parse_args(&["pmap", "-XX", "7"]).unwrap();
        assert_eq!(a.format, Format::Most);
        let a = parse_args(&["pmap", "-X", "-X", "7"]).unwrap();
        assert_eq!(a.format, Format::Most);
        let a = parse_args(&["pmap", "-XXX", "7"]).unwrap();
        assert_eq!(a.format, Format::Most);
        let a = parse_args(&["pmap", "7"]).unwrap();
        assert_eq!(a.format, Format::Default);
        // options after operands, as glibc's getopt permutes them.
        let a = parse_args(&["pmap", "7", "-q"]).unwrap();
        assert!(a.quiet);
    }

    /// The `-A` value forms the reference takes (uu/pmap/src/pmap.rs `uumain`).
    #[test]
    fn range_forms() {
        let a = parse_args(&["pmap", "-A", "0x1000", "7"]).unwrap();
        assert_eq!((a.range_low, a.range_high), (0x1000, 0x1000));
        let a = parse_args(&["pmap", "-A", ",2000", "7"]).unwrap();
        assert_eq!((a.range_low, a.range_high), (0, 0x2000));
        let a = parse_args(&["pmap", "-A", "1000,", "7"]).unwrap();
        assert_eq!((a.range_low, a.range_high), (0x1000, u64::MAX));
        let a = parse_args(&["pmap", "-A", "0X10", "7"]).unwrap();
        assert_eq!((a.range_low, a.range_high), (0x10, 0x10));
    }

    /// Item 6 of review round 1 (job 293): glibc's `strtoul(…, 16)` semantics — leading
    /// blanks skipped, an optional sign (a minus wraps), overflow saturates at
    /// `ULONG_MAX` instead of failing.
    #[test]
    fn range_saturates_and_signs() {
        let a = parse_args(&["pmap", "-A", " 1000", "7"]).unwrap();
        assert_eq!((a.range_low, a.range_high), (0x1000, 0x1000));
        // `-1`: ULONG_MAX (the saturated value, negated) — nothing falls in the range.
        let a = parse_args(&["pmap", "-A=-1", "7"]).unwrap();
        assert_eq!((a.range_low, a.range_high), (u64::MAX, u64::MAX));
        // Overflow saturates; 17 f's and 100 f's are the same value.
        for f in ["f".repeat(17), "f".repeat(100)] {
            let a = parse_args(&["pmap", "-A", &f, "7"]).unwrap();
            assert_eq!((a.range_low, a.range_high), (u64::MAX, u64::MAX), "{f}");
        }
        let a = parse_args(&["pmap", "-A", "+10", "7"]).unwrap();
        assert_eq!((a.range_low, a.range_high), (0x10, 0x10));
        // A blank inside the number is not skipped: the reference stops at it.
        let e = parse_args(&["pmap", "-A", "1 0", "7"]).unwrap_err();
        assert_eq!(e.message, "pmap: failed to parse argument: '1 0'\n");
    }

    /// Item 1 of review round 1 (job 293): the operand parses as `strtoul(…, 0)` with
    /// `1 <= pid <= 0x7fffffff` (base 0: `0x…` hex, a leading `0` octal); a `/proc/`
    /// operand that does not lead to a digit is skipped; anything else is the usage text;
    /// if no operand survives, the pids-library error.
    #[test]
    fn pid_operands() {
        let a = parse_args(&["pmap", "7", "0x10", "010", "/proc/9", "/proc/0x20"]).unwrap();
        assert_eq!(a.pids, [7, 0x10, 8, 9, 0x20]);

        // Each of these is pmap.c's `usage(stderr)` (measured, job 293).
        for w in [
            "abc",
            "0",
            "+1",
            "1abc",
            "2147483648",
            "4294967296",
            "",
            "1 abc",
            " 1",
            "1/2",
            "/proc/1/",
        ] {
            let e = parse_args(&["pmap", w]).unwrap_err();
            assert!(e.raw && e.code == Some(1), "{w:?}");
            assert!(e.message.starts_with('\n'), "{w:?}");
            assert!(
                e.message.contains("Usage:\n pmap [options] PID [PID ...]"),
                "{w:?}"
            );
        }
        // Two operands, the second bad: still the usage text, and no pid runs. A
        // leading minus reaches the operand parser only after `--`.
        let e = parse_args(&["pmap", "1", "abc"]).unwrap_err();
        assert!(e.message.starts_with('\n'), "{e:?}");
        let e = parse_args(&["pmap", "--", "-1"]).unwrap_err();
        assert!(e.message.starts_with('\n'), "{e:?}");

        // A skipped `/proc/…` operand leaves the run with what is left…
        let a = parse_args(&["pmap", "/proc/self", "5"]).unwrap();
        assert_eq!(a.pids, [5]);
        // …or with nothing: the pids library has nothing to fetch.
        for w in ["/proc/self", "/proc/"] {
            let e = parse_args(&["pmap", w]).unwrap_err();
            assert_eq!(e.message, "pmap: library failed pids statistics\n", "{w:?}");
        }
    }

    /// Item 9 of review round 1 (job 293): the reference's checks before the rc refusal.
    #[test]
    fn the_reference_checks_before_the_rc_refusal() {
        // `-n`/`-N` with `-p`/`-q` (pmap.c 1110-1112).
        for w in [&["-n", "-q"][..], &["-N", "f", "-p"]] {
            let e = parse_args(&[&["pmap"], w].concat()).unwrap_err();
            assert_eq!(
                e.message, "pmap: options -p, -q are mutually exclusive with -n, -N\n",
                "{w:?}"
            );
        }
        // `-n`/`-N` with a pid (pmap.c 1114-1115).
        for w in [&["-n", "7"][..], &["-N", "f", "7"]] {
            let e = parse_args(&[&["pmap"], w].concat()).unwrap_err();
            assert_eq!(e.message, "pmap: too many arguments\n", "{w:?}");
        }
        // `-c`/`-C` with no pid: `argument missing` (the rc read sits after the operand
        // check, pmap.c 1140-1141); `-n`/`-N` alone: the refusal, where the reference
        // would create the rc file.
        let e = parse_args(&["pmap", "-c"]).unwrap_err();
        assert_eq!(e.message, "pmap: argument missing\n");
        let e = parse_args(&["pmap", "-C", "/dev/null"]).unwrap_err();
        assert_eq!(e.message, "pmap: argument missing\n");
        let e = parse_args(&["pmap", "-n"]).unwrap_err();
        assert_eq!(e.message, "pmap: config files are not supported\n");
        let e = parse_args(&["pmap", "-N", "f"]).unwrap_err();
        assert_eq!(e.message, "pmap: config files are not supported\n");
    }

    /// Item 7 of review round 1 (job 293): `-r` warns first on every error, and a run
    /// that gets past the checks keeps the flag for `run()` to warn about.
    #[test]
    fn ignored_r() {
        let a = parse_args(&["pmap", "-r", "7"]).unwrap();
        assert!(a.ignored_r);
        assert_eq!(a.pids, [7]);
        // `-r` alone: the warning, then `argument missing`.
        let e = parse_args(&["pmap", "-r"]).unwrap_err();
        assert_eq!(
            e.message,
            "pmap: option -r is ignored as SunOS compatibility\npmap: argument missing\n"
        );
        // The warning also rides on the other errors.
        let e = parse_args(&["pmap", "-r", "-dx", "7"]).unwrap_err();
        assert_eq!(
            e.message,
            "pmap: option -r is ignored as SunOS compatibility\npmap: options -c, -C, -d, -n, -N, -x, -X are mutually exclusive\n"
        );
        // Without `-r` nothing changes.
        let a = parse_args(&["pmap", "7"]).unwrap();
        assert!(!a.ignored_r);
    }

    /// Card §7's measured messages, in the reference's order.
    #[test]
    fn the_reference_error_messages() {
        let e = parse_args(&["pmap"]).unwrap_err();
        assert!(e.raw);
        assert_eq!(e.code, Some(1));
        assert!(e.message.starts_with('\n'), "{:?}", e.message);
        assert!(e.message.contains("Usage:\n pmap [options] PID [PID ...]"));

        // flags but no operand: the one line, not the usage.
        let e = parse_args(&["pmap", "-p"]).unwrap_err();
        assert_eq!(e.message, "pmap: argument missing\n");
        // `--` counts as something on the command line.
        let e = parse_args(&["pmap", "--"]).unwrap_err();
        assert_eq!(e.message, "pmap: argument missing\n");

        // a bad range wins over the mutual exclusion one (measured: `-A zz -dx`).
        let e = parse_args(&["pmap", "-A", "zz", "-dx", "7"]).unwrap_err();
        assert_eq!(e.message, "pmap: failed to parse argument: 'zz'\n");
        let e = parse_args(&["pmap", "-A", "1,2,3", "7"]).unwrap_err();
        assert_eq!(e.message, "pmap: failed to parse argument: '1,2,3'\n");

        // the mutually exclusive options.
        for w in [
            &["-dx", "7"][..],
            &["-dX", "7"],
            &["-xX", "7"],
            &["-Xd", "7"],
            &["-x", "-X", "7"],
        ] {
            let e = parse_args(&[&["pmap"], w].concat()).unwrap_err();
            assert_eq!(
                e.message, "pmap: options -c, -C, -d, -n, -N, -x, -X are mutually exclusive\n",
                "{w:?}"
            );
        }

        // the rc options are out of scope (card §3): `-n`/`-N` take no operand and are
        // refused where the reference creates the rc file, `-c`/`-C` after the operand
        // check (job 293 item 9; see `the_reference_checks_before_the_rc_refusal`).
        let e = parse_args(&["pmap", "-c", "7"]).unwrap_err();
        assert_eq!(e.message, "pmap: config files are not supported\n");
        let e = parse_args(&["pmap", "-C", "f", "7"]).unwrap_err();
        assert_eq!(e.message, "pmap: config files are not supported\n");
        // and two rc options are the mutual exclusion message, as in the reference.
        let e = parse_args(&["pmap", "-c", "-C", "f", "7"]).unwrap_err();
        assert_eq!(
            e.message,
            "pmap: options -c, -C, -d, -n, -N, -x, -X are mutually exclusive\n"
        );
        let e = parse_args(&["pmap", "-n", "-N", "f", "7"]).unwrap_err();
        assert_eq!(
            e.message,
            "pmap: options -c, -C, -d, -n, -N, -x, -X are mutually exclusive\n"
        );
        // and `-c -x` is the mutual exclusion message, as in the reference.
        let e = parse_args(&["pmap", "-c", "-x", "7"]).unwrap_err();
        assert_eq!(
            e.message,
            "pmap: options -c, -C, -d, -n, -N, -x, -X are mutually exclusive\n"
        );
    }

    /// `-q` and `-p` are not in the mutually exclusive set (uu/pmap/src/pmap.rs: neither
    /// conflicts with the others).
    #[test]
    fn quiet_and_path_combine_with_every_format() {
        for w in [
            &["-q", "-p", "-x", "7"][..],
            &["-q", "-p", "-d", "7"],
            &["-q", "-p", "-X", "7"],
        ] {
            assert!(parse_args(&[&["pmap"], w].concat()).is_ok(), "{w:?}");
        }
    }

    /// Review round 2, job 316 item 3: `-h`/`--help` ask for the usage text on stdout
    /// with exit 0 (measured: `pmap -h`, `-hx`, `-h 1` and `--help` all print the
    /// no-operand usage error's text on stdout, status 0). They win over every other
    /// check, as procps prints from inside its option loop.
    #[test]
    fn help_is_a_display_request_not_an_error() {
        for w in [
            &["-h"][..],
            &["--help"],
            &["-hx"],
            &["-h", "1"],
            &["-h", "-A", "zz"],
            &["-A", "zz", "-h"],
            &["-d", "-X", "-h", "1"],
        ] {
            let a = parse_args(&[&["pmap"], w].concat())
                .unwrap_or_else(|e| panic!("{w:?}: {}", e.message));
            assert_eq!(a.display, Some(Display::Help), "{w:?}");
        }
    }
}
