//! Argument parsing: GNU `stty`'s hand-written `getopt` scan.
//!
//! Card §2 and §7. GNU's `main()` runs `getopt_long (argc - argi, argv + argi, "-agF:",
//! longopts, NULL)` in a loop that restarts after every setting word, then gates, then a
//! checking pass. The core's `getopt` module is a *validation* model for glibc usage wording,
//! not this scan, so the scan is modelled by hand here (`stty.c:1289`–`:1400`), measured
//! against GNU coreutils 9.4 on a fresh pseudo-terminal and a pipe:
//!
//! * `-a`/`--all`, `-g`/`--save`, `-F DEVICE`/`--file=DEVICE`/`--file DEVICE`, `--help`,
//!   `--version`. Long options abbreviate to a unique prefix (`--a`, `--s`, `--f`, `--h`,
//!   `--v`); `--fo` matches nothing and is a setting. A long option missing its argument
//!   (`--file`, `--f`) is itself the setting word.
//! * A word that is not an option is a **setting**. A short cluster whose first unknown
//!   character ends it (`-echo`) is one setting; a cluster with valid options before the
//!   unknown one (`-ad`) still applies those options and is *also* the setting `-ad`.
//! * `--` ends option scanning. Everything after it is dropped by GNU's second pass; the
//!   `--` itself is a setting word the second pass rejects (`raw --` is
//!   `invalid argument ‘--’`), while `drain --` leaves `noargs` set so the display runs.
//! * `-F`/`--file` take the next word verbatim, option-like or not (`-F -a` opens `-a`); a
//!   second `-F` that gets its argument is `only one device may be specified`.
//! * `--help`/`--version` win wherever they appear; the first one wins (`--help --version`
//!   prints help).
//!
//! The gates (`stty.c:1377`–`:1385`) and the display/apply split are reproduced exactly. The
//! setting analysis itself (`apply_settings`) is in `run.rs`.

use crate::{
    platform,
    settings::{self, IntArgError},
};
use gvnix_applet_api::prelude::*;

mod options {
    pub const OPERANDS: &str = "operands";
}

// ---------------------------------------------------------------------------
// GNU's `apply_settings` analysis (stty.c:1098): what one setting word means,
// and the errors the checking pass raises for it.
// ---------------------------------------------------------------------------

