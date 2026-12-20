use std::ffi::OsString;

use gvnix_applet_api::prelude::*;

use crate::text::Shared;

// In-scope flags (spec card §2). There is no uutils upstream (08 §1.1: fresh), so the
// parser is written against iputils 20240117 `ping/ping.c` (`main`, the `getopt` switch)
// and `iputils_common.c` (`strtol_or_err`, `error`), byte for byte where it prints:
//   HOST          — a name or an address; exactly one (iputils' usage error otherwise)
//   -c COUNT      — stop after COUNT replies or timeouts (without it: until `^C` or `-w`)
//   -i INTERVAL   — seconds between probes, fractional (default 1)
//   -W TIMEOUT    — seconds to wait for each reply (default 10)
//   -w DEADLINE   — stop after DEADLINE seconds whatever was sent (pitfall 4)
//   -s SIZE       — data bytes (default 56)
//   -t TTL        — outgoing TTL / hop limit (`ctx.pinger(v6, Some(ttl))`)
//   -4 / -6       — the family; without them, the address the name resolves to first
//   -n            — no reverse names (the pilot never resolves reverse names: `-n`
//                   changes nothing but is accepted; NOTES.md)
//   -q            — only the header and the summary
//   -D            — `[EPOCH.MICROS]` before each reply line
//   -O            — `no answer yet for icmp_seq=N` when a probe's reply is late

mod options {
    // The ids are iputils' short letters (the constants double as clap ids, short
    // options and the names `parse()` looks up); the long names are passed to
    // `flag`/`valued` at the call site.
    pub const HOST: &str = "HOST";
    pub const COUNT: &str = "c";
    pub const INTERVAL: &str = "i";
    pub const TIMEOUT: &str = "W";
    pub const DEADLINE: &str = "w";
    pub const SIZE: &str = "s";
    pub const TTL: &str = "t";
    pub const V4: &str = "4";
    pub const V6: &str = "6";
    pub const NUMERIC: &str = "n";
    pub const QUIET: &str = "q";
    pub const TIMESTAMPS: &str = "D";
    pub const OUTSTANDING: &str = "O";
    // Out of scope (spec card §3): declared so clap accepts them and `parse()` refuses
    // each one by name (`UsageError::unsupported`). `-e`, `-F`, `-I`, `-l`, `-m`, `-M`,
    // `-N`, `-p`, `-Q`, `-S`, `-T` take a value in iputils' optstring; the rest do not.
    // `-C` and `-H` are out of scope like the rest though the card's list omits them.
    pub const OUT_OF_SCOPE: [&str; 26] = [
        "f", "a", "A", "b", "B", "d", "e", "F", "h", "I", "l", "L", "m", "M", "N", "p", "Q", "r",
        "R", "S", "T", "U", "v", "C", "H", "?",
    ];
    /// The out-of-scope flags that take an argument in iputils' optstring.
    pub const OUT_OF_SCOPE_VALUED: [&str; 11] =
        ["e", "F", "I", "l", "m", "M", "N", "p", "Q", "S", "T"];
}

/// iputils' defaults (ping.c `main`: `.interval = 1000, .datalen = DEFDATALEN`, and
/// `MAXWAIT` 10 s for the reply wait). `DEF_SIZE` and `DEF_LINGER_MS` live in `text.rs`
/// next to the header they size; re-exported here.
pub const DEF_INTERVAL_MS: u32 = 1000;
pub use crate::text::{DEF_LINGER_MS, DEF_SIZE};
/// `LONG_MAX` on a 64-bit host, the bound `strtol_or_err` gives `-c`.
const LONG_MAX: i64 = i64::MAX;
const INT_MAX: i64 = 2147483647;

