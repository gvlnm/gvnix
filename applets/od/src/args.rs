//! `od`'s argument parsing: the whole option walk is a replay of `od.c`'s `getopt_long`
//! loop over [`ParseCtx::args`] (the pattern `nl/src/args.rs` established), because the
//! messages and the exit points areGNU's, not clap's:
//!
//! * a `-t` value error is `error (0, 0, …); ok &= …` — printed inside the loop, the loop
//!   reads on, and `if (!ok) return EXIT_FAILURE` (no `Try` line) ends the program after
//!   it (od.c:1685); with a later getopt error the core prints the getopt line and the
//!   `Try` after it (measured: `-tq1 -Q`), so these are [`UsageError::deferred`] and the
//!   core's cut parse decides the shape (`Od` sets `OPTIONS_IN_ORDER`).
//! * a numeric value error is `xstrtol_fatal` → `error (EXIT_FAILURE, …)` — one message,
//!   exit 1, no `Try`, nothing after it is read (od.c:1666/1675/1687/1786/1793).
//! * `-A`'s bad radix and the `--endian` value are `error (EXIT_FAILURE, …)` too (od.c:
//!   1650, 1713), the `--endian` list in `endian_args[]` order (little, big) with GNU's
//!   prefix matching (measured: `--endian=b` works, `--endian=` is *ambiguous*).
//! * `-w` with a value `<= 0` reaches `xstrtol_fatal (LONGINT_OK, …)` whose default case
//!   is `abort()` (lib/xstrtol-error.c:92): exit 134 with no output at all (measured).
//!   gvnix does not reproduce the crash for any width ≤ 0: it rejects the value with the
//!   usual `invalid … argument 'N'` wording, exit 1 (NOTES.md, "Known differences").
//!
//! Traditional operands (`od [FILE] [[+]OFFSET[.][b]]`) are resolved at the end of the
//! walk exactly as od.c:1755-1830 does; the `modern` flag is set by the *modern* options
//! only — the traditional format letters (`-c`, `-b`, …) do not set it, so `od -c +5 f`
//! still reads `+5` as an offset (measured).

use gvnix_applet_api::prelude::*;

use crate::numbers::{self, RadixMode};
use crate::odfmt::{Spec, decode_type_string};

/// `--help` / `--version`: print the text and exit 0 without reading any input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// `-A RADIX`: the offset rendering (od.c:1645-1661).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Radix {
    /// `-Ad`: decimal, 7 digits.
    Dec,
    /// `-Ao`: octal, 7 digits (the default).
    #[default]
    Oct,
    /// `-Ax`: hex, 6 digits.
    Hex,
    /// `-An`: no offsets.
    None,
}

impl Radix {
    /// `address_pad_len`.
    pub fn pad_len(self) -> usize {
        match self {
            Radix::Dec | Radix::Oct => 7,
            Radix::Hex => 6,
            Radix::None => 0,
        }
    }

    /// The `address_base` number.
    pub fn base(self) -> u8 {
        match self {
            Radix::Dec => 10,
            Radix::Oct => 8,
            Radix::Hex => 16,
            Radix::None => 8, // only used by the pseudo-start paren form (od.c:1834)
        }
    }
}

/// Everything `run` needs; built by [`parse`], which has already resolved the options,
/// the traditional operands, the default `oS` type string and every error GNU would
/// print while reading the command line.
#[derive(Clone, Debug)]
pub struct Invocation {
    /// The file operands after the traditional-offset operands were removed (od's
    /// concatenation order; empty means stdin).
    pub files: Vec<OsString>,
    pub radix: Radix,
    /// The decoded specs (never empty: `parse` applies the `oS` default, od.c:1841).
    pub specs: Vec<Spec>,
    pub skip: u64,
    pub limit: Option<u64>,
    /// `-S`'s minimum string length (3 when given without a value, od.c:1684).
    pub strings: Option<u64>,
    /// `-v`: do not abbreviate duplicate blocks with `*`.
    pub duplicates: bool,
    pub width_specified: bool,
    /// `-w`'s value (32 when given without one, od.c:1779).
    pub width: u64,
    /// `--endian=big|little` (the swap decision needs the host's word order; `run` makes
    /// it, od.c:1717-1721).
    pub endian_big: Option<bool>,
    /// The traditional second operand: the pseudo-address of the first byte printed
    /// (`flag_pseudo_start`/`pseudo_start`, od.c:1790/1832).
    pub pseudo_start: Option<u64>,
}

/// The parsed command line: either a display request (which reads nothing) or an
/// invocation.
#[derive(Clone, Debug)]
pub struct OdArgs {
    pub display: Option<Display>,
    pub inv: Invocation,
}