/// What one setting word asks for. `Control` carries its validated value word (the operand
/// after the name); `Rows`/`Cols`/`Line` take the operand after them as their value;
/// `Drain`'s bool is `reversed` (`-drain`: `TCSANOW`).
#[derive(Debug)]
pub enum Spec {
    Drain(bool),
    Mode(&'static settings::ModeInfo, bool),
    Control(&'static settings::ControlInfo, Vec<u8>),
    Rows,
    Cols,
    Size,
    Line,
    Speed,
    /// A `-g` recoverable string (card §2, pitfall 10).
    Recoverable,
}

/// GNU's `quote` (shell style): every operand is wrapped in `‘…’` (the reference runs in
/// `C.UTF-8`, so the quotes are the UTF-8 ones GNU prints), and bytes the charset cannot
/// show are C-escaped — GNU's locale style through the core's `quotearg` port, not a
/// lossy conversion (a `\xff` byte prints as `‘\377’`, not `‘<U+FFFD>’`).
pub fn quote(b: &[u8]) -> String {
    use gvnix_applet_api::{QuoteStyle, quote_name};
    quote_name(platform::os_from_bytes(b).as_os_str(), QuoteStyle::Locale)
}

/// `stty: invalid argument ‘X’` + the Try line (`error (0, 0, …)` + `usage`, stty.c:1155).
fn invalid_arg(what: &[u8]) -> UsageError {
    UsageError::new(format!("invalid argument {}", quote(what)))
}

/// `stty: missing argument to ‘X’` + the Try line (`check_argument`, stty.c:1099).
fn missing_arg(name: &str) -> UsageError {
    UsageError::new(format!("missing argument to {}", quote(name.as_bytes())))
}

/// `stty: invalid integer argument: ‘X’[: errno]`, no Try line (`xnumtoumax` dies with a
/// bare `error`, card §7 pitfall 5).
fn int_err(raw: &[u8], e: &IntArgError) -> UsageError {
    let what = quote(raw);
    let msg = match e.errno {
        Some(errno) => format!("invalid integer argument: {what}: {errno}"),
        None => format!("invalid integer argument: {what}"),
    };
    UsageError::fatal(msg, 1)
}

/// Card §3: the refusals, exit 1, nothing changed (`stty.c` never prints these; GNU
/// accepts what gvnix 0.1 does not implement). No Try line: the message is gvnix's own.
fn refused(word: &[u8], speed: bool) -> UsageError {
    let what = if speed {
        "setting the line speed"
    } else {
        "this setting"
    };
    UsageError::fatal(
        format!("{}: {} is not supported in gvnix 0.1", quote(word), what),
        1,
    )
}

/// GNU's dispatch for one setting word (`apply_settings`, stty.c:1098), with the checking
/// pass's errors. `checking` is GNU's flag: `rows`/`cols` parse their integer only in the
/// applying pass (`if (checking) continue;`), everything else validates in both.
pub fn analyze(word: &[u8], next: Option<&[u8]>, checking: bool) -> Result<Spec, UsageError> {
    let (w, rev) = match word.strip_prefix(b"-") {
        Some(rest) => (rest, true),
        None => (word, false),
    };
    let w = std::str::from_utf8(w).unwrap_or("");
    if w == "drain" {
        return Ok(Spec::Drain(rev));
    }
    for m in settings::MODE_INFO {
        if m.name == w {
            // GNU tests the dash before anything else about the row: a `-MODE` whose
            // table row has no REV is `invalid argument ‘-MODE’` (stty.c:1490's `REV`),
            // so `-crt` and `-dec` are invalid arguments, not card §3 refusals.
            if rev && !settings::mode_reversible(m) {
                return Err(invalid_arg(word));
            }
            if m.mtype == settings::ModeType::Combination && !settings::is_supported_combo(w) {
                return Err(refused(word, false));
            }
            return Ok(Spec::Mode(m, rev));
        }
    }
    // GNU (stty.c:1149) refuses a dashed word right after the mode table:
    // `if (!match_found && reversed)` -> `invalid argument ‘-WORD’` + the Try line.
    // Control characters, ispeed/ospeed, rows/cols, size, line, speed and bare bauds
    // all sit after it, so none is reachable with a leading `-`.
    if rev {
        return Err(invalid_arg(word));
    }
    for c in settings::CONTROL_INFO {
        if c.name == w {
            let val = next.ok_or_else(|| missing_arg(c.name))?;
            settings::check_control_char(c, val).map_err(|e| int_err(val, &e))?;
            return Ok(Spec::Control(c, val.to_vec()));
        }
    }
    // GNU's chain (stty.c:1177–): ispeed, ospeed, rows, cols, size, line, speed, baud, -g.
    match w {
        "ispeed" | "ospeed" => {
            let val = next.ok_or_else(|| missing_arg(w))?;
            if !settings::is_baud_name(&String::from_utf8_lossy(val)) {
                return Err(UsageError::new(format!(
                    "invalid {} {}",
                    if w == "ispeed" { "ispeed" } else { "ospeed" },
                    quote(val)
                )));
            }
            return Err(refused(word, true));
        }
        "rows" | "cols" | "columns" => {
            let val = next.ok_or_else(|| missing_arg(w))?;
            if !checking {
                settings::integer_arg(val, i32::MAX as u64).map_err(|e| int_err(val, &e))?;
            }
            return Ok(if w == "rows" { Spec::Rows } else { Spec::Cols });
        }
        "size" => return Ok(Spec::Size),
        "line" => {
            // `line` has no `checking` guard: its integer parses in both passes.
            let val = next.ok_or_else(|| missing_arg(w))?;
            settings::integer_arg(val, u64::MAX).map_err(|e| int_err(val, &e))?;
            return Ok(Spec::Line);
        }
        "speed" => return Ok(Spec::Speed),
        _ => {}
    }
    if settings::is_baud_name(w) {
        return Err(refused(word, true));
    }
    if settings::is_recoverable(word) {
        return Ok(Spec::Recoverable);
    }
    Err(invalid_arg(word))
}

/// `--help` / `--version`: `run` prints the text and exits 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// GNU's `enum output_type` (`stty.c:472`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Output {
    /// `display_changed`: speeds, `line`, deviations from `stty sane`.
    #[default]
    Changed,
    /// `-a`: everything, including the window size.
    All,
    /// `-g`: one recoverable line.
    Recoverable,
}

/// Parsed `stty` arguments.
#[derive(Clone, Debug)]
pub struct SttyArgs {
    /// `--help`/`--version` were given: `run` prints the text, exits 0.
    pub display: Option<Display>,
    /// Which display GNU's display gate runs (`stty.c:1413`).
    pub output: Output,
    /// `noargs`: no setting word was given, so the display runs even without `-a`/`-g`
    /// (`stty`, `stty drain`, `stty -drain`).
    pub noargs: bool,
    /// `-F DEVICE` verbatim; `None` uses the terminal on stdin.
    pub device: Option<OsString>,
    /// The setting words GNU's second pass walks — `argv` with the options cleared, in order,
    /// including `drain`/`-drain` and a trailing `--` (which the second pass rejects).
    pub operands: Vec<OsString>,
    /// Parallel to `operands` (G12 round 3): `values_blocked[i]` is set when the raw argv
    /// word right after operand `i` was an option GNU blanks (`-F PTY`, `--file=…`, …), so
    /// the setting at `i` has no value — the checking pass reports `missing argument`.
    pub values_blocked: Vec<bool>,
    /// The `line`-above-255 warnings GNU's checking pass prints (stty.c:1251 has no
    /// `checking` guard), in argument order, each without the `stty: ` prefix. `run`
    /// prints them before the device is opened; the applying pass warns once more per
    /// `line` word, so a bad word prints twice in total, as GNU does.
    pub checking_warnings: Vec<String>,
    /// [`ParseCtx::stdin_tty`]: whether the stage's stdin is a terminal.
    pub stdin_tty: bool,
    /// `screen_columns()`: the width `wrapf` wraps the display at (`stty.c:1837`).
    pub wrap_cols: usize,
}

impl SttyArgs {
    /// GNU's display gate `verbose_output || recoverable_output || noargs`
    /// (`stty.c:1413`): print rather than change.
    pub fn show(&self) -> bool {
        self.noargs || self.output != Output::Changed
    }
}

/// GNU's `command()` for the core's option table. `stty`'s arguments are data (setting words
/// that look like options), so — exactly like `expr` — every word is an operand and nothing
/// is validated here: the whole scan lives in [`parse`]. `VERBATIM_ARGS` stays `false`.
pub fn command() -> clap::Command {
    clap::Command::new("stty")
        .about("Print or change terminal characteristics.")
        .override_usage(
            "Usage: stty [-F DEVICE | --file=DEVICE] [SETTING]...\n  or:  stty \
             [-F DEVICE | --file=DEVICE] [-a|--all]\n  or:  stty [-F DEVICE | --file=DEVICE] \
             [-g|--save]",
        )
        .infer_long_args(true)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(options::OPERANDS)
                .num_args(0..)
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true),
        )
}

/// GNU's `--help` text, byte for byte (`stty --help` in `LC_ALL=C.UTF-8`, recorded from the
/// reference image; the only difference from upstream is the `--version` text, which 08 §2
/// keeps gvnix's own).
pub fn help_text() -> &'static str {
    include_str!("help/stty.txt")
}

/// The core's `--version` text (api-0.137, 08 §2): the reference's terms, never a
/// hand-written one (`applets/arch/src/args.rs` is the shape).
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Stty as gvnix_applet_api::AppletImpl>::META)
}

// ---------------------------------------------------------------------------
// The scan
// ---------------------------------------------------------------------------