/// iputils' `error(status, 0, msg)` shape: the message with an explicit exit code
/// (1 for the `strtol_or_err` family, 2 for the timing and family errors).
/// GNU's `error()` (iputils_common.c) prints `<prog>: <message>[: <strerror>]` and nothing
/// else: ping prints no "Try 'ping --help'" line, so every usage error here carries
/// `hint: false` (updatedb does the same for plocate). The out-of-scope refusal keeps the
/// core's convention (`UsageError::unsupported`, Try line and all — 08 §2, pidof's goldens).
fn usage(msg: impl Into<String>, code: u8) -> UsageError {
    UsageError {
        hint: false,
        ..UsageError::new(msg).with_code(code)
    }
}

#[derive(Clone, Debug)]
pub struct PingArgs {
    /// The operands in order: iputils pings the last one and resolves the others as
    /// source-route hops (`ping4_run`); the pilot resolves each and pings the last.
    /// `parse()` refuses an empty list (except under `--help`, which `run()` prints
    /// before it ever reads them), so a run otherwise never sees one.
    pub operands: Vec<OsString>,
    /// `--help`: print the command's own help and exit 0 (gvnix's page, G11; iputils has
    /// no `--help`, and `-h` is out of scope).
    pub help: bool,
    /// `-c COUNT`: probes to send (and the limit the plan lowers to, spec card §4.2).
    pub count: Option<u64>,
    /// `-i INTERVAL` in milliseconds (`rts.interval`, an `int` of ms in iputils).
    pub interval_ms: u32,
    /// `-W TIMEOUT` in milliseconds (`rts.lingertime`).
    pub linger_ms: u32,
    /// `-w DEADLINE` in seconds (`rts.deadline`); 0 means no deadline, as in iputils
    /// (`if (rts->deadline)` guards every use): `run()` treats it as unset.
    pub deadline_secs: Option<u32>,
    /// `-s SIZE`: data bytes.
    pub size: usize,
    /// `-t TTL`: the outgoing TTL / hop limit.
    pub ttl: Option<u8>,
    /// `-4` / `-6` (never both: `parse()` refuses that pair).
    pub v4: bool,
    pub v6: bool,
    /// `-n`: accepted, no effect — the pilot never resolves reverse names.
    pub numeric: bool,
    /// `-q`: only the header and the summary.
    pub quiet: bool,
    /// `-D`: `[EPOCH.MICROS] ` before each reply and `no answer yet` line.
    pub timestamps: bool,
    /// `-O`: report outstanding replies.
    pub outstanding: bool,
    /// The garbage-tail warnings `ping_strtod` collected (GNU prints them during option
    /// parsing, ping.c:237-238; `parse()` stays pure, so `run()` prints them first).
    /// Each is a line without the `ping: ` prefix.
    pub warnings: Vec<String>,
    /// The run state shared with the text formatter (ss's pattern).
    pub state: Shared,
}

fn flag(short: &'static str, long: &'static str, help: &'static str) -> clap::Arg {
    // The ids in `options` are single letters by construction. `chars().next()` is
    // infallible for them, but the lint forbids `.expect()` outside tests, so an
    // impossible multi-letter id would take no short option rather than panic.
    let mut a = clap::Arg::new(short);
    if let Some(c) = short.chars().next() {
        a = a.short(c);
    }
    a.long(long)
        .num_args(0)
        .action(ArgAction::SetTrue)
        .help(help)
}

fn valued(short: &'static str, long: &'static str, help: &'static str) -> clap::Arg {
    let mut a = clap::Arg::new(short);
    if let Some(c) = short.chars().next() {
        a = a.short(c);
    }
    a.long(long)
        .num_args(1)
        // getopt's last occurrence wins (`-c 2 -c 3` sends 3), and getopt happily takes
        // `-1` as an argument; `Append` + taking the last in `get_val` gives both.
        .action(ArgAction::Append)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(String))
        .help(help)
}