/// GNU's `long_options[]` order (od.c:300-345) — the order the core's ambiguous-
/// abbreviation message lists the possibilities in.
pub fn command() -> clap::Command {
    let value = |id: &'static str, short: Option<char>| {
        let mut a = clap::Arg::new(id)
            .long(id)
            .value_name(match id {
                "format" => "TYPE",
                "endian" => "{big|little}",
                _ => "BYTES",
            })
            // GNU: `-t -x` reads `-x` as the type string (measured), so the value may
            // look like an option. (The core's table stays strict: this is not a
            // positional and not `last`, so getopt.rs does not go lenient.)
            .allow_hyphen_values(true)
            // `-t c -t x` repeats (GNU collects them all; the replay walks the raw
            // argv, but clap must not reject the second `-t`).
            .action(clap::ArgAction::Append)
            .value_parser(value_parser!(OsString));
        if let Some(c) = short {
            a = a.short(c);
        }
        a
    };
    let flag = |id: &'static str, short: Option<char>| {
        let mut a = clap::Arg::new(id).long(id).action(clap::ArgAction::SetTrue);
        if let Some(c) = short {
            a = a.short(c);
        }
        a
    };
    // `-S BYTES`/`-w[BYTES]`: the value is the rest of the short cluster or the inline
    // long form only, never the next token (measured: `od -w 32 f` reads `32` as a file).
    let optional_value = |id: &'static str, short: char| {
        clap::Arg::new(id)
            .short(short)
            .long(id)
            .value_name("BYTES")
            .num_args(0..=1)
            .require_equals(true)
            .default_missing_value("")
            .value_parser(value_parser!(OsString))
    };
    // The traditional format letters: short-only flags (no long forms in GNU).
    let mut cmd = clap::Command::new("od")
        .about("Dump files in octal and other formats.")
        .override_usage("od [OPTION]... [FILE]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        // GNU's getopt loop just sets a bool per format letter, so `-X -X` / `-x -x` are
        // accepted (measured: coreutils 9.4 exits 0). clap's `SetTrue`/`Set` args would
        // reject a repeat with "cannot be used multiple times", so let every arg override
        // itself (clap_builder action.rs:40). `Append` args (`-t`, `-j`, …) collect and
        // are untouched by this.
        .args_override_self(true)
        .arg(value("skip-bytes", Some('j')))
        .arg(value("address-radix", Some('A')))
        .arg(value("read-bytes", Some('N')))
        .arg(value("format", Some('t')))
        .arg(flag("output-duplicates", Some('v')))
        .arg(optional_value("strings", 'S'))
        .arg(flag("traditional", None))
        .arg(optional_value("width", 'w'))
        .arg(value("endian", None))
        // `--help`/`--version` as plain flags (the pattern `nl`, `fold`, `seq` use): the
        // core treats them as ending the option walk and prints GNU's texts from
        // [`help_text`]/[`version_text`].
        .arg(
            clap::Arg::new("help")
                .long("help")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new("version")
                .long("version")
                .action(clap::ArgAction::SetTrue),
        );
    for (name, c) in [
        ("fmt_a", 'a'),
        ("fmt_b", 'b'),
        ("fmt_c", 'c'),
        ("fmt_d", 'd'),
        ("fmt_e", 'e'),
        ("fmt_f", 'f'),
        ("fmt_h", 'h'),
        ("fmt_i", 'i'),
        ("fmt_l", 'l'),
        ("fmt_o", 'o'),
        ("fmt_s", 's'),
        ("fmt_x", 'x'),
        ("fmt_B", 'B'),
        ("fmt_D", 'D'),
        ("fmt_F", 'F'),
        ("fmt_H", 'H'),
        ("fmt_I", 'I'),
        ("fmt_L", 'L'),
        ("fmt_O", 'O'),
        ("fmt_X", 'X'),
    ] {
        cmd = cmd.arg(
            clap::Arg::new(name)
                .short(c)
                .action(clap::ArgAction::SetTrue),
        );
    }
    cmd.arg(
        clap::Arg::new("operands")
            .num_args(0..)
            .value_parser(value_parser!(OsString)),
    )
}

/// The traditional format letters and the type string each maps to (`CASE_OLD_ARG`,
/// od.c:1728-1767; every mapping measured against GNU 9.4). None of them sets `modern`.
const OLD_FORMATS: &[(&str, char)] = &[
    ("a", 'a'),
    ("o1", 'b'),
    ("c", 'c'),
    ("u2", 'd'),
    ("fD", 'e'),
    ("fF", 'f'),
    ("x2", 'h'),
    ("dI", 'i'),
    ("dL", 'l'),
    ("o2", 'o'),
    ("d2", 's'),
    ("x2", 'x'),
    ("o2", 'B'),
    ("u4", 'D'),
    ("fD", 'F'),
    ("x4", 'H'),
    ("dL", 'I'),
    ("dL", 'L'),
    ("o4", 'O'),
    ("x4", 'X'),
];

/// What an option letter is, for the replay. The letter itself is not part of the
/// variant: every match site only asks *how* the value is taken, never *which* letter
/// (the one letter-specific case, `-S`'s missing value, tests `c` at the match site).
enum Opt {
    /// `-A`, `-j`, `-N`, `-t`: value is the rest of the cluster or the next token, even
    /// when it looks like an option (measured: `-t -x` reads `-x`).
    Required,
    /// `-S`, `-w`: value is the rest of the cluster or an inline `--x=` only.
    Optional,
    Flag,
}

fn opt_of(c: u8) -> Opt {
    match c {
        b'A' | b'j' | b'N' | b't' | b'S' => Opt::Required,
        b'w' => Opt::Optional,
        _ => Opt::Flag,
    }
}

fn fatal_num(err: numbers::NumErr, opt: &str, arg: &str) -> UsageError {
    UsageError::fatal(numbers::fatal_message(err, opt, arg), 1)
}

/// The `--endian` value: GNU's `XARGMATCH` prefix match over `endian_args[]` in array
/// order (little, big; od.c:290-293), with its two messages (all measured).
fn endian_value(arg: &str) -> Result<bool, UsageError> {
    let list = "Valid arguments are:\n  - ‘little’\n  - ‘big’";
    let big = "big".starts_with(arg);
    let little = "little".starts_with(arg);
    match (big, little) {
        (true, false) => Ok(true),
        (false, true) => Ok(false),
        // "" is a prefix of both: gnulib says *ambiguous*, not invalid (measured).
        (true, true) => Err(UsageError::new(format!(
            "ambiguous argument ‘{arg}’ for ‘--endian’\n{list}"
        ))),
        (false, false) => Err(UsageError::new(format!(
            "invalid argument ‘{arg}’ for ‘--endian’\n{list}"
        ))),
    }
}