/// GNU's long options (`stty.c:491`): `all`, `save`, `file`, `-debug`, `help`, `version`.
/// `-debug` (`DEV_DEBUG_OPTION`) is a GNU-internal debug flag, unreachable through `--debug`
/// (it would need `---debug`) and out of card §2's scope, so it is not matched here.
const LONG_OPTIONS: [&str; 5] = ["all", "save", "file", "help", "version"];

/// The mutable state the scan builds up.
#[derive(Default)]
struct Scan {
    verbose: bool,
    recoverable: bool,
    device: Option<OsString>,
    display: Option<Display>,
    noargs: bool,
    operands: Vec<OsString>,
    /// Parallel to `operands`: `blocked[i]` is set when the raw argv word right after
    /// operand `i` was a consumed option (GNU blanks it), so the setting has no value.
    blocked: Vec<bool>,
    end_of_options: bool,
}

/// What one word did to the scan.
enum Word {
    /// A complete option or option cluster: consume this word.
    Option,
    /// An option whose argument is the next word: consume this word and the next.
    OptionWithArg,
    /// A setting word: append to the operands.
    Setting,
    /// `--help`/`--version`: stop scanning.
    Display,
}

/// The unique prefix match glibc `getopt_long` makes for `name`. `None` when it matches no
/// option or more than one (ambiguous): the word is then a setting.
fn match_long(name: &[u8]) -> Option<&'static str> {
    let mut exact: Option<&'static str> = None;
    let mut prefix: Option<&'static str> = None;
    let mut count = 0;
    for cand in LONG_OPTIONS {
        let c = cand.as_bytes();
        if c == name {
            exact = Some(cand);
        } else if c.starts_with(name) {
            prefix = Some(cand);
            count += 1;
        }
    }
    if exact.is_some() {
        exact
    } else if count == 1 {
        prefix
    } else {
        None
    }
}

/// `-F`/`--file` got its argument: a second device is refused (`stty.c:1319`).
fn set_device(scan: &mut Scan, dev: OsString) -> Result<(), UsageError> {
    if scan.device.is_some() {
        return Err(UsageError::fatal("only one device may be specified", 1));
    }
    scan.device = Some(dev);
    Ok(())
}

/// One `--long[=arg]` word.
fn scan_long(
    rest: &[u8],
    argv: &[OsString],
    i: usize,
    scan: &mut Scan,
) -> Result<Word, UsageError> {
    let (name, inline) = match rest.iter().position(|&b| b == b'=') {
        Some(p) => (&rest[..p], Some(&rest[p + 1..])),
        None => (rest, None),
    };
    match match_long(name) {
        Some("all") => {
            scan.verbose = true;
            Ok(Word::Option)
        }
        Some("save") => {
            scan.recoverable = true;
            Ok(Word::Option)
        }
        Some("file") => match inline {
            Some(a) => {
                set_device(scan, crate::platform::os_from_bytes(a))?;
                Ok(Word::Option)
            }
            None => {
                // `--file` with no argument is itself the setting word (`stty: invalid
                // argument ‘--file’`).
                if i + 1 < argv.len() {
                    set_device(scan, argv[i + 1].clone())?;
                    Ok(Word::OptionWithArg)
                } else {
                    Ok(Word::Setting)
                }
            }
        },
        Some("help") => {
            scan.display = Some(Display::Help);
            Ok(Word::Display)
        }
        Some("version") => {
            scan.display = Some(Display::Version);
            Ok(Word::Display)
        }
        _ => Ok(Word::Setting),
    }
}

/// One `-xyz…` word: a short-option cluster. Valid options before an unknown character still
/// apply; the first unknown character (or a trailing `-F` with no argument) makes the whole
/// word a setting.
fn scan_short(
    chars: &[u8],
    argv: &[OsString],
    i: usize,
    scan: &mut Scan,
) -> Result<Word, UsageError> {
    let mut j = 0;
    while j < chars.len() {
        match chars[j] {
            b'a' => {
                scan.verbose = true;
                j += 1;
            }
            b'g' => {
                scan.recoverable = true;
                j += 1;
            }
            b'F' => {
                // `-FARG` takes the rest of the word; `-F` alone takes the next word.
                if j + 1 < chars.len() {
                    set_device(scan, crate::platform::os_from_bytes(&chars[j + 1..]))?;
                    return Ok(Word::Option);
                }
                if i + 1 < argv.len() {
                    set_device(scan, argv[i + 1].clone())?;
                    return Ok(Word::OptionWithArg);
                }
                return Ok(Word::Setting);
            }
            // An unknown short option: the whole word is one setting (`-echo`, `-da`).
            _ => return Ok(Word::Setting),
        }
    }
    Ok(Word::Option)
}

/// `drain`/`-drain` are settings that never clear `noargs` (`stty.c:1122`): with no other
/// setting they still print.
fn push_setting(scan: &mut Scan, word: &OsString) {
    let b = word.as_encoded_bytes();
    if b != b"drain" && b != b"-drain" {
        scan.noargs = false;
    }
    scan.operands.push(word.clone());
    scan.blocked.push(false);
}