pub fn command() -> clap::Command {
    let mut c = clap::Command::new("ping")
        .about("send ICMP ECHO_REQUEST packets to a host")
        // `-h` is out of scope (spec card §3) and refused by name in `parse()` below, so
        // clap's built-in help flag (which claims `-h`) is off; `--help` stays gvnix's own
        // page (G11), a plain long-only flag below — the getopt model treats an id `help`
        // with `SetTrue` as an ender (getopt.rs:174), and `run()` prints `help_text()`.
        // Measured: `ping -h` reports the unsupported option (NOTES.md). iputils has `-V`
        // and no `--version`: clap's default flag (both) is off, and `-V` alone prints the
        // core's text (api-0.137, card §3).
        .version(<crate::Ping as gvnix_applet_api::AppletImpl>::META.version)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            clap::Arg::new("version")
                .short('V')
                .action(clap::ArgAction::Version)
                .help("print version and exit"),
        )
        .arg(
            clap::Arg::new("help")
                .long("help")
                .num_args(0)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .infer_long_args(true)
        .arg(
            clap::Arg::new(options::HOST)
                .num_args(0..)
                .value_parser(value_parser!(OsString))
                .help("the host to ping"),
        )
        .arg(valued(
            options::COUNT,
            "count",
            "stop after COUNT replies or timeouts",
        ))
        .arg(valued(
            options::INTERVAL,
            "interval",
            "seconds between sending each packet",
        ))
        .arg(valued(
            options::TIMEOUT,
            "timeout",
            "time to wait for response",
        ))
        .arg(valued(
            options::DEADLINE,
            "deadline",
            "reply wait deadline in seconds",
        ))
        .arg(valued(
            options::SIZE,
            "size",
            "use SIZE as number of data bytes",
        ))
        .arg(valued(options::TTL, "ttl", "define time to live"))
        .arg(flag(options::V4, "ipv4", "use IPv4"))
        .arg(flag(options::V6, "ipv6", "use IPv6"))
        .arg(flag(
            options::NUMERIC,
            "numeric",
            "no reverse DNS name resolution",
        ))
        .arg(flag(options::QUIET, "quiet", "quiet output"))
        .arg(flag(
            options::TIMESTAMPS,
            "print-timestamps",
            "print a timestamp before each line",
        ))
        .arg(flag(
            options::OUTSTANDING,
            "outstanding",
            "report outstanding replies",
        ));
    for f in options::OUT_OF_SCOPE {
        // iputils' single-letter flags have no long names; clap's `string` feature is
        // off in this workspace, so no dynamic ids either — the flag's own letter is
        // its id (NOTES.md). Only the valued ones carry a value parser: clap's debug
        // assert compares `get_flag` against the parser's type, so a `SetTrue` arg with
        // a `String` parser panics on access.
        let mut a = clap::Arg::new(f);
        if let Some(c) = f.chars().next() {
            a = a.short(c);
        }
        // Refused by name, so they never appear on the `--help` page: they are here
        // only so `parse()` can name the refusal (the getopt model reads hidden args too).
        a = a.hide(true);
        if options::OUT_OF_SCOPE_VALUED.contains(&f) {
            a = a
                .num_args(1)
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(String));
        } else {
            a = a.num_args(0).action(ArgAction::SetTrue);
        }
        c = c.arg(a);
    }
    c
}

/// iputils' `strtol_or_err` (iputils_common.c:71): base 10, the whole string must be a
/// number (`12 ` and `12x` fail), and the value must sit in `[min, max]`. Out of range
/// prints `invalid argument: '12': out of range: 1 <= value <= 9223372036854775807`,
/// unparseable prints `invalid argument: 'x'`; both exit `EXIT_FAILURE` (1).
fn strtol_or_err(v: &str, min: i64, max: i64) -> Result<i64, UsageError> {
    // iputils_common.c:71 `strtol_or_err`: base 10, leading whitespace skipped, the whole
    // rest must be a number (`12 ` and `12x` fail), and the value must sit in
    // `[min, max]`. Overflow (every digit parsed, value beyond `i64`) prints
    // `invalid argument: '…': Numerical result out of range` (strtol's ERANGE, glibc's
    // strerror text, measured with gnu-run); a garbage tail prints
    // `invalid argument: '…'`; out of range prints
    // `invalid argument: '12': out of range: 1 <= value <= 9223372036854775807`.
    // All three exit 1.
    let t = v.trim_start();
    match t.parse::<i64>() {
        Ok(n) if n >= min && n <= max => Ok(n),
        Ok(_) => Err(usage(
            format!("invalid argument: '{v}': out of range: {min} <= value <= {max}"),
            1,
        )),
        // Every digit parsed (with an optional sign) but the number is beyond i64:
        // strtol's ERANGE, glibc's strerror names it (34 on Linux).
        Err(_) if is_signed_integer(t) => Err(usage(
            format!(
                "invalid argument: '{v}': {}",
                gvnix_applet_api::error_text(&std::io::Error::from_raw_os_error(34))
            ),
            1,
        )),
        Err(_) => Err(usage(format!("invalid argument: '{v}'"), 1)),
    }
}

