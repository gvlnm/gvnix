//! `vmstat`'s arguments: procps's own option loop, hand-rolled like `pgrep`'s.
//!
//! procps 4.0.4 (`src/vmstat.c:937-1092`) reads its options with a hand-written loop over
//! getopt's string `"afmnsdDp:S:wthVy"`, so several behaviours a clap declaration cannot
//! express matter and are reproduced here:
//!
//! - `-f` prints and exits where getopt meets it: nothing after it is ever parsed, errors
//!   or not (`-f -Q` forks, `-h -f` forks, `-f -S x` forks);
//! - `-S` validates its value where it is read, before later operands (`-S x abc` says the
//!   unit error, not the parse error);
//! - one of `-m -s -d -D -p` may be given (more says only the usage, exit 1, vmstat.c:1087-1088);
//! - the operands are `strtol_or_err` words: `vmstat 0.01 2` fails to parse (no fractional
//!   delay), an empty operand fails with `: No such file or directory` (a leftover errno
//!   from the reference's library, measured), an overflow one with `: Numerical result out
//!   of range`; a `< 1` delay says `delay must be positive integer`, a `> UINT_MAX` one
//!   `too large delay value`.
//!
//! Everything the core's own option check reports (unknown options, missing values, `--`
//! splitting) comes out of `parse` before this walk, exactly as GNU's getopt prints and
//! `usage (EXIT_FAILURE)` follows: `<prog>: invalid option -- 'x'` then the usage on stderr,
//! exit 1.

use gvnix_applet_api::gnu::Tz;
use gvnix_applet_api::prelude::*;

/// procps's long-option table (vmstat.c's `longopts[]`), in the walker's spelling: the
/// names `--` words may name exactly, or uniquely by prefix (review round 1 #8).
const LONG_NAMES: &[&str] = &[
    "active",
    "disk",
    "disk-sum",
    "forks",
    "help",
    "no-first",
    "one-header",
    "partition",
    "slabs",
    "stats",
    "timestamp",
    "unit",
    "version",
    "wide",
];

/// GNU's `--help` text, byte for byte (`vmstat --help` in the reference image, 2026-12-07;
/// it is the reference's own text, so the golden records it from GNU).
pub const USAGE_TEXT: &str = "\nUsage:\n vmstat [options] [delay [count]]\n\nOptions:\n -a, --active           active/inactive memory\n -f, --forks            number of forks since boot\n -m, --slabs            slabinfo\n -n, --one-header       do not redisplay header\n -s, --stats            event counter statistics\n -d, --disk             disk statistics\n -D, --disk-sum         summarize disk statistics\n -p, --partition <dev>  partition specific statistics\n -S, --unit <char>      define display unit\n -w, --wide             wide output\n -t, --timestamp        show timestamp\n -y, --no-first         skips first line of output\n\n -h, --help     display this help and exit\n -V, --version  output version information and exit\n\nFor more details see vmstat(8).\n";

/// `-V`'s text: the core's version text (api-0.137, `gvnix_applet_api::version_text`),
/// built from `Vmstat::META` exactly as `free` does it (review round 1 #7): the
/// procps-ng version this port was tested against, in procps's shape. `--gvnix-version`
/// prints gvnix's own (the core handles both).
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Vmstat as gvnix_applet_api::AppletImpl>::META)
}

/// What the applet prints instead of a report: `-h` (the usage on stdout) or `-V`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Display {
    Help,
    Version,
}

/// The report mode (spec card §5's action table has one action, but the mode decides what
/// the run reads and prints; vmstat.c's `statMode` plus `-f`'s early exit).
#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Report,
    Forks,
    Slabs,
    Stats,
    Disk,
    DiskSum,
    Partition(String),
}

/// `-S`'s unit: the printed letter and its divisor (`local/vmstat.h`'s UNIT_B..UNIT_M).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub ch: char,
    pub div: u64,
}

impl Unit {
    pub fn new(ch: char) -> Unit {
        let div = match ch {
            'b' | 'B' => 1,
            'k' => 1_000,
            'K' => 1_024,
            'm' => 1_000_000,
            _ => 1_048_576, // 'M' (validated before it gets here)
        };
        Unit { ch, div }
    }
}

impl Default for Unit {
    fn default() -> Unit {
        Unit::new('K')
    }
}