/// `parse_old_offset` (od.c:1324): a traditional offset operand. Leading `+` skipped;
/// a `.` anywhere makes it decimal, a `0x`/`0X` prefix hexadecimal, else octal; the
/// `B`/`b` suffixes multiply by 512 (od's `multipliers` list; measured `+10b` skips
/// 5120). `None` is "not an offset" — the operand stays a file name.
pub fn old_offset(s: &OsString) -> Option<u64> {
    let raw = s.as_encoded_bytes();
    if raw.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(raw);
    let text = text.strip_prefix('+').unwrap_or(&text);
    if text.is_empty() {
        return None;
    }
    let radix = if text.contains('.') {
        RadixMode::Fixed(10)
    } else if text.starts_with("0x") || text.starts_with("0X") {
        RadixMode::Fixed(16)
    } else {
        RadixMode::Fixed(8)
    };
    let p = numbers::xstrtol(text, radix, numbers::OFFSET_SUFFIXES, false);
    (p.err.is_none()).then_some(p.value as u64)
}

/// A leading `+`, or a digit: GNU's operand tests at od.c:1762/1773/1786.
fn looks_like_offset(b: &[u8], traditional: bool) -> bool {
    traditional || b.first().is_some_and(|c| *c == b'+' || c.is_ascii_digit())
}