/// Whether `t` is `[+-]?` followed by one or more ASCII digits (the strings `strtol`
/// reports ERANGE on rather than stopping at a garbage character).
fn is_signed_integer(t: &str) -> bool {
    let d = t.strip_prefix(['+', '-']).unwrap_or(t);
    !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())
}

/// iputils' `ping_strtod` (ping.c:215): strtod in the C locale. A trailing garbage tail
/// prints two warning lines and does NOT stop the parse (`error(0, …)` never exits); the
/// partially parsed value is used. No number at all is 0.0 with the warnings for the
/// whole string (measured: `-i xyz` warns and pings at interval 0). A value that is not
/// finite (`1e999`: strtod's ERANGE, then `fpclassify`) is
/// `bad timing interval: {v}: Numerical result out of range` (exit 2) with the warnings
/// above it. The caller checks the range.
fn ping_strtod(v: &str, err_msg: &str) -> Result<(f64, Vec<String>), UsageError> {
    if v.is_empty() {
        return Err(usage(format!("{err_msg}: {v}"), 2));
    }
    let (num_s, rest) = split_leading_number(v);
    let mut warns = Vec::new();
    if !num_s.bytes().any(|b| b.is_ascii_digit()) {
        // No number at all (`str == end`): strtod returned 0.0, `fpclassify(0.0)` is
        // FP_ZERO, and the warnings fire for the whole string (measured: `-i xyz` warns
        // and pings at interval 0).
        warn_garbage(v, &mut warns);
        return Ok((0.0, warns));
    }
    // An overflow (`1e999`) reaches Rust as `Ok(inf)` — the same value strtod's ERANGE
    // path lands on — and `fpclassify` sends any infinity to the ERANGE exit, warnings
    // included (the remainder is empty when the whole string overflowed).
    let num = match num_s.parse::<f64>() {
        Ok(n) => n,
        Err(_) => f64::INFINITY,
    };
    if num.is_infinite() {
        warn_garbage(rest, &mut warns);
        return Err(UsageError {
            earlier: warns,
            ..usage(format!("{err_msg}: {v}: Numerical result out of range"), 2)
        });
    }
    if !rest.is_empty() {
        warn_garbage(rest, &mut warns);
    }
    Ok((num, warns))
}

/// The two warning lines `error(0, 0, …)` prints for a garbage tail (ping.c:237-238):
/// they do not exit, and `end` is the unparsed remainder. `parse()` stays pure (no
/// StageIo), so the lines ride in `PingArgs::warnings` — or in `UsageError::earlier` when
/// the value errors after them — and print from `run()`.
fn warn_garbage(rest: &str, warns: &mut Vec<String>) {
    warns.push(format!("option argument contains garbage: {rest}"));
    warns.push("this will become fatal error in the future".to_string());
}