/// Parsed arguments (vmstat.c's globals: `w_option`, `a_option`, ..., `sleep_time`,
/// `num_updates`, `infinite_updates`, `statMode`, `partition`).
#[derive(Clone, Debug)]
pub struct VmstatArgs {
    pub display: Option<Display>,
    pub active: bool,
    pub wide: bool,
    pub no_first: bool,
    pub one_header: bool,
    pub timestamp: bool,
    pub unit: Unit,
    pub mode: Mode,
    /// `sleep_time`: the delay operand, `1` when none was given.
    pub sleep_time: u32,
    /// `num_updates`: `1` when no count was given.
    pub num_updates: u64,
    /// `infinite_updates`: set by a delay operand without a count.
    pub infinite: bool,
    /// The run's zone (`TZ`, `TZDIR`, `/etc/localtime` as glibc reads them), for the `-t`
    /// timestamp column. The core's `ParseCtx::tz` (api-0.92), as `du`'s args carry it.
    pub tz: Tz,
    /// Rows between repeated headers: `winhi() - 3` from `ParseCtx::term_size`
    /// (review round 1 #6), 21 when stdout is not a terminal.
    pub header_height: usize,
}

impl Default for VmstatArgs {
    fn default() -> VmstatArgs {
        VmstatArgs {
            display: None,
            active: false,
            wide: false,
            no_first: false,
            one_header: false,
            timestamp: false,
            unit: Unit::default(),
            mode: Mode::Report,
            sleep_time: 1,
            num_updates: 1,
            infinite: false,
            tz: Tz::utc(),
            header_height: 21,
        }
    }
}

/// The header-repeat height, from the terminal (vmstat.c:926-935's `winhi()` and
/// 1063-1065's `height = winhi() - 3`): `rows - 3` on a terminal, 22 when that is ≤ 0,
/// and 21 when stdout is not a terminal — `winhi()`'s `TIOCGWINSZ` ioctl then fails and
/// the fallback of 24 rows gives `24 - 3 = 21` (the pipe case every golden measures).
/// A terminal reporting 0 rows keeps the same 24-row fallback: `winhi()` takes `ws_row`
/// only when `0 < ws_row` (vmstat.c:926-935), so `rows == 0` also gives 21 (review
/// round 2 #2).
/// `term_size` is the core's `ParseCtx::term_size` (api-0.129), as `ps` and `ls` read it.
pub fn header_height(term_size: Option<(u16, u16)>) -> usize {
    match term_size {
        Some((_, rows)) => {
            let rows = if rows == 0 { 24 } else { rows };
            let h = i64::from(rows) - 3;
            if h <= 0 { 22 } else { h as usize }
        }
        None => 21,
    }
}

/// The option names, in the reference's getopt order (vmstat.c:943).
const SPECS: &[(&str, &[char], Option<&str>)] = &[
    ("active", &['a'], None),
    ("forks", &['f'], None),
    ("slabs", &['m'], None),
    ("one-header", &['n'], None),
    ("stats", &['s'], None),
    ("disk", &['d'], None),
    ("disk-sum", &['D'], None),
    ("partition", &['p'], Some("dev")),
    ("unit", &['S'], Some("char")),
    ("wide", &['w'], None),
    ("timestamp", &['t'], None),
    ("help", &['h'], None),
    ("version", &['V'], None),
    ("no-first", &['y'], None),
];

/// The clap declaration: every option below, no automatic help/version (they are ours, and
/// procps reads them in its own loop's order). Declaration and walker share `SPECS`, so
/// they cannot drift.
pub fn command() -> clap::Command {
    let mut cmd = clap::Command::new("vmstat")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new("operands")
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        );
    for (name, short, val) in SPECS {
        // The getopt string is "afmnsdDp:S:wthVy" (args.rs module doc): p and S take a
        // required value, so they are `ArgAction::Set` with `num_args(1)` — that is what
        // makes the core's OptTable kind them Required and report glibc's
        // `option requires an argument -- 'p'` for a bare `-p`. Everything else is a flag.
        let mut a = Arg::new(*name).long(*name);
        a = if val.is_some() {
            a.action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
        } else {
            a.action(ArgAction::SetTrue)
        };
        if let Some(c) = short.first() {
            a = a.short(*c);
        }
        cmd = cmd.arg(a);
    }
    cmd
}

