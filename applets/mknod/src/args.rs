use gvnix_applet_api::fs;
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `NAME TYPE [MAJOR MINOR]` (TYPE `b` block, `c`/`u`
// character, `p` FIFO; MAJOR and MINOR required for b/c/u, refused for p; each number
// `0x`/`0X` hexadecimal, a leading `0` octal, else decimal, each fitting 32 bits) and
// `-m, --mode=MODE` (as mkfifo: `a=rw` − umask by default; an explicit mode set exactly).
// Out of scope (spec card §3): `-Z` and `--context`, kept in `command()` so `--help`
// lists them and refused by `parse()` with `UsageError::unsupported`.
//
// The option table below is upstream's `uu_app()` (08 §1.1 approach 3) with changes, each
// marked where it is used:
//   * GNU's option order and wording instead of `uucore::translate!`. GNU's `--help`
//     lists `-m, --mode`, `-Z`, `--context[=CTX]`, `--help`, `--version` (measured:
//     `cargo xtask gnu-run mknod -- --help`); that is the order `command()` uses.
//   * clap's automatic `-h`/`-V` are off: GNU's optstring is `"m:Z"` (src/mknod.c), so
//     `mknod -h` is `invalid option -- 'h'` (measured).
//   * the operands are not `.required(true)`: GNU's own messages are `mknod: missing
//     operand` and friends (measured), which `parse()` produces. Upstream's requirement
//     is listed in UPSTREAM.md.
//   * `-m` gains `allow_hyphen_values(true)`: glibc's `m:` takes a value that starts with
//     a dash (measured: `mknod f p -m -w` makes the FIFO), as `mkfifo`'s does.
//
// GNU's optstring has no leading `+`, so options are recognised after operands
// (`mknod f p -m 600` sets the mode) — no `trailing_var_arg`, and the positionals are a
// plain value (measured: `cargo xtask gnu-run mknod -- f p -m 600`).
//
// The whole argument validation is in `parse()`, in GNU's order (src/mknod.c, 9.4):
// the mode is checked before the operand count (`mknod -m bogus` alone is `invalid
// mode`, measured), the count/type dispatch before the numbers, and every refusal that
// GNU prints without the "Try" line (`invalid mode`, `invalid major/minor device
// number`, `invalid device`) is a `UsageError::fatal`. The numbers are parsed and the
// `rdev` computed here so a bad one is refused before anything is made (card §7
// pitfall 5); `fs::makedev` is pure, so `parse()` may call it.

/// The option ids, as in upstream `src/uu/mknod/src/mknod.rs` (`mod options`); `HELP` and
/// `VERSION` are ours (upstream takes them from clap). Upstream's `TYPE`, `MAJOR` and
/// `MINOR` ids are not here: their positionals are one `Append` list, dispatched in
/// `parse()` (UPSTREAM.md).
mod options {
    pub const MODE: &str = "mode";
    pub const SECURITY_CONTEXT: &str = "z";
    pub const CONTEXT: &str = "context";
    pub const MKNODE: &str = "mknod";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What `--help`/`--version` asks for: glibc prints it from inside the option loop and
/// exits, so it wins over every later check (measured: `mknod -m bogus --help` and
/// `mknod -Z --help` print the help). When both are given, the one the command line
/// gives first wins (`display_in_order`, as `applets/link` does; measured: GNU prints
/// the version for `mknod --version --help`). The text is gvnix's, not GNU's bytes —
/// see `help_text`, `version_text` and NOTES.md.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// What TYPE names, decided by its first byte as GNU does (`switch (argv[optind +
/// 1][0])`, src/mknod.c: "Only check the first character, to allow mnemonic usage like
/// 'mknod /dev/rst0 character 18 0'").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `b` — block (buffered) special file.
    Block,
    /// `c` or `u` — character (unbuffered) special file.
    Char,
    /// `p` — FIFO.
    Fifo,
}

#[derive(Clone, Debug)]
pub struct MknodArgs {
    /// Set only by `--help`/`--version`; then nothing else happens (`run()` prints the
    /// text and exits).
    pub display: Option<Display>,
    /// `-m MODE` as typed, syntax-checked. `None` means the default `a=rw - umask`.
    /// The value of the mode is computed in `run()`: it needs the run's umask, which
    /// `parse()` is not given.
    pub mode: Option<String>,
    /// The NAME operand.
    pub name: OsString,
    /// The TYPE operand, as typed (`pipe` stays `pipe` in the `type` attribute).
    pub type_arg: OsString,
    /// What TYPE names.
    pub kind: Kind,
    /// MAJOR and MINOR as typed, for a device node; `None` for a FIFO.
    pub major: Option<OsString>,
    pub minor: Option<OsString>,
}

/// The mode `parse_gnu_mode` is called with: `a=rw`, GNU's `MODE_RW_UGO` (src/mknod.c)
/// and the FIFO default of spec card §2.
pub const RW_UGO: u32 = 0o666;

/// GNU's `NODEV` (`<sys/sysmacros.h>`, src/mknod.c: `if (device == NODEV)`): the device
/// number GNU refuses with `invalid device` before the syscall. On the reference (Linux,
/// 64-bit `dev_t`) that is `u64::MAX`, which `makedev(0xffffffff, 0xffffffff)` packs to
/// (measured: `cargo xtask gnu-run mknod -- x c 4294967295 4294967295` is
/// `mknod: invalid device 4294967295 4294967295`).
const NODEV: u64 = u64::MAX;

/// The file permission bits: GNU refuses a mode specification that names anything else,
/// the special bits included (`mknod: mode must specify only file permission bits`,
/// measured for `-m 1777`).
const PERMISSION_BITS: u32 = 0o777;

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("mknod")
        // the version the core prints in its own metadata and the house `--version`
        // banner quotes (the core sets the same on its copy of the command,
        // crates/gvnix-applet-api/src/registry.rs); clap itself prints none, so
        // `--version` reaches `parse()`/`run()` like any other flag.
        .version(<crate::Mknod as AppletImpl>::META.version)
        .about("Create the special file NAME of the given TYPE.")
        .override_usage("mknod [OPTION]... NAME TYPE [MAJOR MINOR]")
        // the usage line first, then the description, then the options, as GNU prints
        // them (as applets/ln): GNU's --help starts with the Usage line
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated option (`mknod -m 600 -m 700 f p` is `-m 700`), as
        // upstream's `overrides_with(MODE)` does; `args_override_self` does it for all.
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's `--help` order: -m, -Z, --context[=CTX], --help, --version (measured).
        .arg(
            Arg::new(MODE)
                .short('m')
                .long(MODE)
                .value_name("MODE")
                .allow_hyphen_values(true)
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .help("set file permission bits to MODE, not a=rw - umask"),
        )
        .arg(
            Arg::new(SECURITY_CONTEXT)
                .short('Z')
                .action(ArgAction::SetTrue)
                .help("set the SELinux security context to default type"),
        )
        // GNU's `--context[=CTX]` (longopts, src/mknod.c): the value is optional.
        .arg(
            Arg::new(CONTEXT)
                .long(CONTEXT)
                .value_name("CTX")
                .num_args(0..=1)
                .help(
                    "like -Z, or if CTX is specified then set the SELinux or SMACK \
                       security context to CTX",
                ),
        )
        // `--help`/`--version` are plain flags (`hostid`, `ln`, `nproc` do the same): the
        // texts they print are gvnix's, rendered by `help_text`/`version_text` from
        // `run()`, so clap's own actions must not print them.
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        // The positionals: NAME TYPE [MAJOR MINOR], and any number beyond (GNU reports
        // `extra operand` itself). Not `required`: GNU's own `missing operand` messages
        // come from `parse()` (card §7 pitfall 4). Hidden, so `--help` has no
        // `Arguments:` section — GNU's help has none either (measured), and clap's
        // `Arguments: [mknod]...` line is not GNU's text.
        .arg(
            Arg::new(MKNODE)
                .hide(true)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString))
                .value_hint(clap::ValueHint::AnyPath),
        )
}

