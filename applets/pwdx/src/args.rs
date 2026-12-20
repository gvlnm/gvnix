//! Argument parsing (docs/applets/pwdx.md §2, §7).
//!
//! procps's `pwdx` takes no criteria and no output options: its option loop is `getopt_long`
//! over `Vh` alone (pwdx.c), and everything else on the command line is a `PID…` operand. The
//! core's option walker (04 §2) checks the options, so this module only reads them: `-h` and
//! `-V` are the two ids the core's `OptTable` treats as ending the loop, which is exactly
//! what procps's loop does (`usage` and `exit` inside the loop, pwdx.c's `case 'h'`/`case 'V'`).
//!
//! The operands are *not* checked here. procps checks each one inside its second loop,
//! interleaved with the output (`pwdx 1 invalid` prints `1: …` and then fails on `invalid`,
//! measured), so the check lives in [`crate::run`] as `check_pid` below.

use gvnix_applet_api::prelude::*;

/// What `-h`/`--help` and `-V`/`--version` print: procps exits inside its option loop
/// (`usage()` for `-h`, the version line for `-V`), before the operand loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The parsed command line: the display option (which ends the run) or the operands.
#[derive(Clone, Debug)]
pub struct PwdxArgs {
    pub display: Option<Display>,
    /// The `PID…` operands, as typed: the `/proc/` prefix and any leading zeros are kept,
    /// because procps echoes the operand back exactly as written (`/proc/77: …`). Which of
    /// them name a process is [`crate::run`]'s business: procfs resolves only the canonical
    /// decimal spelling of the pid.
    pub operands: Vec<OsString>,
}

/// procps's usage text, byte for byte as the reference prints it: `cargo xtask gnu-run
/// pwdx -- -h` (stdout) and `cargo xtask gnu-run pwdx` (stderr, when no operand is given).
/// The leading newline is `USAGE_HEADER`'s own. `AppletImpl::usage_hint` hands it to the core
/// in place of the "Try" line (04 api-0.44): procps prints the whole usage after every option
/// error (pwdx.c's `usage(EXIT_FAILURE)` from the `case '?'` branch), so there is no "Try"
/// line of its own.
pub const USAGE_TEXT: &str = r#"
Usage:
 pwdx [options] pid...

Options:
 -h, --help     display this help and exit
 -V, --version  output version information and exit

For more details see pwdx(1).
"#;

/// What `-V`/`--version` prints: the core's text (08 §2, api-0.137), procps-ng 4.0.4 in procps's
/// shape (`pwdx from gvnix (procps-ng compatible) 4.0.4`, then gvnix's lines). procps's own
/// line is `pwdx from procps-ng 4.0.4`; procdiff's `version: true` cases compare the status
/// and stderr, G11 the text.
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Pwdx as gvnix_applet_api::AppletImpl>::META)
}

/// The text that follows a usage error, in place of the "Try `pwdx --help'" line: procps's
/// `usage()` prints the whole usage there (measured: `pwdx --definitely-invalid` is
/// `pwdx: unrecognized option '--definitely-invalid'` and then the usage, exit 1).
pub fn usage_hint() -> Option<String> {
    Some(USAGE_TEXT.to_string())
}