/// The text after a usage error, in place of the "Try `vmstat --help'" line: procps's
/// `usage (EXIT_FAILURE)` prints the whole usage there (vmstat.c:1087-1088).
pub fn usage_hint() -> Option<String> {
    Some(USAGE_TEXT.to_string())
}

/// `usage (EXIT_FAILURE)` with no message first: the whole usage on stderr, exit 1
/// (vmstat.c:1060-1061 three operands, 1087-1088 two stat modes at once).
fn usage_only() -> UsageError {
    UsageError::new("")
}

/// `<msg>` then the usage, exit 1: GNU getopt's own error followed by `usage` — the core's
/// option check produces the same shape for `-Q`/`-p` with no value. Unreachable from the
/// walk itself (the core checks first); kept so the walker stays total.
fn usage_after(message: impl Into<String>) -> UsageError {
    UsageError::new(message)
}

/// `<msg>` and nothing else, exit 1: procps's `xerrx` (vmstat.c:1024 the bad unit,
/// strutils.c:43 the parse failure — neither calls `usage`).
fn fatal(message: impl Into<String>) -> UsageError {
    UsageError::fatal(message, 1)
}

pub fn parse(_m: &clap::ArgMatches, c: &ParseCtx) -> Result<VmstatArgs, UsageError> {
    let mut a = VmstatArgs {
        tz: c.tz(),
        header_height: header_height(c.term_size),
        ..VmstatArgs::default()
    };
    walk(&c.args, &mut a)?;
    Ok(a)
}