/// The text of `mknod --help` (stdout, exit 0): gvnix's rendering of `command()`, whose
/// usage lines, option rows and help strings are GNU's (src/mknod.c), with the options
/// declared in GNU's order and no `Arguments:` section because the operands are hidden.
/// See NOTES.md.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `mknod --version` (stdout, exit 0), gvnix's own banner as in the other
/// coreutils applets (`hostid`, `ln`, `basename`).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Mknod as gvnix_applet_api::AppletImpl>::META)
}

/// `-m MODE` is validated here in GNU's order — the mode is checked before the operand
/// count (measured: `mknod -m bogus` alone is `invalid mode`, src/mknod.c parses the
/// mode before it counts). GNU prints `mknod: invalid mode` with the specification
/// **not** quoted, and `mknod: mode must specify only file permission bits` for a
/// specification naming the special bits; both are `error(EXIT_FAILURE, 0, …)`: one
/// line, exit 1, no "Try 'mknod --help'" line.
fn mode_spec(m: &clap::ArgMatches) -> Result<Option<String>, UsageError> {
    let Some(os) = m.get_one::<OsString>(options::MODE) else {
        return Ok(None);
    };
    // GNU: `error (EXIT_FAILURE, 0, _("invalid mode"))` — the message alone.
    let bad = || UsageError::fatal("invalid mode", 1);
    // A mode specification is ASCII, so bytes that are not valid UTF-8 are not a mode;
    // the message does not carry them either (GNU prints none).
    let Some(spec) = os.to_str() else {
        return Err(bad());
    };
    // The umask cannot add bits a specification does not name, so the syntax and the
    // special-bit refusal are the same whatever the run's umask is.
    let g = parse_gnu_mode_bits(spec, RW_UGO, 0).map_err(|_| bad())?;
    if g.mode & !PERMISSION_BITS != 0 {
        return Err(UsageError::fatal(
            "mode must specify only file permission bits",
            1,
        ));
    }
    Ok(Some(spec.to_owned()))
}