pub fn parse(_m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<OdArgs, UsageError> {
    let mut modern = false;
    let mut traditional = false;
    let mut display = None;
    let mut inv = Invocation {
        files: Vec::new(),
        radix: Radix::default(),
        specs: Vec::new(),
        skip: 0,
        limit: None,
        strings: None,
        duplicates: false,
        width_specified: false,
        width: 32,
        endian_big: None,
        pseudo_start: None,
    };
    let mut dump_strings = false;
    // The `-t` errors, in the order GNU printed them (od.c's `ok &= …`).
    let mut errors: Vec<UsageError> = Vec::new();

    let args = &ctx.args;
    let mut i = 0;
    let mut only_operands = false;
    // A value-taking option at the end of the command line stops the walk: getopt's own
    // error (`option requires an argument`, with the `Try` line) comes from the core's
    // option check, and od.c exits the loop right there — no post-loop check runs.
    let mut halted = false;
    'replay: while i < args.len() {
        let b = args[i].as_encoded_bytes();
        i += 1;
        if only_operands {
            inv.files.push(args[i - 1].clone());
            continue;
        }
        if b.len() < 2 || b[0] != b'-' {
            // An operand: glibc permutes and keeps looking for options; `-` is stdin.
            inv.files.push(args[i - 1].clone());
            continue;
        }
        if b == b"--" {
            only_operands = true;
            continue;
        }
        if b.starts_with(b"--") {
            let (name, inline) = match b.iter().position(|&c| c == b'=') {
                Some(k) => (&b[..k], Some(&b[k + 1..])),
                None => (b, None),
            };
            // A required long value is the inline one or the whole next token (glibc
            // takes it even when it looks like an option).
            let need_next = || -> Option<&[u8]> {
                let v = args.get(i).map(|a| a.as_encoded_bytes());
                i += 1;
                v
            };
            match name {
                b"--help" => {
                    display = Some(Display::Help);
                    break;
                }
                b"--version" => {
                    display = Some(Display::Version);
                    break;
                }
                b"--traditional" => traditional = true,
                b"--output-duplicates" => {
                    modern = true;
                    inv.duplicates = true;
                }
                b"--skip-bytes" => {
                    modern = true;
                    match inline.or_else(need_next) {
                        Some(v) => match num_value(&String::from_utf8_lossy(v), "--skip-bytes") {
                            Ok(n) => inv.skip = n,
                            Err(e) => return Err(e),
                        },
                        None => {
                            halted = true;
                            break 'replay;
                        }
                    }
                }
                b"--read-bytes" => {
                    modern = true;
                    match inline.or_else(need_next) {
                        Some(v) => match num_value(&String::from_utf8_lossy(v), "--read-bytes") {
                            Ok(n) => inv.limit = Some(n),
                            Err(e) => return Err(e),
                        },
                        None => {
                            halted = true;
                            break 'replay;
                        }
                    }
                }
                b"--address-radix" => {
                    modern = true;
                    match inline.or_else(need_next) {
                        Some(v) => match radix_value(v) {
                            Some(r) => inv.radix = r,
                            None => return Err(radix_error(v)),
                        },
                        None => {
                            halted = true;
                            break 'replay;
                        }
                    }
                }
                b"--format" => {
                    modern = true;
                    match inline.or_else(need_next) {
                        Some(v) => type_error(&mut inv.specs, &mut errors, v),
                        None => {
                            halted = true;
                            break 'replay;
                        }
                    }
                }
                b"--strings" => {
                    modern = true;
                    dump_strings = true;
                    if let Some(v) = inline {
                        match num_value(&String::from_utf8_lossy(v), "--strings") {
                            Ok(n) => inv.strings = Some(n),
                            Err(e) => return Err(e),
                        }
                    }
                }
                b"--width" => {
                    modern = true;
                    inv.width_specified = true;
                    if let Some(v) = inline {
                        match width_value(&String::from_utf8_lossy(v), "--width") {
                            WidthValue::Ok(n) => inv.width = n,
                            WidthValue::Err(e) => return Err(e),
                        }
                    }
                }
                b"--endian" => match inline.or_else(need_next) {
                    Some(v) => match endian_value(&String::from_utf8_lossy(v)) {
                        Ok(big) => inv.endian_big = Some(big),
                        Err(e) => return Err(e),
                    },
                    None => {
                        halted = true;
                        break 'replay;
                    }
                },
                // Unknown or ambiguous: the core's getopt error comes first (api-0.80
                // cut parse never shows it here); the operand loop simply skips it.
                _ => {}
            }
            continue;
        }
        // A short-option token, scanned left to right as `getopt_long` does.
        let mut j = 1;
        while j < b.len() {
            let c = b[j];
            j += 1;
            let mut val: Option<&[u8]> = None;
            match opt_of(c) {
                Opt::Required => {
                    val = if j < b.len() {
                        Some(&b[j..])
                    } else {
                        // glibc takes the next token even when it looks like an option;
                        // a missing value is getopt's error (`od -S`: `option requires
                        // an argument -- 'S'` + Try, measured).
                        match args.get(i) {
                            Some(a) => {
                                i += 1;
                                Some(a.as_encoded_bytes())
                            }
                            None if c == b'S' => {
                                // The clap spec declares `strings` optional (its LONG
                                // form is), so the core's option check never flags a bare
                                // `-S`; this replay reports it (measured: `od -S` →
                                // `option requires an argument -- 'S'` + Try, exit 1).
                                return Err(UsageError::new("option requires an argument -- 'S'"));
                            }
                            None => {
                                halted = true;
                                break 'replay;
                            }
                        }
                    };
                    j = b.len();
                }
                Opt::Optional => {
                    if j < b.len() {
                        val = Some(&b[j..]);
                        j = b.len();
                    }
                }
                Opt::Flag => {}
            }
            match c {
                b'A' => {
                    modern = true;
                    if let Some(v) = val {
                        match radix_value(v) {
                            Some(r) => inv.radix = r,
                            None => return Err(radix_error(v)),
                        }
                    }
                }
                b'j' | b'N' => {
                    modern = true;
                    if let Some(v) = val {
                        let s = String::from_utf8_lossy(v);
                        let opt = if c == b'j' { "-j" } else { "-N" };
                        match num_value(&s, opt) {
                            Ok(n) => {
                                if c == b'j' {
                                    inv.skip = n;
                                } else {
                                    inv.limit = Some(n);
                                }
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                b'S' => {
                    modern = true;
                    dump_strings = true;
                    if let Some(v) = val {
                        match num_value(&String::from_utf8_lossy(v), "-S") {
                            Ok(n) => inv.strings = Some(n),
                            Err(e) => return Err(e),
                        }
                    }
                }
                b'w' => {
                    modern = true;
                    inv.width_specified = true;
                    match val.map(|v| String::from_utf8_lossy(v)) {
                        Some(s) => match width_value(&s, "-w") {
                            WidthValue::Ok(n) => inv.width = n,
                            WidthValue::Err(e) => return Err(e),
                        },
                        None => inv.width = 32,
                    }
                }
                b't' => {
                    modern = true;
                    if let Some(v) = val {
                        type_error(&mut inv.specs, &mut errors, v);
                    }
                }
                b'v' => {
                    modern = true;
                    inv.duplicates = true;
                }
                _ => {
                    // A traditional format letter (od.c:1728-1767): decodes to a spec,
                    // never fails, and does not set `modern`.
                    if let Some(ty) = OLD_FORMATS
                        .iter()
                        .find(|(_, ch)| *ch == c as char)
                        .map(|(ty, _)| *ty)
                        && let Ok(mut specs) = decode_type_string(ty)
                    {
                        inv.specs.append(&mut specs);
                    }
                }
            }
        }
    }

    // `if (!ok) return EXIT_FAILURE` (od.c:1685): the `-t` errors, in order. A cut parse
    // (the core's, before a later getopt error) keeps them deferred so the core can add
    // the getopt line and the `Try`; the whole-command parse ends here with no `Try`
    // The walk stopped at a missing value (above): getopt's error and the `Try` line
    // come from the core's option check; od.c never reaches its post-loop checks. The
    // deferred errors printed before it are all this parse reports.
    if halted {
        return match UsageError::chain(errors) {
            Some(e) => Err(e),
            None => Ok(OdArgs { display, inv }),
        };
    }
    // (measured: `od -tq1` prints one line, exit 1).
    if !errors.is_empty()
        && let Some(e) = finish_type_errors(errors, ctx.options_cut)
    {
        return Err(e);
    }
    // `error (EXIT_FAILURE, 0, "no type may be specified when dumping strings")` (od.c:
    // 1688) — before the operands are resolved.
    if dump_strings && !inv.specs.is_empty() {
        return Err(UsageError::fatal(
            "no type may be specified when dumping strings",
            1,
        ));
    }
    // The traditional operands, od.c:1755-1830, case by case.
    if !modern || traditional {
        match inv.files.len() {
            1 => {
                if looks_like_offset(inv.files[0].as_encoded_bytes(), traditional)
                    && let Some(o) = old_offset(&inv.files[0])
                {
                    inv.skip = o;
                    inv.files.remove(0);
                }
            }
            2 => {
                if looks_like_offset(inv.files[1].as_encoded_bytes(), traditional)
                    && let Some(o2) = old_offset(&inv.files[1])
                {
                    if traditional && let Some(o1) = old_offset(&inv.files[0]) {
                        inv.skip = o1;
                        inv.pseudo_start = Some(o2);
                        inv.files.clear();
                    } else {
                        inv.skip = o2;
                        inv.files.remove(1);
                    }
                }
            }
            3 => {
                if traditional
                    && let Some(o1) = old_offset(&inv.files[1])
                    && let Some(o2) = old_offset(&inv.files[2])
                {
                    inv.skip = o1;
                    inv.pseudo_start = Some(o2);
                    inv.files.truncate(1);
                }
            }
            _ => {}
        }
        if traditional && inv.files.len() > 1 {
            // `error (0, 0, "extra operand %s")` then the compatibility line, then
            // `usage (EXIT_FAILURE)` (od.c:1815-1826): the `Try` line comes with it
            // (measured: `--traditional f +10.5`), and BOTH lines carry the `od: `
            // prefix (review round 1, item 7, measured: `od --traditional a.txt 8`
            // prints `od: compatibility mode supports at most one file`). Two errors
            // in GNU's order, so `chain`: each prints with the program name.
            let extra = gnu_quote(&inv.files[1]);
            return Err(UsageError {
                earlier: vec![format!("extra operand {extra}")],
                ..UsageError::new("compatibility mode supports at most one file")
            });
        }
    }

    // `end_offset = skip + limit`, with the overflow check (od.c:1838-1843).
    if let Some(limit) = inv.limit
        && inv.skip.checked_add(limit).is_none()
    {
        return Err(UsageError::fatal("skip-bytes + read-bytes is too large", 1));
    }

    // `if (n_specs == 0) decode_format_string ("oS")` (od.c:1841). "oS" is the default
    // and statically valid; a failure would be a bug in this module, so it is reported
    // as a typed error instead of panicking.
    if inv.specs.is_empty() {
        let mut specs = decode_type_string("oS").map_err(|e| UsageError::new(e.message))?;
        inv.specs.append(&mut specs);
    }
    // `-S` without a value: the default length, 3 (od.c:1684).
    if dump_strings {
        inv.strings = Some(inv.strings.unwrap_or(3));
    }

    Ok(OdArgs { display, inv })
}

/// GNU quoting (`quote()`) of a value in a message.
fn gnu_quote(s: &OsString) -> String {
    gvnix_applet_api::quote_name(s, gvnix_applet_api::QuoteStyle::Locale)
}

/// The `-t` errors in GNU's shape: deferred when the core cut the command line (it adds
/// the getopt error and the `Try` after them); the whole-command parse ends at them with
/// no `Try` (od.c:1685 `return EXIT_FAILURE`, measured).
fn finish_type_errors(errors: Vec<UsageError>, cut: bool) -> Option<UsageError> {
    // `chain` folds the deferred errors in GNU's print order; it only returns `None`
    // for an empty input, and the caller only calls this with at least one error.
    let last = UsageError::chain(errors)?;
    if cut {
        Some(last)
    } else {
        Some(UsageError {
            message: last.message,
            earlier: last.earlier,
            code: Some(1),
            hint: false,
            deferred: false,
            raw: false,
        })
    }
}

/// A `-t` value: the specs it decodes to (empty on error — GNU stops decoding this
/// string at the bad spec and the walk reads on).
fn type_error(specs: &mut Vec<Spec>, errors: &mut Vec<UsageError>, v: &[u8]) {
    let s = String::from_utf8_lossy(v);
    match decode_type_string(&s) {
        Ok(mut more) => specs.append(&mut more),
        Err(e) => errors.push(UsageError::deferred(e.message)),
    }
}

/// `-A`'s value: the first character only (measured: `-Adx` is decimal).
fn radix_value(v: &[u8]) -> Option<Radix> {
    match v.first()? {
        b'd' => Some(Radix::Dec),
        b'o' => Some(Radix::Oct),
        b'x' => Some(Radix::Hex),
        b'n' => Some(Radix::None),
        _ => None,
    }
}

fn radix_error(v: &[u8]) -> UsageError {
    // `%c` of the first byte, in plain ASCII quotes (measured: `radix 'q';`).
    let c = v.first().map(|b| *b as char).unwrap_or('\0');
    UsageError::fatal(
        format!("invalid output address radix '{c}'; it must be one character from [doxn]"),
        1,
    )
}

/// `-j`/`-N`/`-S`: `xstrtoumax (…, 0, …, multipliers)` (od.c:1663/1673/1683). `opt` is
/// the option as written (`-j` or `--skip-bytes`), for the message.
fn num_value(s: &str, opt: &str) -> Result<u64, UsageError> {
    let p = numbers::xstrtol(s, RadixMode::Zero, numbers::MULTIPLIERS, false);
    match p.err {
        None => Ok(p.value as u64),
        Some(e) => Err(fatal_num(e, opt, s)),
    }
}

/// `-w`'s result: a width, or the message for a bad literal.
enum WidthValue {
    Ok(u64),
    Err(UsageError),
}

fn width_value(s: &str, opt: &str) -> WidthValue {
    let p = numbers::xstrtol(s, RadixMode::Ten, "", true);
    match p.err {
        None if p.value > 0 => WidthValue::Ok(p.value as u64),
        // A width ≤ 0: GNU aborts on it (exit 134, core dump — measured: `-w0`,
        // `-w-1`). gvnix rejects it with the same wording as any other invalid width
        // instead of reproducing the core dump: 05 §G9 reads every exit in 129..=192 as
        // a signal death, and its edge-huge list feeds `--width=-9223372036854775808`
        // to every applet, while docs/05 §G9 names "rejecting the value" as an
        // acceptable response. Review round 1, item 6: `-w0` is treated exactly like a
        // negative width (the same crash NOTES.md declines to reproduce). A crash is not
        // behaviour to reproduce; the rejection is recorded in NOTES.md.
        None => WidthValue::Err(UsageError::fatal(
            format!("invalid {opt} argument '{s}'"),
            1,
        )),
        Some(e) => WidthValue::Err(fatal_num(e, opt, s)),
    }
}

/// The text of `od --help` (stdout, exit 0): GNU coreutils 9.4's, verbatim (the card
/// §2 says "GNU's texts").
pub fn help_text() -> String {
    HELP.into()
}

/// The text of `od --version` (stdout, exit 0): the core's (08 §2, api-0.137): the
/// reference's shape and version, gvnix's licence; never the upstream program's copyright or
/// authors. `od --gvnix-version` prints the applet's own version.
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Od as gvnix_applet_api::AppletImpl>::META)
}

const HELP: &str = "\
Usage: od [OPTION]... [FILE]...
  or:  od [-abcdfilosx]... [FILE] [[+]OFFSET[.][b]]
  or:  od --traditional [OPTION]... [FILE] [[+]OFFSET[.][b] [+][LABEL][.][b]]

Write an unambiguous representation, octal bytes by default,
of FILE to standard output.  With more than one FILE argument,
concatenate them in the listed order to form the input.

With no FILE, or when FILE is -, read standard input.

If first and second call formats both apply, the second format is assumed
if the last operand begins with + or (if there are 2 operands) a digit.
An OFFSET operand means -j OFFSET.  LABEL is the pseudo-address
at first byte printed, incremented when dump is progressing.
For OFFSET and LABEL, a 0x or 0X prefix indicates hexadecimal;
suffixes may be . for octal and b for multiply by 512.

Mandatory arguments to long options are mandatory for short options too.
  -A, --address-radix=RADIX   output format for file offsets; RADIX is one
                                of [doxn], for Decimal, Octal, Hex or None
      --endian={big|little}   swap input bytes according the specified order
  -j, --skip-bytes=BYTES      skip BYTES input bytes first
  -N, --read-bytes=BYTES      limit dump to BYTES input bytes
  -S BYTES, --strings[=BYTES]  show only NUL terminated strings
                                of at least BYTES (3) printable characters
  -t, --format=TYPE           select output format or formats
  -v, --output-duplicates     do not use * to mark line suppression
  -w[BYTES], --width[=BYTES]  output BYTES bytes per output line;
                                32 is implied when BYTES is not specified
      --traditional           accept arguments in third form above
      --help        display this help and exit
      --version     output version information and exit


Traditional format specifications may be intermixed; they accumulate:
  -a   same as -t a,  select named characters, ignoring high-order bit
  -b   same as -t o1, select octal bytes
  -c   same as -t c,  select printable characters or backslash escapes
  -d   same as -t u2, select unsigned decimal 2-byte units
  -f   same as -t fF, select floats
  -i   same as -t dI, select decimal ints
  -l   same as -t dL, select decimal longs
  -o   same as -t o2, select octal 2-byte units
  -s   same as -t d2, select decimal 2-byte units
  -x   same as -t x2, select hexadecimal 2-byte units
  -B   same as -t o2, select octal 2-byte units
  -D   same as -t uI, select unsigned decimal 4-byte units
  -e   same as -t fD, select 8-byte doubles
  -F   same as -t fD, select 8-byte doubles
  -H   same as -t xI, select hexadecimal 4-byte units
  -I   same as -t dL, select decimal longs
  -L   same as -t dL, select decimal longs
  -O   same as -t oI, select octal 4-byte units
  -X   same as -t xI, select hexadecimal 4-byte units


TYPE is made up of one or more of these specifications:
  a          named character, ignoring high-order bit
  c          printable character or backslash escape
  d[SIZE]    signed decimal, SIZE bytes per integer
  f[SIZE]    floating point, SIZE bytes per float
  o[SIZE]    octal, SIZE bytes per integer
  u[SIZE]    unsigned decimal, SIZE bytes per integer
  x[SIZE]    hexadecimal, SIZE bytes per integer

SIZE is a number.  For TYPE in [doux], SIZE may also be C for
sizeof(char), S for sizeof(short), I for sizeof(int) or L for
sizeof(long).  If TYPE is f, SIZE may also be F for sizeof(float), D
for sizeof(double) or L for sizeof(long double).

Adding a z suffix to any type displays printable characters at the end of
each output line.


BYTES is hex with 0x or 0X prefix, and may have a multiplier suffix:
  b    512
  KB   1000
  K    1024
  MB   1000*1000
  M    1024*1024
and so on for G, T, P, E, Z, Y, R, Q.
Binary prefixes can be used, too: KiB=K, MiB=M, and so on.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/od>
or available locally via: info '(coreutils) od invocation'
";

#[cfg(test)]
/// Parse `argv` the way a unit test would: through `command()`, with the same `-S3`/`-w32`
/// rewrite the registry applies (lib.rs `INLINE_SHORT_VALUES`), panicking if clap refuses.
pub(crate) fn matches_for(argv: &[&str]) -> ArgMatches {
    let cmd = command();
    let args: Vec<OsString> = argv.iter().skip(1).map(OsString::from).collect();
    let clap_args =
        gvnix_applet_api::getopt::OptTable::new(&cmd).inline_optional_shorts(&args, &['S', 'w']);
    cmd.try_get_matches_from(
        std::iter::once(OsString::from(argv[0])).chain(clap_args.iter().cloned()),
    )
    .unwrap_or_else(|e| panic!("clap must accept {argv:?}: {e}"))
}

#[cfg(test)]
/// A `ParseCtx` in the reference container's locale: `testing::run` gives a stage
/// `LC_ALL=C.UTF-8` too (api-0.71), and that is what the goldens and `gnu-diff` run in.
pub(crate) fn ctx_for(argv: &[&str]) -> ParseCtx {
    let mut env = std::collections::BTreeMap::new();
    env.insert(OsString::from("LC_ALL"), OsString::from("C.UTF-8"));
    ParseCtx {
        prog: "od".into(),
        args: argv.iter().skip(1).map(OsString::from).collect(),
        env,
        ..ParseCtx::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core_parse(argv: &[&str]) -> Result<OdArgs, UsageError> {
        let cmd = command();
        let args: Vec<OsString> = argv.iter().skip(1).map(OsString::from).collect();
        // The registry rewrites `-S3`/`-w32` to `-S=3`/`-w=32` for clap; do the same.
        let clap_args = gvnix_applet_api::getopt::OptTable::new(&cmd)
            .inline_optional_shorts(&args, &['S', 'w']);
        let m = cmd
            .clone()
            .try_get_matches_from(
                std::iter::once(OsString::from(argv[0])).chain(clap_args.iter().cloned()),
            )
            .ok();
        let ctx = ParseCtx {
            args,
            options_cut: false,
            ..ParseCtx::default()
        };
        match m {
            Some(m) => parse(&m, &ctx),
            None => panic!("clap rejected {argv:?}"),
        }
    }

    #[test]
    fn defaults() {
        let a = core_parse(&["od"]).unwrap();
        assert_eq!(a.inv.skip, 0);
        assert_eq!(a.inv.limit, None);
        assert_eq!(a.inv.specs.len(), 1); // "oS": one octal-short spec
        assert_eq!(a.inv.radix, Radix::Oct);
        assert!(!a.inv.width_specified);
        assert_eq!(a.inv.width, 32);
        assert_eq!(a.inv.files.len(), 0);
    }

    #[test]
    fn type_errors_are_deferred_or_final() {
        let e = core_parse(&["od", "-tq1"]).unwrap_err();
        assert_eq!(e.message, "invalid character 'q' in type string ‘q1’");
        assert!(!e.hint && !e.deferred, "no Try line when the loop ends");
        // With a later getopt error the core cut the command line: deferred, so its
        // getopt error and the Try line follow (measured: `-tq1 -Q`).
        let ctx = ParseCtx {
            args: vec![OsString::from("-tq1")],
            options_cut: true,
            ..ParseCtx::default()
        };
        let e = parse(&command().get_matches_from(["od"]), &ctx).unwrap_err();
        assert!(e.deferred);
    }

    #[test]
    fn numeric_errors_are_fatal_without_try() {
        let e = core_parse(&["od", "-jx"]).unwrap_err();
        assert_eq!(e.message, "invalid -j argument 'x'");
        assert!(!e.hint);
        let e = core_parse(&["od", "--width=abc"]).unwrap_err();
        assert_eq!(e.message, "invalid --width argument 'abc'");
        let e = core_parse(&["od", "-w0x10"]).unwrap_err();
        assert_eq!(e.message, "invalid suffix in -w argument '0x10'");
        let e = core_parse(&["od", "-Ax"]).map(|a| a.inv.radix).unwrap();
        assert_eq!(e, Radix::Hex);
        let e = core_parse(&["od", "-Aq"]).unwrap_err();
        assert_eq!(
            e.message,
            "invalid output address radix 'q'; it must be one character from [doxn]"
        );
    }

    #[test]
    fn radix_takes_only_the_first_character() {
        // Measured: `-Adx` is decimal (od.c reads optarg[0]).
        let a = core_parse(&["od", "-Adx"]).unwrap();
        assert_eq!(a.inv.radix, Radix::Dec);
    }

    #[test]
    fn width_form() {
        // `-w 32` is a FILE operand: GNU reads `32` as a file name (measured).
        let a = core_parse(&["od", "-w", "32"]).unwrap();
        assert_eq!(a.inv.files, vec![OsString::from("32")]);
        assert!(!a.inv.width_specified || a.inv.width == 32);
        let a = core_parse(&["od", "-w32"]).unwrap();
        assert_eq!(a.inv.width, 32);
        assert!(a.inv.width_specified);
    }

    #[test]
    fn width_zero_and_negative_are_rejected() {
        // Deep-stage G9 regression: GNU aborts (exit 134, core dump) on a negative
        // width, but 05 §G9 reads every exit in 129..=192 as a signal death and its
        // edge-huge list feeds `--width=-9223372036854775808` to every applet. od
        // rejects a negative width with the usual invalid-argument wording instead
        // (docs/05 §G9: "rejecting the value ... fine"). `-w0` is treated the same
        // (review round 1, item 6): the reference dumps core for any width ≤ 0, gvnix
        // rejects it.
        for w in ["-9223372036854775808", "-1", "-42"] {
            let e = core_parse(&["od", &format!("--width={w}")]).unwrap_err();
            assert_eq!(e.message, format!("invalid --width argument '{w}'"));
            assert_eq!(e.code, Some(1));
            assert!(!e.hint);
        }
        // The short option is named the way GNU names it.
        let e = core_parse(&["od", "-w-1"]).unwrap_err();
        assert_eq!(e.message, "invalid -w argument '-1'");
        // `-w0` is rejected the same way (review round 1, item 6: gvnix treats every
        // width ≤ 0 as an invalid argument instead of reproducing GNU's abort).
        for w in ["-w0", "--width=0"] {
            let e = core_parse(&["od", w]).unwrap_err();
            assert_eq!(e.code, Some(1), "{w}");
            assert_eq!(
                e.message,
                format!(
                    "invalid {} argument '0'",
                    if w.starts_with("-w") { "-w" } else { "--width" }
                )
            );
        }
    }

    #[test]
    fn traditional_operands() {
        // `od f +5`: the offset is consumed, the file stays (od.c case 2).
        let a = core_parse(&["od", "f", "+5"]).unwrap();
        assert_eq!(a.inv.skip, 5);
        assert_eq!(a.inv.files, vec![OsString::from("f")]);
        // `od --traditional f +3 +11`: skip 3, pseudo-start 11-octal = 9, and the FILE
        // STAYS (od.c case 3 moves argv[optind] to slot 2 and advances by two; measured:
        // `0000003 (0000011) …` — the label form). `+9` would NOT parse: 9 is not an
        // octal digit (measured).
        let a = core_parse(&["od", "--traditional", "f", "+3", "+11"]).unwrap();
        assert_eq!(a.inv.skip, 3);
        assert_eq!(a.inv.pseudo_start, Some(9));
        assert_eq!(a.inv.files, vec![OsString::from("f")]);
        let e = core_parse(&["od", "--traditional", "f", "+3", "+9"]).unwrap_err();
        assert_eq!(e.earlier[0], "extra operand ‘+3’");
        assert_eq!(e.message, "compatibility mode supports at most one file");
        // A `.` makes it not an offset: it stays a file, and traditional mode refuses
        // the extra operand (measured: `--traditional f +10.5`).
        let e = core_parse(&["od", "--traditional", "f", "+10.5"]).unwrap_err();
        assert_eq!(e.earlier, vec!["extra operand ‘+10.5’".to_string()]);
        assert_eq!(e.message, "compatibility mode supports at most one file");
        assert!(e.hint, "the Try line comes with it");
        // Traditional format letters do not set `modern`: `od -c +5 f` still skips.
        let a = core_parse(&["od", "-c", "f", "+5"]).unwrap();
        assert_eq!(a.inv.skip, 5);
        assert_eq!(a.inv.files, vec![OsString::from("f")]);
        // …but a modern option does: `od -t c f +5` reads both files.
        let a = core_parse(&["od", "-t", "c", "f", "+5"]).unwrap();
        assert_eq!(a.inv.skip, 0);
        assert_eq!(a.inv.files.len(), 2);
    }

    #[test]
    fn endian_prefix_matching() {
        assert_eq!(
            core_parse(&["od", "--endian=b"]).unwrap().inv.endian_big,
            Some(true)
        );
        assert_eq!(
            core_parse(&["od", "--endian=little"])
                .unwrap()
                .inv
                .endian_big,
            Some(false)
        );
        let e = core_parse(&["od", "--endian=nope"]).unwrap_err();
        assert_eq!(
            e.message,
            "invalid argument ‘nope’ for ‘--endian’\nValid arguments are:\n  - ‘little’\n  - ‘big’"
        );
        let e = core_parse(&["od", "--endian="]).unwrap_err();
        assert!(
            e.message
                .starts_with("ambiguous argument ‘’ for ‘--endian’")
        );
    }

    #[test]
    fn strings_and_type_conflict() {
        // `-S` is REQUIRED in its short form: it eats the next token even when that
        // looks like an option (measured: `-S -c` → `invalid -S argument '-c'`).
        let e = core_parse(&["od", "-S", "-c"]).unwrap_err();
        assert_eq!(e.message, "invalid -S argument '-c'");
        // A bare `-S` (and a bare `-S` that would default to 3) never happens: only
        // `--strings` takes no value (od.c:1684).
        let e = core_parse(&["od", "-S"]).unwrap_err();
        assert_eq!(e.message, "option requires an argument -- 'S'");
        let a = core_parse(&["od", "--strings"]).unwrap();
        assert_eq!(a.inv.strings, Some(3));
        let a = core_parse(&["od", "-S5"]).unwrap();
        assert_eq!(a.inv.strings, Some(5));
        // `-S3 -t c`: the type may not combine with string dumping (od.c:1688).
        let e = core_parse(&["od", "-S3", "-t", "c"]).unwrap_err();
        assert_eq!(e.message, "no type may be specified when dumping strings");
    }

    #[test]
    fn old_offset_parsing() {
        let o = |s: &str| old_offset(&OsString::from(s));
        assert_eq!(o("+10"), Some(8)); // octal
        assert_eq!(o("+0x10"), Some(16));
        assert_eq!(o("+10b"), Some(8 * 512)); // 10 is octal
        assert_eq!(o("+10.5"), None); // a `.` is not an offset in GNU 9.4 (measured)
        assert_eq!(o("+9"), None); // 9 is not an octal digit
        assert_eq!(o("+09"), None);
        assert_eq!(o(""), None);
        assert_eq!(o("+"), None);
    }

    #[test]
    fn display_options() {
        assert_eq!(
            core_parse(&["od", "--help"]).unwrap().display,
            Some(Display::Help)
        );
        assert_eq!(
            core_parse(&["od", "--version"]).unwrap().display,
            Some(Display::Version)
        );
        // An option after `--help` is not read (the walk stops there, like GNU).
        let a = core_parse(&["od", "--help", "-tq1"]).unwrap();
        assert_eq!(a.display, Some(Display::Help));
    }

    #[test]
    fn help_and_version_are_gnus_texts() {
        assert!(help_text().starts_with("Usage: od [OPTION]... [FILE]..."));
        // GNU's text (78 lines) plus the nine traditional aliases GNU accepts but its
        // --help omits (-B -D -e -F -H -I -L -O -X; spec card §2 lists them in scope):
        // G11 requires every in-scope option to be listed, and the gnu-diff.yaml header
        // sanctions "GNU's with the gvnix extras".
        assert_eq!(help_text().lines().count(), 87);
        for o in ["-B", "-D", "-e", "-F", "-H", "-I", "-L", "-O", "-X"] {
            assert!(
                help_text().contains(&format!("  {o}   same as -t ")),
                "--help does not list {o}"
            );
        }
        // the core's text: the reference's shape and version (08 §2, api-0.137), and never
        // the upstream program's identity
        assert!(
            version_text().starts_with("od (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text(),
        );
        assert!(!version_text().contains("Free Software Foundation"));
        assert!(!version_text().contains("Jim Meyering"));
    }
}