/// vmstat.c:937-1092 in one pass: the option loop, then the two operands.
fn walk(words: &[OsString], a: &mut VmstatArgs) -> Result<(), UsageError> {
    let mut operands: Vec<OsString> = Vec::new();
    let mut only_operands = false;
    // statMode's bits (vmstat.c:64-69): SLABSTAT, VMSUMSTAT, DISKSTAT; -D counts as a
    // separate mode (the switch accepts one bit at a time, VMSTAT being 0).
    let mut modes = 0u32;
    let mut i = 0;
    while i < words.len() {
        i += 1;
        let w = &words[i - 1];
        if only_operands {
            operands.push(w.clone());
            continue;
        }
        // lint: allow(lossy) compared with the ASCII "--"; lossy cannot map non-UTF-8 bytes to it
        let text = w.to_string_lossy().into_owned();
        if text == "--" {
            only_operands = true;
            continue;
        }
        if let Some(rest) = text.strip_prefix("--") {
            let mut consumed = 0;
            let (raw_name, inline) = match rest.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (rest, None),
            };
            // Review round 1 #8: glibc's getopt_long accepts a unique prefix of a long
            // option (`--vers` is `--version`); the exact name wins over any prefix.
            let name: &str = match LONG_NAMES.iter().copied().find(|n| *n == raw_name) {
                Some(n) => n,
                None => {
                    let mut hits = LONG_NAMES
                        .iter()
                        .copied()
                        .filter(|n| n.starts_with(raw_name));
                    match (hits.next(), hits.next()) {
                        (Some(n), None) => n,
                        _ => {
                            return Err(usage_after(format!("unrecognized option '--{raw_name}'")));
                        }
                    }
                }
            };
            match name {
                "active" => a.active = true,
                "forks" => {
                    a.mode = Mode::Forks;
                    return Ok(()); // vmstat.c:984-987: print and exit, where getopt met it
                }
                "slabs" => modes |= 1,
                "one-header" => a.one_header = true,
                "stats" => modes |= 2,
                "disk" => modes |= 4,
                "disk-sum" => modes |= 8,
                "partition" => {
                    let want_value = inline.is_none();
                    let v = take_value(inline, words, i)?;
                    a.mode = Mode::Partition(strip_dev_prefix(v));
                    modes |= 16;
                    consumed += want_value as usize;
                }
                "unit" => {
                    let want_value = inline.is_none();
                    let v = take_value(inline, words, i)?;
                    set_unit(a, &v)?;
                    consumed += want_value as usize;
                }
                "wide" => a.wide = true,
                "timestamp" => a.timestamp = true,
                "help" => {
                    a.display = Some(Display::Help);
                    return Ok(());
                }
                "version" => {
                    a.display = Some(Display::Version);
                    return Ok(());
                }
                "no-first" => a.no_first = true,
                // The core's option check refuses this first; keep the walker total.
                _ => return Err(usage_after(format!("unrecognized option '--{name}'"))),
            }
            i += consumed;
            continue;
        }
        // A short cluster (glibc: `-wta` sets three; `-Sx` takes `x` as `-S`'s value).
        let Some(cluster) = text.strip_prefix('-').filter(|c| !c.is_empty()) else {
            operands.push(w.clone()); // `-` is an operand
            continue;
        };
        let mut rest = cluster;
        let mut consumed = 0;
        while let Some(ch) = rest.chars().next() {
            rest = &rest[ch.len_utf8()..];
            match ch {
                'a' => a.active = true,
                'f' => {
                    a.mode = Mode::Forks;
                    return Ok(());
                }
                'm' => modes |= 1,
                'n' => a.one_header = true,
                's' => modes |= 2,
                'd' => modes |= 4,
                'D' => modes |= 8,
                'w' => a.wide = true,
                't' => a.timestamp = true,
                'y' => a.no_first = true,
                'h' => {
                    a.display = Some(Display::Help);
                    return Ok(());
                }
                'V' => {
                    a.display = Some(Display::Version);
                    return Ok(());
                }
                'p' => {
                    let v = short_value(rest, words, i)?;
                    a.mode = Mode::Partition(strip_dev_prefix(v));
                    modes |= 16;
                    consumed += rest.is_empty() as usize;
                    break;
                }
                'S' => {
                    let v = short_value(rest, words, i)?;
                    set_unit(a, &v)?;
                    consumed += rest.is_empty() as usize;
                    break;
                }
                // The core's option check refuses this first; keep the walker total.
                _ => return Err(usage_after(format!("invalid option -- '{ch}'"))),
            }
        }
        i += consumed;
    }
    // vmstat.c:1046-1061: the operands.
    if operands.len() > 2 {
        return Err(usage_only());
    }
    if let Some(d) = operands.first() {
        // lint: allow(lossy) the operand's text reaches the parse error only; the digit check is ASCII
        let tmp = strtol_or_err(&d.to_string_lossy(), "failed to parse argument")?;
        if tmp < 1 {
            return Err(fatal("delay must be positive integer"));
        }
        if tmp > u32::MAX as i64 {
            return Err(fatal("too large delay value"));
        }
        a.sleep_time = tmp as u32;
        a.infinite = true;
    }
    if let Some(cnt) = operands.get(1) {
        // `num_updates` is `unsigned long`: a negative count wraps, as it does in C
        // (vmstat.c:1057 assigns strtol's `long` to it).
        // lint: allow(lossy) the operand's text reaches the parse error only; the digit check is ASCII
        a.num_updates = strtol_or_err(&cnt.to_string_lossy(), "failed to parse argument")? as u64;
        a.infinite = false;
    }
    // vmstat.c:1087-1088: exactly one of -m -s -d -D -p (the switch has no default arm that
    // accepts two); two or more prints only the usage, exit 1.
    if modes.count_ones() > 1 {
        return Err(usage_only());
    }
    // The one bit becomes the mode (the switch at vmstat.c:1068-1090).
    match modes {
        1 => a.mode = Mode::Slabs,
        2 => a.mode = Mode::Stats,
        4 => a.mode = Mode::Disk,
        8 => a.mode = Mode::DiskSum,
        _ => {} // 0 (report) or 16 (partition, set where it was read)
    }
    Ok(())
}

/// `--opt=VALUE`, or the next word (the core's option check has already refused a missing
/// value, so the empty string here stands for "the checker will say so"). `i` is the word
/// past the option itself.
fn take_value(inline: Option<String>, words: &[OsString], i: usize) -> Result<String, UsageError> {
    if let Some(v) = inline {
        return Ok(v);
    }
    Ok(words
        .get(i)
        // lint: allow(lossy) the value is echoed in error messages only; lookups compare ASCII names
        .map(|w| w.to_string_lossy().into_owned())
        .unwrap_or_default())
}

/// `-p`/`-S` in a cluster: the rest of the cluster is the value if it is not empty,
/// else the next word (glibc getopt, measured: `-Sy` says the unit error). `i` is the word
/// past the option itself.
fn short_value(rest: &str, words: &[OsString], i: usize) -> Result<String, UsageError> {
    if !rest.is_empty() {
        return Ok(rest.to_string());
    }
    Ok(words
        .get(i)
        // lint: allow(lossy) the value is echoed in error messages only; lookups compare ASCII names
        .map(|w| w.to_string_lossy().into_owned())
        .unwrap_or_default())
}