/// One device number as GNU's `xstrtoumax (s, nullptr, 0, &i, "")` reads it (card §2):
/// optional sign, then `0x`/`0X` hexadecimal, a leading `0` octal, else decimal — the
/// whole string must be digits, and the value must fit 32 bits (GNU then checks
/// `i != (major_t) i`, measured: `4294967296` is `invalid major device number`).
/// `None` is any GNU refuses: trailing junk (`12abc`), a bad digit for the radix (`08`),
/// an empty or prefix-only specification (`0x`), **any** `-` specification — GNU's
/// `xstrtoumax` refuses `-0` too (measured: `cargo xtask gnu-run mknod -- -- x c -0 1`
/// is `mknod: invalid major device number ‘-0’`) — or a value over 32 bits.
pub(crate) fn parse_dev_number(s: &OsStr) -> Option<u32> {
    // The mode-like operands are compared as bytes; a name is not a number, and a
    // non-UTF-8 specification is never one GNU accepts (measured: `mknod f c $'\xff' 1`).
    let b = s.to_str()?.as_bytes();
    let mut i = 0;
    // strtol skips leading whitespace before the sign.
    while matches!(b.get(i), Some(b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')) {
        i += 1;
    }
    // A leading `+` is accepted (measured: `mknod x c +0 1` reaches the syscall); any `-`
    // is refused here, `-0` included (GNU's xstrtoumax, measured above).
    if b.get(i) == Some(&b'+') {
        i += 1;
    }
    // base 0: the radix follows the prefix. A lone `0` is decimal 0 (strtol parses it).
    let (radix, digits) = match (b.get(i), b.get(i + 1)) {
        (Some(b'0'), Some(b'x') | Some(b'X')) => (16, i + 2),
        (Some(b'0'), _) => (8, i),
        _ => (10, i),
    };
    let mut value: u64 = 0;
    let mut n_digits = 0;
    while let Some(&c) = b.get(digits + n_digits) {
        let d = if c.is_ascii_digit() {
            u32::from(c - b'0')
        } else if c.is_ascii_hexdigit() {
            u32::from(c | 0x20) - u32::from(b'a') + 10
        } else {
            break;
        };
        if d >= radix {
            break;
        }
        value = value
            .checked_mul(u64::from(radix))?
            .checked_add(u64::from(d))?;
        n_digits += 1;
    }
    if n_digits == 0 || digits + n_digits != b.len() {
        return None; // empty, prefix-only, or trailing junk
    }
    u32::try_from(value).ok() // GNU: `i != (major_t) i` → over 32 bits is invalid
}

/// GNU's operand-count and TYPE dispatch (src/mknod.c): `expected_operands` is 2 when
/// there is no second operand or the second starts with `p`, else 4; then the count is
/// compared and TYPE is dispatched on its first byte. Every message quotes with GNU's
/// `quote()` (`‘…’` in a UTF-8 locale) — `quote_name(.., QuoteStyle::Locale)`, card §7
/// pitfall 7.
fn dispatch(operands: &[OsString]) -> Result<MknodArgs, UsageError> {
    let n = operands.len();
    // `argv[optind + 1][0] == 'p'` in C: the first byte of the second operand — bytes,
    // not `to_str`: a non-UTF-8 TYPE starting with `p` (`p\377`) is a FIFO to GNU, which
    // looks only at that first byte.
    let second_is_p = operands
        .get(1)
        .is_some_and(|o| o.as_encoded_bytes().first() == Some(&b'p'));
    let expected = if n < 2 || second_is_p { 2 } else { 4 };
    if n < expected {
        // GNU: `missing operand`, else `missing operand after <quote(last operand)>`;
        // the "Special files" line when 4 were expected and exactly 2 were given
        // (card §7 pitfall 4).
        let msg = if n == 0 {
            "missing operand".to_owned()
        } else {
            let last = quote_name(operands[n - 1].as_os_str(), QuoteStyle::Locale);
            format!("missing operand after {last}")
        };
        let msg = if expected == 4 && n == 2 {
            format!(
                "{msg}\nSpecial files require major and minor device numbers.",
                msg = msg
            )
        } else {
            msg
        };
        return Err(UsageError::new(msg));
    }
    if n > expected {
        // GNU: `extra operand <quote(argv[optind + expected])>`; the "Fifos" line when
        // exactly two extras were given to a FIFO (card §7 pitfall 4).
        let extra = quote_name(operands[expected].as_os_str(), QuoteStyle::Locale);
        let msg = if expected == 2 && n == 4 {
            format!("extra operand {extra}\nFifos do not have major and minor device numbers.",)
        } else {
            format!("extra operand {extra}")
        };
        return Err(UsageError::new(msg));
    }
    // n == expected: dispatch on the first byte of TYPE.
    let type_arg = operands[1].clone(); // kept as typed (attribute, and the first byte
    // below is the only place its bytes are interpreted)
    let kind = match type_arg.as_encoded_bytes().first().copied() {
        Some(b'b') => Kind::Block,
        Some(b'c') | Some(b'u') => Kind::Char,
        Some(b'p') => Kind::Fifo,
        // GNU: `invalid device type <quote(TYPE)>` + the Try line (measured: `mknod x
        // z 1 2`, `mknod f "" 1 2` — the whole TYPE operand is quoted, not its first
        // byte; an empty TYPE quotes as ‘’).
        _ => {
            return Err(UsageError::new(format!(
                "invalid device type {}",
                quote_name(operands[1].as_os_str(), QuoteStyle::Locale)
            )));
        }
    };
    if kind == Kind::Fifo {
        return Ok(MknodArgs {
            display: None, // filled in by the caller
            mode: None,    // filled in by the caller
            name: operands[0].clone(),
            type_arg,
            kind,
            major: None,
            minor: None,
        });
    }
    // A device: MAJOR and MINOR, parsed and range-checked here so a bad one is refused
    // before anything is made (card §7 pitfall 5), `rdev` computed with the core's
    // `fs::makedev` (api-0.123). GNU: `invalid major device number <quote(s)>` first,
    // then minor, then its `device == NODEV` check — `invalid device <s> <t>`, both
    // unquoted there (src/mknod.c; measured for `4294967295 4294967295`, whose packed
    // number is NODEV on the reference); all are `error(EXIT_FAILURE, …)`: exit 1, no Try.
    let major_s = &operands[2];
    let minor_s = &operands[3];
    let bad_major = UsageError::fatal(
        format!(
            "invalid major device number {}",
            quote_name(major_s.as_os_str(), QuoteStyle::Locale)
        ),
        1,
    );
    let major = parse_dev_number(major_s).ok_or(bad_major)?;
    let bad_minor = UsageError::fatal(
        format!(
            "invalid minor device number {}",
            quote_name(minor_s.as_os_str(), QuoteStyle::Locale)
        ),
        1,
    );
    let minor = parse_dev_number(minor_s).ok_or(bad_minor)?;
    // GNU: `if (device == NODEV)`, where `device` is `makedev(major, minor)` — measured:
    // `4294967295 4294967295` packs to NODEV (`u64::MAX` on the reference) and gets
    // `invalid device`. A platform whose dev_t is narrower loses bits too (card §6:
    // Windows, makedev is `None`); GNU prints both numbers as typed, unquoted.
    if fs::makedev(u64::from(major), u64::from(minor)).is_none_or(|d| d == NODEV) {
        return Err(UsageError::fatal(
            format!(
                "invalid device {} {}",
                // lint: allow(lossy) an error message echoes the numbers as typed
                major_s.to_string_lossy(), // lint: allow(lossy) an error message echoes them as typed
                // lint: allow(lossy) an error message echoes the numbers as typed
                minor_s.to_string_lossy()
            ),
            1,
        ));
    }
    Ok(MknodArgs {
        display: None, // filled in by the caller
        mode: None,    // filled in by the caller
        name: operands[0].clone(),
        type_arg,
        kind,
        major: Some(major_s.clone()),
        minor: Some(minor_s.clone()),
    })
}

/// The display GNU's option loop finds first: options are read left to right, and an
/// abbreviation of a long option is the option (measured: `mknod --vers` prints the
/// version; `infer_long_args` above). After `--` every word is an operand, so nothing
/// there is an option. As `applets/link`.
fn display_in_order(c: &ParseCtx) -> Option<Display> {
    let mut after_ddash = false;
    for a in &c.args {
        let s = a.to_string_lossy(); // lint: allow(lossy) naming an option
        if after_ddash {
            continue;
        }
        if s == "--" {
            after_ddash = true;
            continue;
        }
        if s.starts_with("--") && "--help".starts_with(s.as_ref()) {
            return Some(Display::Help);
        }
        if s.starts_with("--") && "--version".starts_with(s.as_ref()) {
            return Some(Display::Version);
        }
    }
    None
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<MknodArgs, UsageError> {
    use options::*;
    // `--help`/`--version` are handled inside the option loop and exit there (measured:
    // `mknod -m bogus --help` and `mknod -Z --help` print the help), so they outrank
    // every check below; the text is printed by `run()`. Which of the two wins is the
    // option loop's order (as `applets/link`; measured: GNU prints the version for
    // `mknod --version --help`). The flags only say that one was found.
    if m.get_flag(HELP) || m.get_flag(VERSION) {
        // `display_in_order` reads the command line itself; if it finds nothing (an empty
        // or mismatched `ParseCtx.args`), fall back to the flags, which say one was
        // given. With both flags set and no order to read, `--help` wins.
        let display = display_in_order(c).or(Some(if m.get_flag(HELP) {
            Display::Help
        } else {
            Display::Version
        }));
        return Ok(MknodArgs {
            display,
            mode: None,
            name: OsString::new(),
            type_arg: OsString::new(),
            kind: Kind::Fifo,
            major: None,
            minor: None,
        });
    }
    // Spec card §3: out of scope, refused rather than half-implemented.
    if m.get_flag(SECURITY_CONTEXT) {
        return Err(UsageError::unsupported("-Z"));
    }
    if m.contains_id(CONTEXT) {
        return Err(UsageError::unsupported("--context"));
    }
    let operands: Vec<OsString> = m
        .get_many::<OsString>(MKNODE)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    // GNU's order: the mode first (`mknod -m bogus` alone is `invalid mode`, measured).
    let mode = mode_spec(m)?;
    let mut a = dispatch(&operands)?;
    a.mode = mode;
    Ok(a)
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "mknod".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> clap::ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("mknod").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> MknodArgs {
        let mut a = parse(&matches_for(args), &ctx_for(args)).expect("parse");
        a.display = None; // the fields below describe the node, not the display flags
        a
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// G3 item 1 (card §8): every in-scope flag, alone, long, with `=`, abbreviated.
    #[test]
    fn the_in_scope_flags() {
        let a = p(&["f", "p"]);
        assert_eq!(a.mode, None);
        assert_eq!(a.name, OsString::from("f"));
        assert_eq!(a.type_arg, "p");
        assert_eq!(a.kind, Kind::Fifo);
        assert_eq!(p(&["-m", "600", "f", "p"]).mode.as_deref(), Some("600"));
        assert_eq!(p(&["-m600", "f", "p"]).mode.as_deref(), Some("600"));
        assert_eq!(
            p(&["--mode=600", "f", "p"]).mode.as_deref(),
            Some("600"),
            "long option with `=`"
        );
        assert_eq!(
            p(&["--mode", "a=rw,u+x", "f", "p"]).mode.as_deref(),
            Some("a=rw,u+x"),
            "long option with a separate value"
        );
        assert_eq!(p(&["--mo", "600", "f", "p"]).mode.as_deref(), Some("600"));
        // a repeated option is the last one
        assert_eq!(
            p(&["-m", "600", "-m", "700", "f", "p"]).mode.as_deref(),
            Some("700")
        );
        // `-m` takes a value that starts with a dash, as glibc does for `m:`
        assert_eq!(p(&["-m", "-w", "f", "p"]).mode.as_deref(), Some("-w"));
        // the device operands are kept as typed
        let a = p(&["f", "c", "0x1", "3"]);
        assert_eq!(
            (a.kind, a.major.as_deref(), a.minor.as_deref()),
            (
                Kind::Char,
                Some(std::ffi::OsStr::new("0x1")),
                Some(std::ffi::OsStr::new("3"))
            )
        );
        let a = p(&["f", "u", "1", "3"]);
        assert_eq!(a.kind, Kind::Char, "`u` is a character device");
        let a = p(&["f", "b", "7", "0"]);
        assert_eq!(a.kind, Kind::Block);
    }

    /// The mnemonic TYPEs: only the first byte counts (src/mknod.c), measured.
    #[test]
    fn type_is_dispatched_on_its_first_byte() {
        assert_eq!(p(&["f", "pipe"]).kind, Kind::Fifo);
        assert_eq!(p(&["f", "character", "1", "3"]).kind, Kind::Char);
        // a FIFO with operands is refused, a mnemonic FIFO still is
        let e = err(&["f", "pipe", "1"]);
        assert_eq!(e.message, "extra operand ‘1’");
    }

    #[test]
    fn options_after_operands_are_still_options() {
        // GNU's optstring has no `+`, so `mknod f p -m 600` sets the mode (measured).
        let a = p(&["f", "p", "-m", "600"]);
        assert_eq!(a.mode.as_deref(), Some("600"));
        // `--` ends the options; what follows is an operand — a lone `-m` is a NAME,
        // and GNU wants the TYPE after it (measured: `missing operand after ‘-m’`)
        let e = err(&["--", "-m"]);
        assert_eq!(e.message, "missing operand after ‘-m’");
    }

    /// Card §7 pitfall 4, every form, with GNU's messages and the Try line.
    #[test]
    fn operand_counts_are_gnus() {
        // none
        let e = err(&[]);
        assert_eq!(e.message, "missing operand");
        assert!(e.hint);
        // NAME
        let e = err(&["p"]);
        assert_eq!(e.message, "missing operand after ‘p’");
        assert!(e.hint);
        // NAME b|c|u (or an unknown TYPE) without numbers: the "Special files" line
        for type_arg in ["b", "c", "u", "z", ""] {
            let e = err(&["f", type_arg]);
            assert_eq!(
                e.message,
                format!(
                    "missing operand after ‘{type_arg}’\nSpecial files require major and minor device numbers."
                ),
                "{type_arg:?}"
            );
            assert!(e.hint);
        }
        // NAME c 1: no second line
        let e = err(&["f", "c", "1"]);
        assert_eq!(e.message, "missing operand after ‘1’");
        assert!(e.hint);
        // NAME p 1 2: the "Fifos" line
        let e = err(&["f", "p", "1", "2"]);
        assert_eq!(
            e.message,
            "extra operand ‘1’\nFifos do not have major and minor device numbers."
        );
        assert!(e.hint);
        // a FIFO with more than the two extras: only the first extra is quoted, no note
        let e = err(&["f", "p", "1", "2", "3"]);
        assert_eq!(e.message, "extra operand ‘1’");
        // an unknown TYPE with numbers
        let e = err(&["f", "z", "1", "2"]);
        assert_eq!(e.message, "invalid device type ‘z’");
        assert!(e.hint);
        // a name that starts with a `-` is still an operand after `--`
        let e = err(&["--", "f", "z"]);
        assert_eq!(
            e.message,
            "missing operand after ‘z’\nSpecial files require major and minor device numbers."
        );
    }

    /// Card §7 pitfall 5: bad numbers, exit 1, nothing made, no Try line; the major is
    /// checked before the minor (measured: `mknod x c abc abc` is the major's error).
    #[test]
    fn bad_numbers_are_fatal_without_the_try_line() {
        let e = err(&["f", "c", "abc", "1"]);
        assert_eq!(e.message, "invalid major device number ‘abc’");
        assert!(!e.hint);
        assert_eq!(e.code, Some(1));
        let e = err(&["f", "c", "1", "abc"]);
        assert_eq!(e.message, "invalid minor device number ‘abc’");
        let e = err(&["f", "c", "1", "4294967296"]);
        assert_eq!(e.message, "invalid minor device number ‘4294967296’");
        let e = err(&["f", "c", "4294967296", "1"]);
        assert_eq!(e.message, "invalid major device number ‘4294967296’");
        // the empty specification is not a number either (measured: `mknod x c '' 1`)
        let e = err(&["f", "c", "", "1"]);
        assert_eq!(e.message, "invalid major device number ‘’");
        // any `-` specification: GNU's xstrtoumax refuses `-0` too (measured after `--`,
        // so `-0` is an operand and not an invalid option)
        let e = err(&["--", "f", "c", "-0", "1"]);
        assert_eq!(e.message, "invalid major device number ‘-0’");
        assert_eq!(e.code, Some(1));
        let e = err(&["--", "f", "c", "1", "-0"]);
        assert_eq!(e.message, "invalid minor device number ‘-0’");
    }

    /// The pair at the 32-bit bound packs to NODEV, and GNU refuses it with
    /// `invalid device` before the syscall (measured: `cargo xtask gnu-run mknod -- x c
    /// 4294967295 4294967295`); the numbers are echoed as typed, unquoted, exit 1.
    #[test]
    fn the_noded_pair_is_invalid_device() {
        let e = err(&["f", "c", "4294967295", "4294967295"]);
        assert_eq!(e.message, "invalid device 4294967295 4294967295");
        assert_eq!(e.code, Some(1));
        assert!(!e.hint);
        // a neighbour pair still parses (the kernel's own answer comes at run)
        let a = p(&["f", "c", "4294967294", "4294967295"]);
        assert_eq!(a.kind, Kind::Char);
    }

    /// A TYPE that is not valid UTF-8 but starts with `p` is a FIFO: GNU's C looks only
    /// at `argv[optind + 1][0]`. The golden harness passes UTF-8 arguments only
    /// (api-0.6), so this is checked here with the bytes `p\377` (as in
    /// `a_mode_that_is_not_utf8_is_invalid`).
    #[test]
    fn a_non_utf8_type_starting_with_p_is_a_fifo() {
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        let os = b"p\xff".to_os_str().expect("os bytes");
        let m = command()
            .try_get_matches_from(["mknod".as_ref(), "f".as_ref(), os])
            .expect("clap takes any bytes as an operand");
        let a = parse(&m, &ctx_for(&[])).expect("p-0xff is a FIFO to GNU");
        assert_eq!(a.kind, Kind::Fifo);
        assert_eq!(a.major, None);
        // and with the numbers it is still the FIFO rule: the extras are refused
        let m = command()
            .try_get_matches_from([
                "mknod".as_ref(),
                "f".as_ref(),
                os,
                "1".as_ref(),
                "2".as_ref(),
            ])
            .expect("clap takes any bytes as operands");
        let e = parse(&m, &ctx_for(&[])).expect_err("a FIFO takes no numbers");
        assert_eq!(
            e.message,
            "extra operand ‘1’\nFifos do not have major and minor device numbers."
        );
    }

    /// G3 item 1 (card §8): the number parser — hex, octal, decimal, the 32-bit bound.
    #[test]
    fn the_number_parser_is_gnus_xstrtoumax() {
        let ok = |s: &str| parse_dev_number(&OsString::from(s));
        assert_eq!(ok("0"), Some(0));
        assert_eq!(ok("1"), Some(1));
        assert_eq!(ok("0x10"), Some(0x10), "hexadecimal");
        assert_eq!(ok("0X10"), Some(0x10), "hexadecimal, upper X");
        assert_eq!(ok("0xdeadbeef"), Some(0xdead_beef));
        assert_eq!(ok("010"), Some(8), "octal");
        assert_eq!(ok("0777"), Some(511));
        assert_eq!(ok("42"), Some(42), "decimal");
        assert_eq!(ok("+1"), Some(1), "a leading + is accepted (measured)");
        assert_eq!(ok("+0"), Some(0), "and so is +0 (measured)");
        // GNU's xstrtoumax refuses any `-`, `-0` included (measured:
        // `cargo xtask gnu-run mknod -- -- x c -0 1` is `invalid major device number ‘-0’`)
        assert_eq!(ok("-0"), None, "-0 is not a number to GNU");
        assert_eq!(
            ok(" 12"),
            Some(12),
            "leading whitespace, as strtol skips it"
        );
        assert_eq!(ok("4294967295"), Some(u32::MAX), "the 32-bit bound");
        assert_eq!(ok("0xffffffff"), Some(u32::MAX));
        // GNU refuses all of these (measured for the first six)
        assert_eq!(ok("4294967296"), None, "over 32 bits");
        assert_eq!(ok("0x100000000"), None);
        assert_eq!(ok("18446744073709551616"), None, "over u64");
        assert_eq!(ok("99999999999999999999999999"), None);
        assert_eq!(ok(""), None, "empty");
        assert_eq!(ok("0x"), None, "prefix only");
        assert_eq!(ok("08"), None, "not an octal digit");
        assert_eq!(ok("12abc"), None, "trailing junk");
        assert_eq!(ok("abc"), None);
        assert_eq!(ok("-1"), None, "a negative, `-1` included");
        assert_eq!(ok("1 2"), None, "trailing space");
    }

    /// GNU: `error (EXIT_FAILURE, 0, _("invalid mode"))` — the message alone, the
    /// specification **not** quoted, exit 1, no "Try" line (measured).
    #[test]
    fn bad_modes_are_gnus_invalid_mode() {
        for spec in [
            "", "bogus", "u+x,", ",u+x", "9", "0999", "a+q", "17777", "X",
        ] {
            let e = err(&["-m", spec, "f", "p"]);
            assert_eq!(e.message, "invalid mode", "{spec:?}");
            assert!(!e.hint, "{spec:?}");
            assert_eq!(e.code, Some(1), "{spec:?}");
        }
        // the mode is checked before the operand count (measured: `mknod -m bogus`)
        let e = err(&["-m", "bogus"]);
        assert_eq!(e.message, "invalid mode");
    }

    /// A specification naming the special bits: GNU refuses it before anything is made
    /// (measured: `-m 1777`, `-m u+s`).
    #[test]
    fn special_bits_are_refused() {
        for spec in ["1777", "2755", "07777", "+t", "u+s"] {
            let e = err(&["-m", spec, "f", "p"]);
            assert_eq!(
                e.message, "mode must specify only file permission bits",
                "{spec:?}"
            );
            assert!(!e.hint, "{spec:?}");
            assert_eq!(e.code, Some(1), "{spec:?}");
        }
    }

    /// A mode specification with bytes that are not valid UTF-8 is not a mode; the
    /// message does not carry the bytes (GNU prints none). The golden harness passes
    /// UTF-8 arguments only (api-0.6), so this is checked here.
    #[test]
    fn a_mode_that_is_not_utf8_is_invalid() {
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        for bytes in [b"u+\xc3(".as_slice(), b"\xff".as_slice()] {
            let os = bytes.to_os_str().expect("os bytes");
            let m = command()
                .try_get_matches_from([
                    "mknod".as_ref(),
                    "-m".as_ref(),
                    os,
                    "f".as_ref(),
                    "p".as_ref(),
                ])
                .expect("clap takes any bytes as the value of -m");
            let e = parse(&m, &ctx_for(&[])).expect_err("invalid mode");
            assert_eq!(e.message, "invalid mode");
            assert_eq!(e.code, Some(1));
            assert!(!e.hint);
        }
    }

    #[test]
    fn out_of_scope_options_are_refused() {
        // Spec card §3: `-Z` and `--context`.
        for args in [
            vec!["-Z", "f", "p"],
            vec!["--context=x", "f", "p"],
            vec!["--context", "f", "p"],
            vec!["-m", "600", "-Z", "f", "p"],
        ] {
            let e = err(&args);
            let want = if args.iter().any(|a| a.starts_with("--context")) {
                "option '--context' is not supported by gvnix yet"
            } else {
                "option '-Z' is not supported by gvnix yet"
            };
            assert_eq!(e.message, want, "{args:?}");
        }
    }

    /// The options `--help` lists (G11): every in-scope one, plus the refused ones; no
    /// `Arguments:` section, because GNU's help has none either.
    #[test]
    fn help_lists_every_option() {
        let h = help_text();
        for want in [
            "-m, --mode <MODE>",
            "-Z",
            "--context",
            "--help",
            "--version",
        ] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
        assert!(
            !h.contains("Arguments:"),
            "GNU's mknod help has no Arguments section:\n{h}"
        );
    }

    /// `--version` prints the house banner (NOTES.md), and `--help`/`--version` are
    /// recognised ahead of every other check, as glibc's option loop does.
    #[test]
    fn version_is_the_house_banner() {
        assert!(version_text().starts_with("mknod (gvnix, GNU coreutils compatible) 9.4\n"));
        let a = parse(
            &matches_for(&["-m", "bogus", "--help"]),
            &ctx_for(&["-m", "bogus", "--help"]),
        )
        .expect("help outranks the mode");
        assert_eq!(a.display, Some(Display::Help));
        let a = parse(
            &matches_for(&["-Z", "--version"]),
            &ctx_for(&["-Z", "--version"]),
        )
        .expect("version outranks the refused flag");
        assert_eq!(a.display, Some(Display::Version));
    }

    /// Review round 2: when both `--help` and `--version` are given, GNU prints the one
    /// the command line gives first (`mknod --version --help` prints the version), as
    /// `applets/link` does. Abbreviations count (as clap's `infer_long_args` above).
    #[test]
    fn the_first_of_help_and_version_wins() {
        let d = |args: &[&str]| {
            parse(&matches_for(args), &ctx_for(args))
                .expect("parse")
                .display
        };
        assert_eq!(d(&["--version", "--help"]), Some(Display::Version));
        assert_eq!(d(&["--help", "--version"]), Some(Display::Help));
        assert_eq!(d(&["--vers", "--help"]), Some(Display::Version));
        assert_eq!(d(&["--hel", "--version"]), Some(Display::Help));
        // an operand first changes nothing: the loop reads options wherever they are
        assert_eq!(
            d(&["f", "--version", "--help"]),
            Some(Display::Version),
            "GNU's optstring has no leading `+`"
        );
        // after `--` nothing is an option: the flags were never set, so the words are
        // operands and refused as such, not printed as help
        let e = parse(
            &matches_for(&["--", "--version", "--help"]),
            &ctx_for(&["--", "--version", "--help"]),
        )
        .expect_err("operands, not options");
        assert_eq!(
            e.message,
            "missing operand after ‘--help’\nSpecial files require major and minor device numbers."
        );
        // no order to read (empty ParseCtx.args): the flags say one was given and
        // `--help` wins the tie
        let a = parse(&matches_for(&["--version", "--help"]), &ctx_for(&[])).expect("parse");
        assert_eq!(a.display, Some(Display::Help));
    }

    /// Review round 2: `--help` starts with the same Usage line GNU prints (the help
    /// template puts the usage lines first, the description after, as applets/ln).
    #[test]
    fn help_starts_with_the_usage_line() {
        let h = help_text();
        assert!(
            h.starts_with("Usage: mknod [OPTION]... NAME TYPE [MAJOR MINOR]\n"),
            "help must start with GNU's Usage line:\n{h}"
        );
    }
}