pub fn command() -> clap::Command {
    clap::Command::new("pwdx")
        .about("Report current working directory of a process")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        .arg(
            // `-h` and `-V` keep `SetTrue` under the ids the core's `OptTable` reads as the
            // options that end the loop (getopt.rs), as procps's loop ends there.
            Arg::new("help")
                .short('h')
                .long("help")
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new("operands")
                .action(ArgAction::Append)
                .value_name("PID")
                // the operands are bytes: `check_pid` reads the digits itself, and an operand
                // that is not UTF-8 is echoed back as it was typed
                .value_parser(value_parser!(OsString)),
        )
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<PwdxArgs, UsageError> {
    // procps's loop answers the option it reads first, and getopt reads a cluster (`-Vh`)
    // left to right: the first of the two flags on the command line wins (measured: `-Vh`
    // prints the version, `-hV` the usage). `index_of` is each flag's position.
    let display = if m.get_flag("help") && m.get_flag("version") {
        Some(if m.index_of("help") <= m.index_of("version") {
            Display::Help
        } else {
            Display::Version
        })
    } else if m.get_flag("help") {
        Some(Display::Help)
    } else if m.get_flag("version") {
        Some(Display::Version)
    } else {
        None
    };
    let operands: Vec<OsString> = m
        .get_many::<OsString>("operands")
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if display.is_none() && operands.is_empty() {
        // pwdx.c: `argc == 0` after the option loop prints the whole usage on stderr and
        // exits 1 (`usage(EXIT_FAILURE)`); an empty message is the usage alone (04 §5).
        return Err(UsageError::new(""));
    }
    Ok(PwdxArgs { display, operands })
}

/// procps's `check_pid_argument` (pwdx.c): a leading `/proc/` is stripped, then `strtol`
/// base 10, and the operand is a pid only when it converted without `errno` (`ERANGE`),
/// consumed at least one digit, left nothing behind, and is at least 1. `strtol` skips
/// leading white space and takes a `+`/`-` sign, so ` 1` and `+1` are pids and `-1` is not.
/// The result is the value as a `u64` (a `long` on x86-64): what the pid is *used* for, past
/// `u32::MAX`, is [`crate::run`]'s business — such a pid cannot name a process, so the
/// operand prints `No such process` like any other missing one.
pub fn check_pid(arg: &OsStr) -> Option<u64> {
    let b = arg.as_encoded_bytes();
    let s = b.strip_prefix(b"/proc/").unwrap_or(b);
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
        i += 1;
    }
    let neg = match s.get(i) {
        Some(b'+') => {
            i += 1;
            false
        }
        Some(b'-') => {
            i += 1;
            true
        }
        _ => false,
    };
    let digits = i;
    let mut acc: u128 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        acc = acc * 10 + u128::from(s[i] - b'0');
        if acc > i64::MAX as u128 {
            return None; // ERANGE
        }
        i += 1;
    }
    if i == digits || i != s.len() || neg || acc == 0 {
        return None; // no digits, trailing junk, a negative number, or 0: `pid < 1`
    }
    Some(acc as u64)
}

/// An operand that names a pid the kernel can resolve: [`check_pid`'s verdict, and the
/// operand is then the kernel's own spelling of that pid — canonical decimal, no leading
/// zero, no sign, no white space, `/proc/` stripped (procfs has a directory under exactly
/// that name, run.rs's step 2). [`crate::run`] and the text formatter (`text.rs`) both use
/// this one rule, so an operand refused for its spelling names no pid anywhere: it prints
/// `No such process` and it can never bind a row of another spelling of the same pid
/// (G12 round 2, measured: `pwdx 0P P` printed `0P: <cwd>`).
pub fn resolvable_pid(arg: &OsStr) -> Option<u64> {
    let pid = check_pid(arg)?;
    let b = arg.as_encoded_bytes();
    let spelling = b.strip_prefix(b"/proc/").unwrap_or(b);
    (spelling == pid.to_string().as_bytes()).then_some(pid)
}

#[cfg(test)]
pub(crate) fn parse_words(w: &[&str]) -> PwdxArgs {
    let c = command();
    let with_name = std::iter::once(OsString::from("pwdx"))
        .chain(w.iter().map(OsString::from))
        .collect::<Vec<_>>();
    let m = c
        .try_get_matches_from(with_name)
        .expect("the core would refuse this");
    parse(&m, &ParseCtx::default()).expect("parse")
}