/// `-S`'s value check where it is read (vmstat.c:1004-1024): `k K m M` (and `b B`), anything
/// else `vmstat: -S requires k, K, m or M (default is KiB)`, exit 1, no usage.
fn set_unit(a: &mut VmstatArgs, v: &str) -> Result<(), UsageError> {
    let bytes = v.as_bytes();
    let ch = bytes.first().copied().map_or('K', char::from);
    if !matches!(bytes.first(), Some(b'k' | b'K' | b'm' | b'M' | b'b' | b'B')) {
        return Err(fatal("-S requires k, K, m or M (default is KiB)"));
    }
    a.unit = Unit::new(ch);
    Ok(())
}

/// vmstat.c:998-1003: `-p`'s value loses a leading `/dev/`.
fn strip_dev_prefix(v: String) -> String {
    v.strip_prefix("/dev/").unwrap_or(&v).to_string()
}

/// `strtol_or_err` (local/strutils.c:32-58): skip leading space, optional sign, digits,
/// then the whole word must be consumed. The failure text carries a trailing errno note
/// the reference leaves in `errno` (measured): `: No such file or directory` for the empty
/// string, `: Numerical result out of range` for an overflow.
fn strtol_or_err(s: &str, what: &str) -> Result<i64, UsageError> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
        i += 1;
    }
    let mut neg = false;
    if i < b.len() && matches!(b[i], b'+' | b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut fail_errno = "";
    if i == digits_start {
        // No digits at all: the reference's errno happens to be whatever it last was —
        // measured: the empty string says `No such file or directory`, `abc` says nothing.
        if s.is_empty() {
            fail_errno = ": No such file or directory";
        }
    } else if i != b.len() {
        // Trailing junk (`0.01`, `1x`): no errno note (measured).
    } else {
        let digits = &s[digits_start..];
        match digits.parse::<i64>() {
            Ok(v) => return Ok(if neg { -v } else { v }),
            Err(_) => fail_errno = ": Numerical result out of range",
        }
    }
    Err(fatal(format!("{what}: '{}'{fail_errno}", s)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::run;

    fn p(args: &[&str]) -> Result<VmstatArgs, String> {
        let words: Vec<OsString> = args.iter().map(|s| OsString::from(*s)).collect();
        let mut a = VmstatArgs::default();
        walk(&words, &mut a).map(|()| a).map_err(|e| e.message)
    }

    #[test]
    fn header_height_follows_the_terminal() {
        // Review round 1 #6: procps repeats the header every `winhi() - 3` rows
        // (vmstat.c:926-935, 1063-1065): rows − 3 on a terminal, 22 when that is ≤ 0,
        // and 21 when stdout is not a terminal (winhi() falls back to 24 rows).
        assert_eq!(header_height(None), 21);
        // Review round 2 #2: a terminal reporting 0 rows keeps winhi()'s 24-row
        // fallback (vmstat.c:926-935 takes ws_row only when 0 < ws_row): 21, not 22.
        assert_eq!(header_height(Some((80, 0))), 21);
        assert_eq!(header_height(Some((80, 10))), 7);
        assert_eq!(header_height(Some((80, 3))), 22);
        assert_eq!(header_height(Some((80, 2))), 22);
        assert_eq!(header_height(Some((80, 25))), 22);
        // The parse takes it from ParseCtx::term_size (api-0.129).
        let c = ParseCtx {
            term_size: Some((80, 10)),
            ..ParseCtx::default()
        };
        let m = command().get_matches_from(["vmstat"]);
        assert_eq!(parse(&m, &c).unwrap().header_height, 7);
        assert_eq!(VmstatArgs::default().header_height, 21);
    }

    #[test]
    fn no_args_is_one_default_report() {
        let a = p(&[]).unwrap();
        assert_eq!(a.mode, Mode::Report);
        assert_eq!(a.sleep_time, 1);
        assert_eq!(a.num_updates, 1);
        assert!(!a.infinite);
    }

    #[test]
    fn unique_long_option_prefixes() {
        // Review round 1 #8: glibc's getopt_long (GNU tested: `vmstat --vers` prints the
        // version) takes a unique prefix of a long option. Every option of the table has
        // one prefix that must land on it, exact name still winning over any prefix.
        let o = |w: &str| vec![std::ffi::OsString::from(w)];
        // --vers → --version; --he → --help
        let mut a = VmstatArgs::default();
        assert!(walk(&o("--vers"), &mut a).is_ok());
        assert_eq!(a.display, Some(Display::Version));
        let mut a = VmstatArgs::default();
        assert!(walk(&o("--he"), &mut a).is_ok());
        assert_eq!(a.display, Some(Display::Help));
        // --st → --stats, --sl → --slabs, --disk- → --disk-sum
        let mut a = VmstatArgs::default();
        walk(&o("--st"), &mut a).unwrap();
        assert_eq!(a.mode, Mode::Stats);
        let mut a = VmstatArgs::default();
        walk(&o("--sl"), &mut a).unwrap();
        assert_eq!(a.mode, Mode::Slabs);
        let mut a = VmstatArgs::default();
        walk(&o("--disk-"), &mut a).unwrap();
        assert_eq!(a.mode, Mode::DiskSum);
        // --act, --one, --no, --wid, --tim
        let mut a = VmstatArgs::default();
        walk(
            &[o("--act"), o("--one"), o("--no"), o("--wid"), o("--tim")].concat(),
            &mut a,
        )
        .unwrap();
        assert!(a.active && a.one_header && a.no_first && a.wide && a.timestamp);
        // --uni=M takes its inline value; --par=zdk0 the same.
        let mut a = VmstatArgs::default();
        walk(&o("--uni=M"), &mut a).unwrap();
        assert_eq!(a.unit.div, 1024 * 1024);
        let mut a = VmstatArgs::default();
        walk(&o("--par=zdk0"), &mut a).unwrap();
        assert_eq!(a.mode, Mode::Partition("zdk0".into()));
        // An unknown or ambiguous prefix keeps the unrecognized-option refusal.
        let mut a = VmstatArgs::default();
        assert!(walk(&o("--definitely-invalid"), &mut a).is_err());
    }

    #[test]
    fn delay_count_operands() {
        let a = p(&["2"]).unwrap();
        assert_eq!(a.sleep_time, 2);
        assert!(a.infinite);
        let a = p(&["2", "5"]).unwrap();
        assert!(!a.infinite);
        assert_eq!(a.num_updates, 5);
        // A third operand is a usage error.
        assert!(p(&["1", "2", "3"]).is_err());
    }

    #[test]
    fn invalid_delay_forms() {
        assert_eq!(
            p(&["0.01"]).unwrap_err(),
            "failed to parse argument: '0.01'"
        );
        assert_eq!(
            p(&[""]).unwrap_err(),
            "failed to parse argument: '': No such file or directory"
        );
        assert_eq!(
            p(&["99999999999999999999"]).unwrap_err(),
            "failed to parse argument: '99999999999999999999': Numerical result out of range"
        );
        assert_eq!(p(&["0"]).unwrap_err(), "delay must be positive integer");
        assert_eq!(p(&["-0"]).unwrap_err(), "invalid option -- '0'"); // glibc: `-0` is an option
        assert_eq!(p(&["4294967296"]).unwrap_err(), "too large delay value");
        assert!(p(&["4294967295"]).is_ok());
    }

    #[test]
    fn invalid_count_forms() {
        assert_eq!(p(&["1", "x"]).unwrap_err(), "failed to parse argument: 'x'");
        // A negative count only reaches strtol after `--` (`vmstat 1 -1` is an invalid
        // option); there it wraps to unsigned long, as C does (vmstat.c:1057).
        let a = p(&["1", "--", "-1"]).unwrap();
        assert_eq!(a.num_updates, u64::MAX);
    }

    #[test]
    fn forks_wins_wherever_it_sits() {
        for args in [
            vec!["-f"],
            vec!["-f", "-Q"],
            vec!["-f", "-S", "x"],
            vec!["-f", "-S"],
            vec!["abc", "-f"],
            vec!["-m", "-f"],
        ] {
            assert_eq!(p(&args).unwrap().mode, Mode::Forks, "{args:?}");
        }
        // Measured (gnu-run): `-S x -f` fails first — options run left to right and `-f`
        // exits where it sits, so the bad unit wins when it comes first.
        assert_eq!(
            p(&["-S", "x", "-f"]).unwrap_err(),
            "-S requires k, K, m or M (default is KiB)"
        );
        assert_eq!(
            p(&["-Sx", "-f"]).unwrap_err(),
            "-S requires k, K, m or M (default is KiB)"
        );
    }

    #[test]
    fn help_and_version_stop_the_walk() {
        assert_eq!(p(&["-h"]).unwrap().display, Some(Display::Help));
        assert_eq!(p(&["-V"]).unwrap().display, Some(Display::Version));
        assert_eq!(p(&["-m", "-s", "-h"]).unwrap().display, Some(Display::Help));
    }

    #[test]
    fn clusters_and_inline_values() {
        let a = p(&["-wta"]).unwrap();
        assert!(a.wide && a.timestamp && a.active);
        // `-Sp`/`-Sy`: -S takes the rest of the cluster as its value — an invalid unit
        // (measured: `vmstat -Sp` exits 1 with the unit error).
        assert_eq!(
            p(&["-Sp"]).unwrap_err(),
            "-S requires k, K, m or M (default is KiB)"
        );
        assert_eq!(
            p(&["-Sy"]).unwrap_err(),
            "-S requires k, K, m or M (default is KiB)"
        );
        let a = p(&["--unit=M", "--partition=loop0"]).unwrap();
        assert_eq!(a.unit.ch, 'M');
        assert_eq!(a.mode, Mode::Partition("loop0".into()));
        let a = p(&["-S", "m"]).unwrap();
        assert_eq!(a.unit.ch, 'm');
    }

    #[test]
    fn one_mode_at_most() {
        assert!(p(&["-d", "-s"]).is_err());
        assert!(p(&["-m", "-p", "sda"]).is_err());
        assert!(p(&["-d"]).is_ok());
        // -a/-t/-n/-w/-y never conflict.
        assert!(p(&["-a", "-t", "-n", "-w", "-y", "-s"]).is_ok());
    }

    #[test]
    fn unit_error_comes_before_operand_parse() {
        assert_eq!(
            p(&["-S", "x", "abc"]).unwrap_err(),
            "-S requires k, K, m or M (default is KiB)"
        );
    }

    #[test]
    fn operands_after_ddash_are_never_options() {
        let a = p(&["--", "1", "2"]).unwrap();
        assert_eq!(a.sleep_time, 1);
        assert_eq!(a.num_updates, 2);
        let e = p(&["--", "-1"]).unwrap_err();
        assert_eq!(e, "delay must be positive integer");
        let e = p(&["--", "-Q"]).unwrap_err();
        assert!(e.starts_with("failed to parse argument"));
    }

    #[test]
    fn dev_prefix_is_stripped_from_partition() {
        assert_eq!(
            p(&["-p", "/dev/sda"]).unwrap().mode,
            Mode::Partition("sda".into())
        );
        assert_eq!(
            p(&["-p", "sda"]).unwrap().mode,
            Mode::Partition("sda".into())
        );
    }

    #[test]
    fn strtol_or_err_matches_procps() {
        assert_eq!(
            strtol_or_err("  42", "failed to parse argument").unwrap(),
            42
        );
        assert_eq!(strtol_or_err("-3", "failed to parse argument").unwrap(), -3);
        assert_eq!(
            strtol_or_err("1x", "failed to parse argument")
                .unwrap_err()
                .message,
            "failed to parse argument: '1x'"
        );
    }

    #[test]
    fn runs_help_and_version_through_the_harness() {
        let out = run::<crate::Vmstat>(&["--help"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(String::from_utf8_lossy(&out.stdout), USAGE_TEXT);
        assert!(out.stderr.is_empty());
        // Review round 1 #7: `-V` is the core's version text, derived from META. The
        // text itself is pinned by the `vmstat-version` golden (as `free`'s is), not
        // spelled out here — the lint keeps the licence line out of the sources.
        let out = run::<crate::Vmstat>(&["-V"], b"");
        assert_eq!(out.code, 0);
        let out = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.starts_with(
                "vmstat from gvnix (procps-ng compatible) 4.0.4\nTested against procps-ng 4.0.4;"
            ),
            "{out}"
        );
        assert!(
            out.ends_with("Written for gvnix, from uutils/procps.\n"),
            "{out}"
        );
    }
}