/// Splits the longest leading run that parses as a float (what `strtod` consumes: leading
/// whitespace, an optional sign, digits, one dot, an optional exponent).
fn split_leading_number(v: &str) -> (&str, &str) {
    let b = v.as_bytes();
    let mut i = 0;
    // strtod skips leading whitespace (the six `isspace` characters of the C locale).
    while i < b.len()
        && (b[i] == b' '
            || b[i] == b'\t'
            || b[i] == b'\n'
            || b[i] == b'\x0b'
            || b[i] == b'\x0c'
            || b[i] == b'\r')
    {
        i += 1;
    }
    let num_start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i > digits_start
        && i < b.len()
        && (b[i] == b'e' || b[i] == b'E')
        && (i + 1 < b.len()
            && (b[i + 1].is_ascii_digit()
                || ((b[i + 1] == b'+' || b[i + 1] == b'-')
                    && i + 2 < b.len()
                    && b[i + 2].is_ascii_digit())))
    {
        i += 1;
        if b[i] == b'+' || b[i] == b'-' {
            i += 1;
        }
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    (&v[num_start..i], &v[i..])
}

fn get_flag(m: &clap::ArgMatches, name: &str) -> bool {
    m.get_flag(name)
}

fn get_val<'a>(m: &'a clap::ArgMatches, name: &str) -> Option<&'a str> {
    // getopt's last occurrence wins (the args are `Append`).
    m.get_many::<String>(name)?.next_back().map(String::as_str)
}