/// GNU's scan loop (`stty.c:1322`–`:1372`): walk `argv`, applying `-a`/`-g`/`-F` and
/// collecting the setting words (everything that is not an option) into `operands`. The gates
/// and the checking pass come after.
fn scan(argv: &[OsString]) -> Result<Scan, UsageError> {
    let mut scan = Scan {
        noargs: true,
        ..Default::default()
    };

    let mut i = 0;
    // The operand whose value slot the next option word would blank (see the loop below).
    let mut last_operand: Option<usize> = None;
    while i < argv.len() {
        if scan.end_of_options {
            // GNU's second pass never reaches a word after `--`.
            break;
        }
        let word = &argv[i];
        let bytes = word.as_encoded_bytes();
        let before = scan.operands.len();

        let next = if bytes == b"--" {
            scan.operands.push(word.clone());
            scan.blocked.push(false);
            scan.end_of_options = true;
            None
        } else if let Some(rest) = bytes.strip_prefix(b"--") {
            match scan_long(rest, argv, i, &mut scan)? {
                Word::Option => None,
                Word::OptionWithArg => Some(i + 1),
                Word::Setting => {
                    push_setting(&mut scan, word);
                    None
                }
                Word::Display => Some(usize::MAX), // stop
            }
        } else if bytes.starts_with(b"-") && bytes.len() > 1 {
            match scan_short(&bytes[1..], argv, i, &mut scan)? {
                Word::Option => None,
                Word::OptionWithArg => Some(i + 1),
                Word::Setting => {
                    push_setting(&mut scan, word);
                    None
                }
                Word::Display => Some(usize::MAX),
            }
        } else {
            push_setting(&mut scan, word);
            None
        };

        // G12 round 3: GNU blanks the option words it parsed, and a setting's value is
        // the very next argv word — if that word was an option, the setting has no value
        // (`stty intr -F PTY ^X`: `missing argument to ‘intr’`, terminal unchanged).
        if scan.operands.len() > before {
            last_operand = Some(before);
        } else if !matches!(next, Some(usize::MAX))
            && let Some(k) = last_operand
        {
            scan.blocked[k] = true;
        }

        match next {
            Some(usize::MAX) => break,
            Some(skip) => i = skip + 1,
            None => i += 1,
        }
    }
    Ok(scan)
}