#[cfg(test)]
pub(crate) fn parse_err(w: &[&str]) -> UsageError {
    let c = command();
    let with_name = std::iter::once(OsString::from("pwdx"))
        .chain(w.iter().map(OsString::from))
        .collect::<Vec<_>>();
    let m = c
        .try_get_matches_from(with_name)
        .expect("the core would refuse this");
    parse(&m, &ParseCtx::default()).expect_err("usage error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operands_come_through_as_typed() {
        let a = parse_words(&["77", "077", "/proc/1", "1"]);
        assert_eq!(
            a.operands
                .iter()
                .map(|o| OsStr::as_encoded_bytes(o.as_os_str()).to_vec())
                .collect::<Vec<Vec<u8>>>(),
            [b"77".as_slice(), b"077", b"/proc/1", b"1"]
        );
        assert_eq!(a.display, None);
    }

    #[test]
    fn help_and_version_end_the_run() {
        assert_eq!(parse_words(&["-h"]).display, Some(Display::Help));
        assert_eq!(parse_words(&["--help"]).display, Some(Display::Help));
        assert_eq!(parse_words(&["-V"]).display, Some(Display::Version));
        assert_eq!(parse_words(&["--version"]).display, Some(Display::Version));
        // an operand before the option does not stop the option from being read
        assert_eq!(
            parse_words(&["99999", "-V"]).display,
            Some(Display::Version)
        );
        // …and the operands are then never checked: procps exits inside its loop
        let a = parse_words(&["invalid", "-h"]);
        assert_eq!(a.display, Some(Display::Help));
    }

    #[test]
    fn a_cluster_sets_both_and_the_first_letter_wins() {
        // getopt reads a cluster left to right and exits at the first of them, so the
        // option read first is the one that prints (measured on the reference): `-Vh`
        // prints the version and `-hV` the usage, as the separate `-V -h` / `-h -V` do.
        assert_eq!(parse_words(&["-Vh"]).display, Some(Display::Version));
        assert_eq!(parse_words(&["-hV"]).display, Some(Display::Help));
        assert_eq!(parse_words(&["-V", "-h"]).display, Some(Display::Version));
        assert_eq!(parse_words(&["-h", "-V"]).display, Some(Display::Help));
    }

    #[test]
    fn no_operand_is_a_usage_error_with_the_usage_alone() {
        let e = parse_err(&[]);
        assert_eq!(e.messages().last().unwrap_or_default(), "");
        // no code of its own: the core takes `USAGE_EXIT` (1), as it takes it for every
        // usage error (04 §5).
        assert_eq!(e.code, None);
    }

    #[test]
    fn check_pid_is_strtol_base_10_with_the_proc_prefix() {
        // plain decimal pids
        assert_eq!(check_pid(OsStr::new("1")), Some(1));
        assert_eq!(check_pid(OsStr::new("77")), Some(77));
        // leading zeros: `strtol` takes them, and the operand is echoed as typed
        assert_eq!(check_pid(OsStr::new("077")), Some(77));
        // white space and a sign: glibc's `strtol` reads both
        assert_eq!(check_pid(OsStr::new(" 77")), Some(77));
        assert_eq!(check_pid(OsStr::new("+77")), Some(77));
        // the `/proc/` prefix, as procps strips it
        assert_eq!(check_pid(OsStr::new("/proc/77")), Some(77));
        assert_eq!(check_pid(OsStr::new("/proc/ 77")), Some(77));
        assert_eq!(
            check_pid(OsStr::new("9223372036854775807")),
            Some(9223372036854775807)
        );
    }

    #[test]
    fn check_pid_refuses_what_strtol_refuses() {
        for bad in [
            "", // nothing consumed
            "0",
            "+0",
            "-0", // pid < 1
            "-1",
            "-77", // negative
            "1x",
            "1 1",
            " 1 ", // trailing junk
            "invalid",
            "/proc/",
            "/proc/self",
            "/proc/0",
            "/proc/x1",
            "18446744073709551616",
            "99999999999999999999", // ERANGE
        ] {
            assert_eq!(check_pid(OsStr::new(bad)), None, "{bad:?} must be refused");
        }
    }

    #[test]
    fn resolvable_pid_adds_the_kernels_own_spelling() {
        // the canonical spellings still resolve, prefixed or not
        assert_eq!(resolvable_pid(OsStr::new("77")), Some(77));
        assert_eq!(resolvable_pid(OsStr::new("/proc/77")), Some(77));
        // every spelling `check_pid` takes but procfs does not names no pid (G12 round 2):
        // leading zeros, signs, white space
        for bad in [
            "077",
            "+77",
            " 77",
            "\t77",
            "/proc/077",
            "/proc/ 77",
            "00077",
        ] {
            assert_eq!(
                resolvable_pid(OsStr::new(bad)),
                None,
                "{bad:?} must name no pid"
            );
        }
        // and what `check_pid` refuses is refused here too
        assert_eq!(resolvable_pid(OsStr::new("0")), None);
        assert_eq!(resolvable_pid(OsStr::new("-1")), None);
        assert_eq!(resolvable_pid(OsStr::new("invalid")), None);
    }

    #[test]
    fn the_usage_and_version_texts_are_the_measured_bytes() {
        assert!(USAGE_TEXT.starts_with('\n') && USAGE_TEXT.ends_with("pwdx(1).\n"));
        assert!(USAGE_TEXT.contains(" -h, --help     display this help and exit\n"));
        assert!(
            version_text().starts_with("pwdx from gvnix (procps-ng compatible) 4.0.4\n"),
            "{}",
            version_text()
        );
    }
}