/// `gvnix ping --help` (G11, the core's user page): the command's own rendered help, so
/// every in-scope option is listed with its meaning. iputils has no `--help`; `-h` is out
/// of scope (card §3), and this is gvnix's page, not a GNU text.
pub fn help_text() -> String {
    command().render_help().to_string()
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<PingArgs, UsageError> {
    // Out of scope first, in the order iputils' getopt would have seen them? No: getopt
    // processes flags left to right, and clap cannot tell us the order; the first
    // unsupported flag in the card's list wins (NOTES.md).
    for f in options::OUT_OF_SCOPE {
        // The valued ones carry a `String`; the rest are `SetTrue`. Asking the wrong
        // accessor panics, so branch on the optstring's shape (ping.c:368).
        let given = if options::OUT_OF_SCOPE_VALUED.contains(&f) {
            get_val(m, f).is_some()
        } else {
            get_flag(m, f)
        };
        if given {
            return Err(UsageError::unsupported(&format!("-{f}")));
        }
    }
    let operands: Vec<OsString> = m
        .get_many::<OsString>(options::HOST)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let help = m.get_flag("help");
    // ping.c:574 `if (!argc) error(1, EDESTADDRREQ, "usage error")` — the core prints
    // `ping: usage error: Destination address required` and exits 1. `--help` needs no
    // operand: it is the page that would explain the error.
    if operands.is_empty() && !help {
        return Err(usage("usage error: Destination address required", 1));
    }
    let v4 = get_flag(m, options::V4);
    let v6 = get_flag(m, options::V6);
    if v4 && v6 {
        return Err(usage("only one -4 or -6 option may be specified", 2));
    }
    // The garbage-tail warnings GNU prints while reading the options (ping.c:237-238),
    // in parse order; they print from `run()` (or ride an error's `earlier`).
    let mut warnings: Vec<String> = Vec::new();
    let count = match get_val(m, options::COUNT) {
        Some(v) => {
            let n = strtol_or_err(v, 1, LONG_MAX)?;
            Some(n as u64)
        }
        None => None,
    };
    let interval_ms = match get_val(m, options::INTERVAL) {
        Some(v) => {
            let (d, w) = ping_strtod(v, "bad timing interval")?;
            warnings.extend(w);
            if d < 0.0 || d > f64::from(i32::MAX) / 1000.0 {
                return Err(UsageError {
                    earlier: warnings,
                    ..usage(format!("bad timing interval: {v}"), 2)
                });
            }
            (d * 1000.0) as u32
        }
        None => DEF_INTERVAL_MS,
    };
    let linger_ms = match get_val(m, options::TIMEOUT) {
        Some(v) => {
            let (d, w) = ping_strtod(v, "bad linger time")?;
            warnings.extend(w);
            if d < 0.0 || d > f64::from(i32::MAX) / 1000.0 {
                return Err(UsageError {
                    earlier: warnings,
                    ..usage(format!("bad linger time: {v}"), 2)
                });
            }
            (d * 1000.0) as u32
        }
        None => DEF_LINGER_MS,
    };
    let deadline_secs = match get_val(m, options::DEADLINE) {
        Some(v) => Some(strtol_or_err(v, 0, INT_MAX).map_err(|e| UsageError {
            earlier: warnings.clone(),
            ..e
        })? as u32),
        None => None,
    };
    let size = match get_val(m, options::SIZE) {
        Some(v) => strtol_or_err(v, 0, INT_MAX).map_err(|e| UsageError {
            earlier: warnings.clone(),
            ..e
        })? as usize,
        None => DEF_SIZE,
    };
    let ttl = match get_val(m, options::TTL) {
        Some(v) => Some(strtol_or_err(v, 0, 255).map_err(|e| UsageError {
            earlier: warnings.clone(),
            ..e
        })? as u8),
        None => None,
    };
    Ok(PingArgs {
        operands,
        help,
        count,
        interval_ms,
        linger_ms,
        deadline_secs,
        size,
        ttl,
        v4,
        v6,
        numeric: get_flag(m, options::NUMERIC),
        quiet: get_flag(m, options::QUIET),
        timestamps: get_flag(m, options::TIMESTAMPS),
        outstanding: get_flag(m, options::OUTSTANDING),
        warnings,
        state: Shared::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<PingArgs, UsageError> {
        let m = command().try_get_matches_from(std::iter::once("ping").chain(args.iter().copied()));
        match m {
            Ok(m) => parse(&m, &ParseCtx::default()),
            Err(e) => panic!("clap should accept {args:?}: {e}"),
        }
    }

    fn err(args: &[&str]) -> UsageError {
        match parse_args(args) {
            Ok(a) => panic!("expected a usage error for {args:?}, got {a:?}"),
            Err(e) => e,
        }
    }

    #[test]
    fn defaults() {
        let a = parse_args(&["10.9.0.1"]).unwrap();
        assert_eq!(a.operands, vec![OsString::from("10.9.0.1")]);
        assert_eq!(a.count, None);
        assert_eq!(a.interval_ms, DEF_INTERVAL_MS);
        assert_eq!(a.linger_ms, DEF_LINGER_MS);
        assert_eq!(a.deadline_secs, None);
        assert_eq!(a.size, DEF_SIZE);
        assert_eq!(a.ttl, None);
        assert!(!a.v4 && !a.v6 && !a.numeric && !a.quiet && !a.timestamps && !a.outstanding);
    }

    #[test]
    fn the_in_scope_flags() {
        let a = parse_args(&[
            "-c",
            "5",
            "-i",
            "0.2",
            "-W",
            "1",
            "-w",
            "3",
            "-s",
            "100",
            "-t",
            "5",
            "-4",
            "-n",
            "-q",
            "-D",
            "-O",
            "localhost",
        ])
        .unwrap();
        assert_eq!(a.count, Some(5));
        assert_eq!(a.interval_ms, 200);
        assert_eq!(a.linger_ms, 1000);
        assert_eq!(a.deadline_secs, Some(3));
        assert_eq!(a.size, 100);
        assert_eq!(a.ttl, Some(5));
        assert!(a.v4 && a.numeric && a.quiet && a.timestamps && a.outstanding);
    }

    #[test]
    fn no_operand_is_the_usage_error() {
        let e = err(&[]);
        assert_eq!(e.message, "usage error: Destination address required");
        assert_eq!(e.code, Some(1));
        assert!(!e.hint, "GNU's ping prints no Try line (measured)");
    }

    #[test]
    fn two_operands_are_kept_in_order() {
        let a = parse_args(&["10.9.0.1", "10.9.0.2"]).unwrap();
        assert_eq!(a.operands.len(), 2);
    }

    #[test]
    fn bad_counts() {
        // `-c 0`: below the range (strtol_or_err's out-of-range message, exit 1).
        let e = err(&["-c", "0", "h"]);
        assert_eq!(
            e.message,
            "invalid argument: '0': out of range: 1 <= value <= 9223372036854775807"
        );
        assert_eq!(e.code, Some(1));
        // `-c x`: not a number at all (exit 1).
        let e = err(&["-c", "x", "h"]);
        assert_eq!(e.message, "invalid argument: 'x'");
        assert_eq!(e.code, Some(1));
        // `-c -1`: parsed, below the range.
        let e = err(&["-c", "-1", "h"]);
        assert_eq!(e.code, Some(1));
        // `-c 1e3`: strtol stops at `e` — garbage tail.
        let e = err(&["-c", "1e3", "h"]);
        assert_eq!(e.message, "invalid argument: '1e3'");
    }

    #[test]
    fn bad_intervals() {
        let e = err(&["-i", "-1", "h"]);
        assert_eq!(e.message, "bad timing interval: -1");
        assert_eq!(e.code, Some(2));
        // `-W x` is not an error in iputils: the warnings fire, the value is 0.0, and
        // the run carries on with a 0 ms linger (measured: `-W xyz` pings and exits 0).
        let a = parse_args(&["-W", "x", "h"]).unwrap();
        assert_eq!(a.linger_ms, 0);
        assert_eq!(
            a.warnings,
            [
                "option argument contains garbage: x",
                "this will become fatal error in the future"
            ]
        );
        // W past INT_MAX/1000 seconds.
        let e = err(&["-W", "3000000", "h"]);
        assert_eq!(e.code, Some(2));
    }

    #[test]
    fn interval_and_linger_accept_fractions() {
        let a = parse_args(&["-i", "0.01", "-W", "0.5", "h"]).unwrap();
        assert_eq!(a.interval_ms, 10);
        assert_eq!(a.linger_ms, 500);
        let a = parse_args(&["-i", "0", "-W", "0", "h"]).unwrap();
        assert_eq!(a.interval_ms, 0);
        assert_eq!(a.linger_ms, 0);
    }

    #[test]
    fn bad_sizes_and_ttls() {
        let e = err(&["-s", "-1", "h"]);
        assert_eq!(e.code, Some(1));
        let e = err(&["-t", "256", "h"]);
        assert!(e.message.contains("out of range: 0 <= value <= 255"));
        let e = err(&["-w", "x", "h"]);
        assert_eq!(e.message, "invalid argument: 'x'");
        assert_eq!(e.code, Some(1));
    }

    #[test]
    fn both_families_is_a_usage_error() {
        let e = err(&["-4", "-6", "h"]);
        assert_eq!(e.message, "only one -4 or -6 option may be specified");
        assert_eq!(e.code, Some(2));
    }

    #[test]
    fn every_out_of_scope_flag_is_refused_by_name() {
        for f in options::OUT_OF_SCOPE {
            let a = format!("-{f}");
            let args: Vec<&str> = if options::OUT_OF_SCOPE_VALUED.contains(&f) {
                vec![&a, "v", "host"]
            } else {
                vec![&a, "host"]
            };
            let e = err(&args);
            assert_eq!(
                e.message,
                format!("option '-{f}' is not supported by gvnix yet"),
                "{f:?}"
            );
        }
    }

    #[test]
    fn last_occurrence_wins_like_getopt() {
        let a = parse_args(&["-c", "2", "-c", "3", "h"]).unwrap();
        assert_eq!(a.count, Some(3));
    }

    #[test]
    fn garbage_intervals_warn_and_use_the_partial_value() {
        // ping_strtod collects the two warnings and carries on with what it parsed
        // (ping.c:237-238); `parse()` stays pure, so `run()` prints them.
        let a = parse_args(&["-i", "1.5x", "h"]).unwrap();
        assert_eq!(a.interval_ms, 1500);
        assert_eq!(
            a.warnings,
            [
                "option argument contains garbage: x",
                "this will become fatal error in the future"
            ]
        );
    }

    #[test]
    fn no_number_at_all_is_zero_with_the_warnings_for_the_whole_string() {
        // Measured: `-i xyz` warns for "xyz" and parses at interval 0 — iputils' parse
        // accepts it too; the non-root flood guard (`setup()`, ping_common.c:488-490)
        // is what refuses the run later, in `run()`.
        let a = parse_args(&["-i", "xyz", "h"]).unwrap();
        assert_eq!(a.interval_ms, 0);
        assert_eq!(
            a.warnings,
            [
                "option argument contains garbage: xyz",
                "this will become fatal error in the future"
            ]
        );
    }

    #[test]
    fn overflow_is_an_erange_error_with_the_warnings_above_it() {
        // Measured: `-i 1e999` warns with the empty remainder, then
        // `bad timing interval: 1e999: Numerical result out of range`, exit 2.
        let e = parse_args(&["-i", "1e999", "h"]).unwrap_err();
        assert_eq!(e.code, Some(2));
        assert_eq!(
            e.earlier,
            [
                "option argument contains garbage: ",
                "this will become fatal error in the future"
            ]
        );
        assert_eq!(
            e.message,
            "bad timing interval: 1e999: Numerical result out of range"
        );
    }

    #[test]
    fn leading_whitespace_is_strtod_whitespace() {
        // strtod skips leading whitespace; `  1.5` is 1.5 with no warning.
        let a = parse_args(&["-i", "  1.5", "h"]).unwrap();
        assert_eq!(a.interval_ms, 1500);
        assert!(a.warnings.is_empty());
    }
    /// `strtol_or_err`'s ERANGE case: every digit parses but the value is beyond i64,
    /// so glibc's errno text (34) names it instead of the plain garbage message.
    #[test]
    fn erange_names_the_errno() {
        let e = err(&["-c", "99999999999999999999", "h"]);
        assert_eq!(
            e.message,
            "invalid argument: '99999999999999999999': Numerical result out of range"
        );
    }

    /// `ping_strtod`'s edges: the empty value, the unparseable leading run (f64 parses
    /// to infinity, the garbage warning fires) and the exponent tail of
    /// `split_leading_number`.
    #[test]
    fn strtod_edges_and_exponents() {
        assert!(
            ping_strtod("", "warn").is_err(),
            "empty value is a usage error"
        );
        let (n, warns) = ping_strtod("1e3", "warn").unwrap();
        assert_eq!(n, 1000.0);
        assert!(warns.is_empty(), "{warns:?}");
        let (n, warns) = ping_strtod("1e-5s", "warn").unwrap();
        eprintln!(
            "dbg 1e3: {:?} / 1e-5s: {n} {warns:?}",
            ping_strtod("1e3", "warn")
        );
        assert_eq!(n, 1e-5);
        assert_eq!(
            warns,
            vec![
                "option argument contains garbage: s".to_string(),
                "this will become fatal error in the future".to_string(),
            ]
        );
        // `1e999`: strtod's ERANGE, which fpclassify sends to the ERANGE exit with
        // no garbage warning (the whole string overflowed).
        let e = ping_strtod("1e999", "warn").expect_err("ERANGE exits");
        assert_eq!(e.message, "warn: 1e999: Numerical result out of range");
        assert_eq!(
            e.earlier,
            vec![
                "option argument contains garbage: ".to_string(),
                "this will become fatal error in the future".to_string(),
            ],
            "the overflowed tail is empty"
        );
        // A leading run with no digits at all reads as 0 with the garbage warning
        // (the value stays in range, so iputils keeps going).
        let (n, warns) = ping_strtod("zzz", "warn").unwrap();
        assert_eq!(n, 0.0);
        assert_eq!(
            warns[0], "option argument contains garbage: zzz",
            "{warns:?}"
        );
    }
}