impl SttyArgs {
    /// GNU's scan over `argv[1..]`, then `--help`/`--version`, then the gates.
    pub fn parse(_m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<SttyArgs, UsageError> {
        let scan = scan(&ctx.args)?;

        // `--help`/`--version` short-circuit: GNU prints and exits before the gates.
        if let Some(d) = scan.display {
            return Ok(SttyArgs {
                display: Some(d),
                output: Output::Changed,
                noargs: true,
                device: scan.device,
                operands: Vec::new(),
                values_blocked: Vec::new(),
                checking_warnings: Vec::new(),
                stdin_tty: ctx.stdin_tty,
                wrap_cols: screen_columns(ctx),
            });
        }

        // The gates (`stty.c:1377`–`:1385`), both `error (EXIT_FAILURE, 0, …)`: no Try line.
        if scan.verbose && scan.recoverable {
            return Err(UsageError::fatal(
                "the options for verbose and stty-readable output styles are\n\
                 mutually exclusive",
                1,
            ));
        }
        if !scan.noargs && (scan.verbose || scan.recoverable) {
            return Err(UsageError::fatal(
                "when specifying an output style, modes may not be set",
                1,
            ));
        }

        // GNU's checking pass (`stty.c:1404`): every word is validated before the device
        // is opened, so an argument error outranks a not-a-terminal one. Pure: the
        // validation touches no terminal (settings::check_control_char / is_recoverable).
        // The pass also collects the `line`-above-255 warnings it prints (G12 round 2).
        let checking_warnings = if !scan.noargs {
            checking_pass(&scan.operands, &scan.blocked)?
        } else {
            Vec::new()
        };

        let output = if scan.verbose {
            Output::All
        } else if scan.recoverable {
            Output::Recoverable
        } else {
            Output::Changed
        };

        Ok(SttyArgs {
            display: None,
            output,
            noargs: scan.noargs,
            device: scan.device,
            operands: scan.operands,
            values_blocked: scan.blocked,
            checking_warnings,
            stdin_tty: ctx.stdin_tty,
            wrap_cols: screen_columns(ctx),
        })
    }
}

/// GNU's checking pass over the setting words: `analyze` each with `checking = true`,
/// consuming each value word with its name (`erase raw` validates `raw` as a value).
/// Returns the `line`-above-255 warnings in argument order (GNU prints them here, and
/// again in the applying pass — stty.c:1251 has no `checking` guard); an error carries
/// the warnings printed before it in `earlier` (api-0.81).
fn checking_pass(operands: &[OsString], blocked: &[bool]) -> Result<Vec<String>, UsageError> {
    let mut warnings: Vec<String> = Vec::new();
    let mut k = 0;
    while k < operands.len() {
        let w = operands[k].as_encoded_bytes();
        // G12 round 3: a value slot the scan blanked (the next argv word was an option)
        // is no value at all — `analyze` then reports GNU's `missing argument`.
        let next = if blocked.get(k).copied().unwrap_or(false) {
            None
        } else {
            operands.get(k + 1).map(|o| o.as_encoded_bytes())
        };
        let spec = match analyze(w, next, true) {
            Ok(spec) => spec,
            // A checking-pass error (an invalid argument, a card §3 refusal): the
            // warnings printed before it come out first, via `earlier`.
            Err(mut e) => {
                e.earlier = warnings;
                return Err(e);
            }
        };
        // GNU consumes the value word with its name (`check_argument` + `++k`).
        match &spec {
            Spec::Control(..) | Spec::Rows | Spec::Cols | Spec::Line => k += 1,
            _ => {}
        }
        if let Spec::Line = spec
            && let Some(val) = next
            // `analyze` parsed it already; a word that parses is `Ok` here too.
            && let Ok(v) = settings::integer_arg(val, u64::MAX)
            && u64::from(v as u8) != v
        {
            warnings.push(format!("invalid line discipline {}", quote(val)));
        }
        k += 1;
    }
    Ok(warnings)
}

// ---------------------------------------------------------------------------
// screen_columns (stty.c:1837)
// ---------------------------------------------------------------------------

/// `screen_columns()`: the width `wrapf` wraps at. GNU asks the **output** terminal for its
/// width (TIOCGWINSZ on stdout), else `$COLUMNS` (base 0, `0 < n <= INT_MAX`), else 80. The
/// core exposes stdout's size as [`ParseCtx::term_size`] when stdout is a terminal.
fn screen_columns(ctx: &ParseCtx) -> usize {
    if ctx.stdout_tty
        && let Some((cols, _rows)) = ctx.term_size
        && cols > 0
    {
        return cols as usize;
    }
    if let Some(v) = ctx.env_str("COLUMNS")
        && let Some(n) = parse_columns(v.as_bytes())
    {
        return n;
    }
    80
}

/// `$COLUMNS` as GNU reads it: `xstrtol (col_string, 0, …)` then `0 < n <= INT_MAX`. Any
/// trailing character is `LONGINT_INVALID_SUFFIX_CHAR`, so the whole string must be one number.
fn parse_columns(s: &[u8]) -> Option<usize> {
    let (n, end) = base0(s)?;
    if end != s.len() {
        return None;
    }
    if (1..=i32::MAX as i64).contains(&n) {
        Some(n as usize)
    } else {
        None
    }
}

/// A C `strtol (s, &end, 0)` value: leading whitespace, optional sign, then the base-0 radix
/// rule — `0x`/`0X` hex and `0b`/`0B` binary *only when a digit follows*, a leading `0` octal,
/// else decimal (`0o`/`0O` are **not** octal in glibc). Returns the value and the index one
/// past the last digit. `None` when there is no digit or the value overflows `i64`.
fn base0(s: &[u8]) -> Option<(i64, usize)> {
    let mut i = 0;
    while i < s.len() && s[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut radix = 10u32;
    if i < s.len() && s[i] == b'0' {
        if i + 2 < s.len()
            && matches!(s[i + 1], b'x' | b'X')
            && (s[i + 2] as char).is_ascii_hexdigit()
        {
            radix = 16;
            i += 2;
        } else if i + 2 < s.len()
            && matches!(s[i + 1], b'b' | b'B')
            && matches!(s[i + 2], b'0' | b'1')
        {
            radix = 2;
            i += 2;
        } else {
            // A leading `0` is octal; the `0` itself is the first digit parsed below.
            radix = 8;
        }
    }
    let start = i;
    let mut acc = 0i64;
    while i < s.len() {
        match (s[i] as char).to_digit(radix) {
            Some(d) => {
                acc = acc.checked_mul(radix as i64)?.checked_add(d as i64)?;
                i += 1;
            }
            None => break,
        }
    }
    if i == start {
        return None; // no digit
    }
    Some((if neg { -acc } else { acc }, i))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(args: &[&str]) -> ParseCtx {
        ParseCtx {
            prog: "stty".to_string(),
            args: args.iter().map(OsString::from).collect(),
            env: std::collections::BTreeMap::new(),
            stdout_tty: false,
            term_size: None,
            stdin_tty: false,
            cwd: PathBuf::from("/"),
            options_cut: false,
            localtime: Default::default(),
        }
    }

    /// Parse through the crate's own command with explicit argv. Never
    /// `Command::get_matches()`: that reads the test harness's own arguments, which the
    /// gate's `cargo test --quiet` passes as `--quiet`.
    fn clap_of(args: &[&str]) -> clap::ArgMatches {
        let argv: Vec<OsString> = std::iter::once(OsString::from("stty"))
            .chain(args.iter().map(OsString::from))
            .collect();
        command().get_matches_from(argv)
    }

    fn args_of(args: &[&str]) -> SttyArgs {
        let c = ctx(args);
        SttyArgs::parse(&clap_of(args), &c).unwrap()
    }

    /// The raw [`Scan`] outcome, before the gates and the checking pass.
    fn scan_of(args: &[&str]) -> Scan {
        let c = ctx(args);
        scan(&c.args).unwrap()
    }

    #[test]
    fn bare_stty_is_noargs_changed() {
        let a = args_of(&[]);
        assert!(a.noargs);
        assert_eq!(a.output, Output::Changed);
        assert!(a.show());
        assert!(a.operands.is_empty());
    }

    #[test]
    fn all_and_save_set_the_output() {
        assert_eq!(args_of(&["-a"]).output, Output::All);
        assert_eq!(args_of(&["--all"]).output, Output::All);
        assert_eq!(args_of(&["-g"]).output, Output::Recoverable);
        assert_eq!(args_of(&["--save"]).output, Output::Recoverable);
    }

    #[test]
    fn long_options_abbreviate() {
        assert_eq!(args_of(&["--a"]).output, Output::All);
        assert_eq!(args_of(&["--al"]).output, Output::All);
        assert_eq!(args_of(&["--s"]).output, Output::Recoverable);
        assert_eq!(args_of(&["--sa"]).output, Output::Recoverable);
    }

    #[test]
    fn device_from_short_and_long() {
        assert_eq!(args_of(&["-F", "dev"]).device, Some("dev".into()));
        assert_eq!(args_of(&["-Fdev"]).device, Some("dev".into()));
        assert_eq!(args_of(&["--file", "dev"]).device, Some("dev".into()));
        assert_eq!(args_of(&["--file=dev"]).device, Some("dev".into()));
        assert_eq!(args_of(&["--f", "dev"]).device, Some("dev".into()));
        assert_eq!(args_of(&["-F", "--help"]).device, Some("--help".into()));
    }

    #[test]
    fn second_device_is_refused() {
        let c = ctx(&["-F", "a", "-F", "b"]);
        let e = SttyArgs::parse(&clap_of(&["-F", "a", "-F", "b"]), &c).unwrap_err();
        assert_eq!(e.message, "only one device may be specified");
        assert!(!e.hint);
    }

    #[test]
    fn a_file_without_its_argument_is_a_setting() {
        let s = scan_of(&["--file"]);
        assert_eq!(s.device, None);
        assert!(!s.noargs);
        assert_eq!(s.operands, vec![OsString::from("--file")]);
        // The checking pass refuses it, GNU-style: `invalid argument ‘--file’`.
        let e = SttyArgs::parse(&clap_of(&["--file"]), &ctx(&["--file"])).unwrap_err();
        assert_eq!(e.message, "invalid argument ‘--file’");
        assert!(e.hint);
    }

    #[test]
    fn gates() {
        for args in [vec!["-a", "-g"], vec!["-g", "-a"]] {
            let c = ctx(&args);
            let e = SttyArgs::parse(&clap_of(&args), &c).unwrap_err();
            assert!(e.message.contains("mutually exclusive"));
        }
        for args in [vec!["-a", "raw"], vec!["raw", "-a"], vec!["-g", "min"]] {
            let c = ctx(&args);
            let e = SttyArgs::parse(&clap_of(&args), &c).unwrap_err();
            assert_eq!(
                e.message,
                "when specifying an output style, modes may not be set"
            );
        }
    }

    #[test]
    fn help_and_version_win_anywhere() {
        assert_eq!(args_of(&["--help"]).display, Some(Display::Help));
        assert_eq!(args_of(&["raw", "--help"]).display, Some(Display::Help));
        assert_eq!(args_of(&["-a", "--help"]).display, Some(Display::Help));
        assert_eq!(args_of(&["--h"]).display, Some(Display::Help));
        // the first one wins
        assert_eq!(
            args_of(&["--help", "--version"]).display,
            Some(Display::Help)
        );
        assert_eq!(args_of(&["--version"]).display, Some(Display::Version));
        assert_eq!(
            args_of(&["raw", "--version"]).display,
            Some(Display::Version)
        );
    }

    #[test]
    fn dash_dash_ends_scanning() {
        // `--` alone: noargs still set, the `--` is a (never-applied) operand.
        let a = args_of(&["--"]);
        assert!(a.noargs);
        assert_eq!(a.operands, vec![OsString::from("--")]);
        // `-- raw`: raw dropped, noargs.
        let a = args_of(&["--", "raw"]);
        assert!(a.noargs);
        // `raw --`: raw is a setting, `--` follows it and the checking pass refuses it
        // (GNU: `stty: invalid argument ‘--’`, stty.c:1155).
        let c = ctx(&["raw", "--"]);
        let e = SttyArgs::parse(&clap_of(&["raw", "--"]), &c).unwrap_err();
        assert_eq!(e.message, "invalid argument ‘--’");
        assert!(e.hint);
    }

    #[test]
    fn drain_keeps_noargs() {
        assert!(args_of(&["drain"]).noargs);
        assert!(args_of(&["-drain"]).noargs);
        assert!(!args_of(&["raw", "drain"]).noargs);
    }

    #[test]
    fn clusters() {
        // `-ad`: -a applies, and the whole word is also the setting `-ad`, so it hits the
        // "modes may not be set" gate.
        let s = scan_of(&["-ad"]);
        assert!(s.verbose);
        assert!(!s.noargs);
        assert_eq!(s.operands, vec![OsString::from("-ad")]);
        let c = ctx(&["-ad"]);
        let e = SttyArgs::parse(&clap_of(&["-ad"]), &c).unwrap_err();
        assert_eq!(
            e.message,
            "when specifying an output style, modes may not be set"
        );
        // `-da`: -d is unknown first, nothing applies.
        let s = scan_of(&["-da"]);
        assert!(!s.verbose && !s.recoverable);
        assert!(!s.noargs);
        assert_eq!(s.operands, vec![OsString::from("-da")]);
        // `-gagFork`: every option applies (both -g and -a, so the gate fires), -F takes "ork".
        let s = scan_of(&["-gagFork"]);
        assert!(s.verbose && s.recoverable);
        assert_eq!(s.device, Some("ork".into()));
        assert!(s.noargs);
    }

    #[test]
    fn unknown_long_option_is_a_setting() {
        let a = scan_of(&["--fo"]);
        assert!(!a.noargs);
        assert_eq!(a.operands, vec![OsString::from("--fo")]);
        assert_eq!(
            scan_of(&["--debug"]).operands,
            vec![OsString::from("--debug")]
        );
        // Both are unknown settings: the checking pass refuses them.
        let e = SttyArgs::parse(&clap_of(&["--fo"]), &ctx(&["--fo"])).unwrap_err();
        assert_eq!(e.message, "invalid argument ‘--fo’");
    }

    #[test]
    fn single_dash_is_a_setting() {
        let a = scan_of(&["-"]);
        assert!(!a.noargs);
        assert_eq!(a.operands, vec![OsString::from("-")]);
        // `stty -`: `invalid argument ‘-’`.
        let e = SttyArgs::parse(&clap_of(&["-"]), &ctx(&["-"])).unwrap_err();
        assert_eq!(e.message, "invalid argument ‘-’");
    }

    #[test]
    fn base0_parsing() {
        // glibc strtol base 0: 0x hex, 0b binary (with a digit), a leading 0 octal, else decimal.
        assert_eq!(base0(b"80"), Some((80, 2)));
        assert_eq!(base0(b"0x50"), Some((80, 4)));
        assert_eq!(base0(b"0X1F"), Some((31, 4)));
        assert_eq!(base0(b"0b1"), Some((1, 3)));
        assert_eq!(base0(b"010"), Some((8, 3)));
        assert_eq!(base0(b"0"), Some((0, 1)));
        assert_eq!(base0(b" 42"), Some((42, 3)));
        assert_eq!(base0(b"+7"), Some((7, 2)));
        assert_eq!(base0(b"-5"), Some((-5, 2)));
        // A radix prefix with no following digit leaves the letter as trailing junk.
        assert_eq!(base0(b"0x"), Some((0, 1)));
        assert_eq!(base0(b"0b"), Some((0, 1)));
        // 0o/0O are not octal; 9 is not an octal digit.
        assert_eq!(base0(b"0o10"), Some((0, 1)));
        assert_eq!(base0(b"09"), Some((0, 1)));
        assert_eq!(base0(b"abc"), None);
        assert_eq!(base0(b""), None);
        // $COLUMNS: the whole string must be one number, 0 < n <= INT_MAX.
        assert_eq!(parse_columns(b"80"), Some(80));
        assert_eq!(parse_columns(b"0x50"), Some(80));
        assert_eq!(parse_columns(b"80x"), None); // trailing char
        assert_eq!(parse_columns(b" 42 "), None); // trailing space
        assert_eq!(parse_columns(b"0"), None); // 0 < n
        assert_eq!(parse_columns(b"-5"), None);
        assert_eq!(parse_columns(b"99999999999999999999999"), None); // overflow
    }

    #[test]
    fn command_is_valid() {
        command().debug_assert();
    }

    #[test]
    fn quote_is_gnu_locale_quoting() {
        // G12 #6: GNU's quote() is the locale style: bytes GNU's charset cannot show are
        // C-escaped. The old lossy conversion showed U+FFFD for a byte GNU prints as
        // `\377` (LC_ALL=C.UTF-8).
        assert_eq!(quote(b"word"), "‘word’");
        assert_eq!(quote(b"\xff"), "‘\\377’");
        assert_eq!(quote(b"-\xff"), "‘-\\377’");
    }

    #[test]
    fn analyze_error_messages() {
        // A missing value word: GNU's `check_argument` (stty.c:1099), with the Try line.
        let e = analyze(b"erase", None, true).unwrap_err();
        assert_eq!(e.message, "missing argument to ‘erase’");
        assert!(e.hint);
        // rows/cols parse their integer only in the applying pass (GNU's `checking` flag).
        assert!(analyze(b"rows", Some(b"x"), true).is_ok());
        let e = analyze(b"rows", Some(b"x"), false).unwrap_err();
        assert_eq!(e.message, "invalid integer argument: ‘x’");
        assert_eq!(e.code, Some(1));
        assert!(!e.hint);
        let e = analyze(b"cols", Some(b"3000000000"), false).unwrap_err();
        assert_eq!(
            e.message,
            "invalid integer argument: ‘3000000000’: Value too large for defined data type"
        );
        // `line` has no checking guard: its integer parses in both passes.
        assert!(analyze(b"line", Some(b"0"), true).is_ok());
        assert!(analyze(b"line", Some(b"x"), true).is_err());
        // Card §3 refusals: exit 1, gvnix's own message, no Try line.
        let e = analyze(b"9600", None, false).unwrap_err();
        assert_eq!(
            e.message,
            "‘9600’: setting the line speed is not supported in gvnix 0.1"
        );
        assert_eq!(e.code, Some(1));
        let e = analyze(b"evenp", None, false).unwrap_err();
        assert_eq!(
            e.message,
            "‘evenp’: this setting is not supported in gvnix 0.1"
        );
        let e = analyze(b"ispeed", Some(b"xyz"), false).unwrap_err();
        assert_eq!(e.message, "invalid ispeed ‘xyz’");
        let e = analyze(b"ispeed", Some(b"9600"), false).unwrap_err();
        assert_eq!(
            e.message,
            "‘ispeed’: setting the line speed is not supported in gvnix 0.1"
        );
        // A `-MODE` whose row has no REV is an invalid argument, dash and all.
        let e = analyze(b"-cs8", None, false).unwrap_err();
        assert_eq!(e.message, "invalid argument ‘-cs8’");
        // A valid control character validates through the core.
        assert!(analyze(b"erase", Some(b"^M"), true).is_ok());
        assert!(analyze(b"min", Some(b"300"), true).is_err());
    }

    #[test]
    fn checking_pass_collects_line_warnings() {
        // G12 round 2: GNU's `line` warning (stty.c:1251, no `checking` guard) prints in
        // the checking pass too, in argument order, so a command line's warnings all
        // come out first, then again in the applying pass.
        let words = |ws: &[&str]| -> Vec<OsString> { ws.iter().map(OsString::from).collect() };
        // `line 256 line 300`: both warnings, in argument order.
        assert_eq!(
            checking_pass(&words(&["line", "256", "line", "300"]), &[]).unwrap(),
            [
                "invalid line discipline ‘256’",
                "invalid line discipline ‘300’"
            ]
        );
        // `line 300 line 1`: only the 300 warns.
        assert_eq!(
            checking_pass(&words(&["line", "300", "line", "1"]), &[]).unwrap(),
            ["invalid line discipline ‘300’"]
        );
        // A warning inside 0..=255 never warns; `line 0` is fine.
        assert!(
            checking_pass(&words(&["line", "0"]), &[])
                .unwrap()
                .is_empty()
        );
        // `line 256 bogus`: the warning printed before the error comes out first.
        let e = checking_pass(&words(&["line", "256", "bogus"]), &[]).unwrap_err();
        assert_eq!(e.message, "invalid argument ‘bogus’");
        assert_eq!(e.earlier, ["invalid line discipline ‘256’"]);
        // `bogus line 256`: the error precedes every warning, so none comes with it.
        let e = checking_pass(&words(&["bogus", "line", "256"]), &[]).unwrap_err();
        assert_eq!(e.message, "invalid argument ‘bogus’");
        assert!(e.earlier.is_empty());
        // `line 256 line`: the warning, then the missing argument.
        let e = checking_pass(&words(&["line", "256", "line"]), &[]).unwrap_err();
        assert_eq!(e.message, "missing argument to ‘line’");
        assert_eq!(e.earlier, ["invalid line discipline ‘256’"]);
        // `line 256 9600` (card §3): the checking-pass warning, then the refusal.
        let e = checking_pass(&words(&["line", "256", "9600"]), &[]).unwrap_err();
        assert_eq!(
            e.message,
            "‘9600’: setting the line speed is not supported in gvnix 0.1"
        );
        assert_eq!(e.earlier, ["invalid line discipline ‘256’"]);
        assert_eq!(e.code, Some(1));
        // G12 round 3: a blanked value slot is no value — `checking_pass` with the
        // operand's slot marked reports GNU's `missing argument`.
        let e = checking_pass(&words(&["intr", "^X"]), &[true]).unwrap_err();
        assert_eq!(e.message, "missing argument to ‘intr’");
        assert!(e.hint);
        let e = checking_pass(&words(&["rows", "5"]), &[true]).unwrap_err();
        assert_eq!(e.message, "missing argument to ‘rows’");
        // An unmarked slot still takes its value.
        assert!(checking_pass(&words(&["intr", "^X"]), &[false]).is_ok());
    }

    #[test]
    fn option_between_setting_and_value_blanks_it() {
        // G12 round 3: GNU blanks the option words it parsed and a setting's value is
        // the very next argv word — if that word was an option, the setting has no
        // value (`stty intr -F PTY ^X` -> `missing argument to ‘intr’`, exit 1, the
        // terminal unchanged; measured against GNU 9.4).
        for args in [
            vec!["intr", "-F", "dev", "^X"],
            vec!["intr", "-Fdev", "^X"],
            vec!["intr", "--file", "dev", "^X"],
            vec!["intr", "--file=dev", "^X"],
            vec!["rows", "-F", "dev", "5"],
            vec!["cols", "--file=dev", "100"],
            vec!["columns", "-F", "dev", "77"],
            vec!["line", "-F", "dev", "1"],
            vec!["min", "--file", "dev", "5"],
            vec!["time", "-Fdev", "5"],
        ] {
            let name = args[0].trim_start_matches('-');
            let e = SttyArgs::parse(&clap_of(&args), &ctx(&args)).unwrap_err();
            assert_eq!(
                e.message,
                format!("missing argument to ‘{name}’"),
                "args {args:?}"
            );
            assert!(e.hint, "args {args:?}");
            // The device is still parsed (GNU blanks the option, it does not ignore it).
            let a = scan_of(&args);
            assert_eq!(
                a.device.as_deref(),
                Some(std::ffi::OsStr::new("dev")),
                "{args:?}"
            );
        }
        // The scan marks only the setting's own slot: `erase raw` after the option keeps
        // its value.
        let a = args_of(&["-F", "dev", "erase", "^M"]);
        // `^M` is a collected operand too (values are operands, consumed with their name).
        assert_eq!(a.values_blocked, vec![false, false]);
        assert!(a.checking_warnings.is_empty());
        // A setting word that only looks like an option (`-echo`) is collected, not
        // blanked: `erase`'s value slot stays open (whatever `check_control_char` then
        // makes of `-echo` is unrelated to the hole).
        let a = scan_of(&["erase", "-echo"]);
        assert_eq!(a.blocked, vec![false, false]);
        // A mark on an already-consumed value word is inert: `min` keeps 3 (the pass
        // consumes the slot with its name and never consults the mark).
        let a = args_of(&["min", "3", "-F", "dev"]);
        assert_eq!(a.values_blocked, vec![false, true]);
        assert!(checking_pass(&a.operands, &a.values_blocked).is_ok());
    }

    #[test]
    fn dashed_words_after_the_mode_table_are_invalid() {
        // GNU (stty.c:1149) refuses a dashed word right after the mode table:
        // `if (!match_found && reversed)` -> `invalid argument ‘-WORD’` + the Try line,
        // nothing changed. Control characters, rows/cols, size, line, speed and bauds
        // are all after it, so none of them may be reached with a leading `-`.
        for (word, next) in [
            (b"-rows" as &[u8], Some(&b"5"[..])),
            (b"-cols", Some(&b"5"[..])),
            (b"-columns", Some(&b"5"[..])),
            (b"-intr", Some(&b"^X"[..])),
            (b"-erase", Some(&b"^H"[..])),
            (b"-flush", Some(&b"^X"[..])),
            (b"-min", Some(&b"5"[..])),
            (b"-time", Some(&b"5"[..])),
            (b"-line", Some(&b"1"[..])),
            (b"-size", None),
            (b"-speed", None),
            (b"-ispeed", Some(&b"9600"[..])),
            (b"-9600", None),
        ] {
            let e = analyze(word, next, true).unwrap_err();
            assert_eq!(
                e.message,
                format!("invalid argument ‘{}’", String::from_utf8_lossy(word)),
                "word {}",
                String::from_utf8_lossy(word)
            );
            assert!(e.hint, "word {}", String::from_utf8_lossy(word));
        }
        // The REV combos GNU accepts reversed keep card §3's refusal (GNU's `-tabs`,
        // `-lcase`, … work; gvnix 0.1 refuses them, NOTES.md).
        for word in [
            &b"-tabs"[..],
            b"-decctlq",
            b"-lcase",
            b"-LCASE",
            b"-evenp",
            b"-parity",
            b"-oddp",
            b"-pass8",
            b"-litout",
        ] {
            let e = analyze(word, None, true).unwrap_err();
            assert_eq!(
                e.message,
                format!(
                    "‘{}’: this setting is not supported in gvnix 0.1",
                    String::from_utf8_lossy(word)
                ),
                "word {}",
                String::from_utf8_lossy(word)
            );
        }
    }

    #[test]
    fn trailing_dash_f_is_a_setting() {
        // `stty -F` with no device: the whole word is one setting (GNU's `default:` case
        // skips it for the second pass, stty.c:1356), and the checking pass refuses it.
        let s = scan_of(&["-F"]);
        assert_eq!(s.operands, vec![OsString::from("-F")]);
        let e = SttyArgs::parse(&clap_of(&["-F"]), &ctx(&["-F"])).unwrap_err();
        assert_eq!(e.message, "invalid argument ‘-F’");
        assert!(e.hint);
    }

    #[test]
    fn screen_columns_sources() {
        // stdout's own size wins when stdout is a terminal.
        let mut c = ctx(&[]);
        c.stdout_tty = true;
        c.term_size = Some((120, 40));
        assert_eq!(screen_columns(&c), 120);
        // ...unless the width is not positive.
        c.term_size = Some((0, 40));
        assert_eq!(screen_columns(&c), 80);
        // Then $COLUMNS, base 0, one number only.
        let mut c = ctx(&[]);
        c.env
            .insert(OsString::from("COLUMNS"), OsString::from("0x28"));
        assert_eq!(screen_columns(&c), 40);
        c.env
            .insert(OsString::from("COLUMNS"), OsString::from("40x"));
        assert_eq!(screen_columns(&c), 80);
        // And nothing: 80.
        assert_eq!(screen_columns(&ctx(&[])), 80);
    }
}
