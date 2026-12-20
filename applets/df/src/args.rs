//! `command()` and `parse()`: GNU's option table and its option *loop* (`df.c:255-273`,
//! `df.c:1613-1728`).
//!
//! `command()` starts from upstream's `uu_app()` (`df.rs:410-540`) with the option set
//! corrected to GNU's (UPSTREAM.md, "Upstream bugs found"). The values are not read from
//! clap: like `head` and `cut`, `parse()` replays `ctx.args` through the option table
//! (`gvnix_applet_api::getopt::OptTable`), because four of GNU's behaviours depend on the
//! order the options were written in, which clap does not keep:
//!
//! * `df.c:1634-1641`, `df.c:1661-1676`, `df.c:1697-1712`: `-i`, `-P`, `-T` and
//!   `--output` refuse each other, and whichever of the two names the message blames is the
//!   one that came second (`df --output=source -T -i` is
//!   names the message blames is the one that came second (`df --output=source -T -i` is
//!   `options -T and --output are mutually exclusive`, the other order blames `-i`);
//! * `df.c:1713-1715`: `--output` without a field list adds all fields *unless a field list
//!   was already given*, so `--output --output=source` prints one column;
//! * `df.c:1626-1633`, `df.c:1642-1660`: `-B`, `-h`, `-H`, `-k` and `-m` all set
//!   `human_output_opts` and
//!   `output_block_size`, so the last one wins (`-h -B 1K` is not `-B 1K -h`);
//! * `df.c:1499-1507`, `df.c:1512-1520`: `-t` and `-x` prepend, which is the order GNU reports a
//!   both-selected-and-excluded type in (`df -t a -x a -t b -x b` names `b` first).
//!
//! Since the values are not read from clap but replayed from `ctx.args`, `command()` only
//! has to *accept* the command line — which means every valued option must be declared the
//! way glibc reads it: a valued short or long option takes the next argument as its value
//! whatever that argument starts with (`df.c:1616`'s optstring `B:`, `t:`, `x:`), in clap
//! `allow_hyphen_values(true)` — as in `du`'s `valued()` helper (`applets/du/src/args.rs:157-168`).
//! Without it clap reads the next argument as an option and the core maps that back to
//! glibc's wording (`clap_message`, `registry.rs:153-160`): `df -B -1 /` said
//! `invalid option -- '1'` instead of reaching `xstrtol_fatal` with the value `-1`, and
//! `df -t -x`, `df -x -t`, `df -F -1` failed the same way. `--output` is exempt: its
//! value is only ever inline (`--output=FIELDS`, `df.c:1713-1715`), so a bare `--output`
//! followed by `-h` is two options on both sides.
//!
//! Under `options_cut` (`api-0.80`, `OPTIONS_IN_ORDER`) this parser is run on the arguments
//! before the one glibc's option check failed on, and an error it returns there is what the
//! user sees: `df.c` checks option *values* inside its option loop (`df.c:1628-1631` for
//! `-B`, `df.c:1713-1715` and `df.c:456-466` for `--output`, `df.c:1634-1641` and
//! `df.c:1661-1676` for the mutually exclusive pairs), so `df -B x -Q` says `invalid -B
//! argument 'x'` and never reaches `-Q` (measured with `cargo xtask gnu-run df -- -B x -Q`).
//! What the reference checks after its loop — `df.c:1730-1747` and `df.c:1749-1770` —
//! is answered only when `options_cut` is false. NOTES.md, "In-loop and post-loop checks",
//! is the list.

use gvnix_applet_api::AppletImpl;
use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::gnu::{SIZE_SUFFIXES_DU, parse_gnu_size_with};

/// Bytes of an argument as a path, to hand to the quoting helpers.
fn path_of(b: &[u8]) -> PathBuf {
    PathBuf::from(crate::platform::os_from_bytes(b.to_vec()))
}
use gvnix_applet_api::prelude::*;

/// A displayable field of the output table (`display_field_t`, `df.c:139-155`).
///
/// The names are GNU's `--output` field names and the order of `all_args_string`
/// (`df.c:216-218`) except that the schema order is the spec card's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Source,
    Fstype,
    Itotal,
    Iused,
    Iavail,
    IusePct,
    Size,
    Used,
    Avail,
    Pct,
    File,
    Target,
}

/// The modes of `header_mode` (`df.c:130-137`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HeaderMode {
    #[default]
    Default,
    Inodes,
    Human,
    Posix,
    Output,
}

/// `human_output_opts` and `output_block_size` (`df.c:74-77`), as the option loop leaves them.
///
/// `bytes` is `output_block_size`; with `-h`/`-H` it is 1 and the scale comes from
/// `autoscale`. `base_1024` and `want_b` are the `human_base_1024`/`human_B` bits: they do
/// not change the numbers, only how `get_header` spells the `size` column's unit
/// (`df.c:577-604`), and `-B 1KiB` and `-B 1KB` differ in them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockSize {
    pub bytes: u64,
    pub autoscale: bool,
    pub base_1024: bool,
    pub want_b: bool,
    /// `human_SI` (`human.h:72`): `-B KiB` scales by 1024 *and* asks for the unit to be
    // printed with it, so its sizes read `65536KiB` (`human.c:344-367`, used by
    // `df_readable` for every size cell). Only a specification with no digit in it, or the
    // names `human-readable`/`si`, sets it.
    pub si: bool,
}

impl BlockSize {
    /// `default_block_size()`: 512 with `POSIXLY_CORRECT`, else 1024 (`human.c:407-411`).
    fn default_posix() -> BlockSize {
        BlockSize {
            bytes: 1024,
            autoscale: false,
            base_1024: false,
            want_b: false,
            si: false,
        }
    }
}

/// The parsed arguments: what rows to show, which fields, and in which units.
#[derive(Clone, Debug)]
pub struct DfArgs {
    pub columns: Vec<Column>,
    pub header: HeaderMode,
    pub block: BlockSize,
    pub show_all: bool,
    pub show_local: bool,
    pub total: bool,
    /// `-t` types, in the order GNU walks them (`df.c:1755-1769`: the reverse of the
    /// command line, which is what `add_fs_type` prepends). Bytes, as GNU's `char *` are:
    /// they are compared with the type names of the mount table byte for byte.
    pub types: Vec<Vec<u8>>,
    pub exclude_types: Vec<Vec<u8>>,
    pub operands: Vec<OsString>,
    /// Whether the text ends up on a terminal: GNU's `isatty (STDOUT_FILENO)` test in
    /// `replace_problematic_chars` (`df.c:356-361`) decides whether only control characters
    /// or also invalid multibyte sequences are shown as `?`.
    pub tty: bool,
    /// A complaint option parsing found after the loop, which GNU prints with `error (0, 0,
    /// …)` and then exits 1 without reading any mount table (`df.c:1749-1770`). Never
    /// filled under a cut: the reference reaches it only after getopt read every option,
    /// and `parse` returns first. `run`
    /// reports it; it is not a usage error (no "Try … --help" line).
    pub refuse: Vec<String>,
}

pub fn command() -> clap::Command {
    // start: upstream `uu_app()` (vendor/uutils-coreutils/src/uu/df/src/df.rs:410-540)
    clap::Command::new("df")
        .version(<crate::Df as AppletImpl>::META.version)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .override_usage("df [OPTION]... [FILE]...")
        .about("Report file system disk space usage.")
        // GNU's long_options order (df.c:255-273): the core lists candidates in it.
        .arg(
            Arg::new("all")
                .short('a')
                .long("all")
                .action(ArgAction::SetTrue)
                .help("include pseudo, duplicate, inaccessible file systems"),
        )
        .arg(
            Arg::new("block-size")
                .short('B')
                .long("block-size")
                .value_name("SIZE")
                .action(ArgAction::Set)
                // glibc takes the next argument as `-B`'s value whatever it starts with
                // (`B:` in df.c:1616's optstring), so `df -B -1 /` reaches `xstrtol_fatal`
                // (`df.c:1630-1631`) with the value `-1`; without this clap reads `-1` as an
                // option and the core's `clap_message` (registry.rs:153-160) turns that into
                // `df: invalid option -- '1'` + a Try line. `du` sets the same on every
                // valued option (`applets/du/src/args.rs:157-168`), which is why `du -B -1`
                // was right.
                .allow_hyphen_values(true)
                .help(
                    "scale sizes by SIZE before printing them; e.g., '-BM' prints sizes in \
                       units of 1,048,576 bytes; see SIZE format below",
                ),
        )
        .arg(
            Arg::new("inodes")
                .short('i')
                .long("inodes")
                .action(ArgAction::SetTrue)
                .help("list inode information instead of block usage"),
        )
        .arg(
            Arg::new("human-readable")
                .short('h')
                .long("human-readable")
                .action(ArgAction::SetTrue)
                .help("print sizes in powers of 1024 (e.g., 1023M)"),
        )
        .arg(
            Arg::new("si")
                .short('H')
                .long("si")
                .action(ArgAction::SetTrue)
                .help("print sizes in powers of 1000 (e.g., 1.1G)"),
        )
        .arg(
            Arg::new("local")
                .short('l')
                .long("local")
                .action(ArgAction::SetTrue)
                .help("limit listing to local file systems"),
        )
        .arg(
            // gvnix: `--sync` is out of scope for the pilot (spec card §3): listed here so
            // `--help` shows it, refused in `parse`.
            Arg::new("sync")
                .long("sync")
                .action(ArgAction::SetTrue)
                .help("invoke sync before getting usage info"),
        )
        .arg(
            // gvnix: out of scope (spec card §3); accepted by GNU and a no-op there.
            Arg::new("no-sync")
                .long("no-sync")
                .action(ArgAction::SetTrue)
                .help("do not invoke sync before getting usage info (default)"),
        )
        .arg(
            // upstream's --output shape (df.rs:470-481): `=FIELDS`, the list split on
            // commas, and no argument means the default field list.
            Arg::new("output")
                .long("output")
                .value_name("FIELD_LIST")
                .action(ArgAction::Append)
                .num_args(0..=1)
                .require_equals(true)
                .help(
                    "use the output format defined by FIELD_LIST, or print all fields if \
                       FIELD_LIST is omitted",
                ),
        )
        .arg(
            Arg::new("portability")
                .short('P')
                .long("portability")
                .action(ArgAction::SetTrue)
                .help("use the POSIX output format"),
        )
        .arg(
            Arg::new("print-type")
                .short('T')
                .long("print-type")
                .action(ArgAction::SetTrue)
                .help("print file system type"),
        )
        .arg(
            Arg::new("total")
                .long("total")
                .action(ArgAction::SetTrue)
                .help(
                    "elide all entries insignificant to available space, and produce a \
                       grand total",
                ),
        )
        .arg(
            // `df -t -x` selects the type `-x` (`df.c:1684-1688` → `add_fs_type`,
            // `df.c:1499-1507`) and goes on to `no file systems processed`; see the note
            // on `-B` for why clap has to be told this.
            Arg::new("type")
                .short('t')
                .long("type")
                .value_name("TYPE")
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(String))
                .help("limit listing to file systems of type TYPE"),
        )
        .arg(
            // `df -x -t` excludes the type `-t` (`df.c:1693-1695` → `add_excluded_fs_type`,
            // `df.c:1512-1520`) and prints its table.
            Arg::new("exclude-type")
                .short('x')
                .long("exclude-type")
                .value_name("TYPE")
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(String))
                .help("limit listing to file systems not of type TYPE"),
        )
        // GNU's optstring also has k, m, v and F (`df.c:1616`); they have no long name.
        .arg(
            Arg::new("kilo")
                .short('k')
                .action(ArgAction::SetTrue)
                .help("like --block-size=1K"),
        )
        .arg(
            // gvnix: `-m` is not in the spec card's §2; GNU accepts it (df.c:1657-1660), so
            // we do too (NOTES.md).
            Arg::new("megabytes")
                .short('m')
                .action(ArgAction::SetTrue)
                .help("like --block-size=1M (obsolete)"),
        )
        .arg(
            // gvnix: `-v` is accepted and ignored by GNU "for SysV compatibility"
            // (df.c:1690-1692); not in the card's §2 (NOTES.md).
            Arg::new("version-sysv")
                .short('v')
                .action(ArgAction::SetTrue)
                .help("(ignored)"),
        )
        .arg(
            // gvnix: `-F` is GNU's Solaris-compatible synonym for `-t` (df.c:1684-1688).
            Arg::new("type-solaris")
                .short('F')
                .value_name("TYPE")
                .action(ArgAction::Append)
                // `-F` is a synonym of `-t` (df.c:1684-1688), so its value follows the same rule.
                .allow_hyphen_values(true)
                .value_parser(value_parser!(String))
                .help("like --type=TYPE (obsolete)"),
        )
        // GNU's --help and --version have no short option (df.c:271-272,
        // GETOPT_HELP_OPTION_DECL/GETOPT_VERSION_OPTION_DECL).
        .arg(
            Arg::new("help")
                .long("help")
                .action(ArgAction::Help)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new("version")
                .long("version")
                .action(ArgAction::Version)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new("operands")
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// One event of GNU's option loop, in the order it was given (`getopt_long` returns these
/// one at a time; `df.c:1621-1727` switches on them).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ev {
    /// A flag option. `written_long` selects the spelling GNU uses in its `-B` diagnostics.
    Flag(&'static str),
    /// A value-taking option; the value is `None` only for one whose argument is optional
    /// and was not given (`--output`, whose bare form means "all fields").
    Val(&'static str, Option<Vec<u8>>, bool),
    /// An operand.
    Operand(OsString),
    /// `--`, or a `--help`/`--version` (the core runs those itself).
    Stop,
}

/// GNU's optstring `"aB:iF:hHklmPTt:vx:"` (`df.c:1616`) with the long names of
/// `df.c:255-273`: `name` is the canonical id, `takes` whether the option has an argument.
const OPTIONS: &[(&str, &[char], &str, bool)] = &[
    ("all", &['a'], "all", false),
    ("block-size", &['B'], "block-size", true),
    ("inodes", &['i'], "inodes", false),
    ("human-readable", &['h'], "human-readable", false),
    ("si", &['H'], "si", false),
    ("local", &['l'], "local", false),
    ("output", &[], "output", false),
    ("portability", &['P'], "portability", false),
    ("print-type", &['T'], "print-type", false),
    ("sync", &[], "sync", false),
    ("no-sync", &[], "no-sync", false),
    ("total", &[], "total", false),
    ("type", &['t', 'F'], "type", true),
    ("exclude-type", &['x'], "exclude-type", true),
    ("kilo", &['k'], "", false),
    ("megabytes", &['m'], "", false),
    ("version-sysv", &['v'], "", false),
    ("help", &[], "help", false),
    ("version", &[], "version", false),
];

fn option(id: &str) -> &'static (&'static str, &'static [char], &'static str, bool) {
    OPTIONS.iter().find(|o| o.0 == id).unwrap_or(&OPTIONS[0])
}

/// Replays `args` the way `getopt_long` walks them, for the option table `t`.
///
/// Only the *order* and the values are needed: an unknown, ambiguous or valueless option is
/// the core's to report before `parse` runs (04 §2), so this never invents a diagnostic.
fn events(args: &[OsString], t: &OptTable) -> Vec<Ev> {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(w) = it.next() {
        // GNU's option loop works on bytes: the *names* are matched as text, the values
        // stay bytes (`-t`, `-x`, `-B` and `--output=` all take bytes).
        let raw = w.as_encoded_bytes();
        if raw == b"--" {
            out.push(Ev::Stop);
            for w in it {
                out.push(Ev::Operand(w.clone()));
            }
            break;
        }
        if let Some(name) = raw.strip_prefix(b"--".as_slice()) {
            let (name, val) = match name.iter().position(|b| *b == b'=') {
                Some(k) => (
                    String::from_utf8_lossy(&name[..k]).into_owned(),
                    Some(name[k + 1..].to_vec()),
                ),
                None => (String::from_utf8_lossy(name).into_owned(), None),
            }; // lint: allow(lossy) long option names are ASCII; their values stay bytes
            match t.lookup_long(&name) {
                LongMatch::Found(full, kind) => {
                    let id = option(&full).0;
                    if matches!(id, "help" | "version") {
                        out.push(Ev::Stop);
                        break;
                    }
                    match kind {
                        ValueKind::Required => {
                            let v = val
                                .or_else(|| it.next().map(|v| v.as_encoded_bytes().to_vec()))
                                .unwrap_or_default();
                            out.push(Ev::Val(id, Some(v), true));
                        }
                        ValueKind::Optional => out.push(Ev::Val(id, val, true)),
                        ValueKind::None => out.push(Ev::Flag(id)),
                    }
                }
                // ambiguous or unknown: the core reports those, before `parse` runs
                _ => break,
            }
            continue;
        }
        if raw.len() > 1 && raw[0] == b'-' {
            let cluster = &raw[1..];
            let mut i = 0;
            while i < cluster.len() {
                let c = cluster[i];
                let id = match OPTIONS
                    .iter()
                    .find(|o| o.1.iter().any(|s| *s as u32 == c as u32))
                    .map(|o| o.0)
                {
                    Some(id) => id,
                    None => break,
                };
                i += 1;
                if matches!(id, "help" | "version") {
                    out.push(Ev::Stop);
                    break;
                }
                if option(id).3 {
                    // glibc: the value is the rest of this cluster, or the next word.
                    let rest = &cluster[i..];
                    let v = if !rest.is_empty() {
                        rest.to_vec()
                    } else {
                        it.next()
                            .map(|v| v.as_encoded_bytes().to_vec())
                            .unwrap_or_default()
                    };
                    out.push(Ev::Val(id, Some(v), false));
                    break;
                }
                out.push(Ev::Flag(id));
            }
            continue;
        }
        out.push(Ev::Operand(w.clone()));
    }
    out
}

/// What `xstrtoumax` left in `*val`, and why it refused the rest (lib/xstrtol.c:77-247).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SizeErr {
    Invalid,
    InvalidSuffix,
    TooLarge,
}

/// `human_options (spec, &opts, &block_size)` for df's `-B`, `DF_BLOCK_SIZE`, `BLOCK_SIZE`
/// and `BLOCKSIZE` (lib/human.c:413-473).
///
/// The number is read as glibc's `strtoumax (s, &ptr, 0)` reads it, so `0x10`, `0b10100`
/// and a leading `0` (octal) are all valid; the suffix rules are the core's
/// `parse_gnu_size_with (…, SIZE_SUFFIXES_DU)`, which is gnulib's for these tools. Both
/// parts keep the partial value xstrtol leaves in `*val`, which `human_options` then turns
/// into `LONGINT_INVALID` when it is 0.
fn size_spec(spec: &str, prev: u64) -> (u64, Option<SizeErr>) {
    let t = spec.trim_start_matches(char::is_whitespace);
    let t = t.strip_prefix('+').unwrap_or(t);
    if t.starts_with('-') {
        // strtoumax of a negative into an unsigned: gnulib refuses it outright.
        return (0, Some(SizeErr::Invalid));
    }
    // `strtoumax (s, &ptr, 0, …)`: `0x` hex, `0b` binary (glibc's extension), a leading
    // `0` octal. A prefix with no digit after it is not a prefix: the `0` alone is the
    // number and what follows it is the suffix, as it is for `08` and `0b8`.
    if let Some(rest) = t.strip_prefix('0') {
        let hex = rest.starts_with('x') && rest[1..].starts_with(|c: char| c.is_ascii_hexdigit());
        let bin = rest.starts_with('b') && rest[1..].starts_with(['0', '1']);
        let (radix, digits) = if hex {
            (16, &rest[1..])
        } else if bin {
            (2, &rest[1..])
        } else if rest.starts_with(|c: char| ('0'..='7').contains(&c)) {
            (8, rest)
        } else {
            (8, "")
        };
        let run: String = digits.chars().take_while(|c| c.is_digit(radix)).collect();
        let after = &digits[run.len()..];
        if run.is_empty() {
            return if after.is_empty() {
                (0, None)
            } else {
                suffix_of("0", after)
            };
        }
        match u64::from_str_radix(&run, radix) {
            Err(_) => return (u64::MAX, Some(SizeErr::TooLarge)),
            Ok(v) if after.is_empty() => return (v, None),
            Ok(v) => return suffix_of(&v.to_string(), after),
        }
    }
    match parse_gnu_size_with(spec, SIZE_SUFFIXES_DU) {
        Ok(v) => (v, None),
        Err(e) => {
            // xstrtol still stores the number it read; `human_options` acts on that.
            let digits: String = spec
                .trim_start_matches(char::is_whitespace)
                .chars()
                .skip_while(|c| *c == '+')
                .take_while(char::is_ascii_digit)
                .collect();
            let v = digits.parse().unwrap_or(prev);
            (
                v,
                Some(match e {
                    GnuParseError::Overflow => SizeErr::TooLarge,
                    GnuParseError::InvalidSuffix => SizeErr::InvalidSuffix,
                    _ => SizeErr::Invalid,
                }),
            )
        }
    }
}

/// The value of `<digits><suffix>` under the core's suffix rules. A digit there is not a
/// suffix: `xstrtoumax` stops at it and reports `LONGINT_INVALID_SUFFIX_CHAR`
/// (lib/xstrtol.c:135-139).
fn suffix_of(digits: &str, suffix: &str) -> (u64, Option<SizeErr>) {
    if suffix.starts_with(|c: char| c.is_ascii_digit()) {
        return (
            digits.parse().unwrap_or(u64::MAX),
            Some(SizeErr::InvalidSuffix),
        );
    }
    match parse_gnu_size_with(&format!("{digits}{suffix}"), SIZE_SUFFIXES_DU) {
        Ok(v) => (v, None),
        Err(_) => (
            digits.parse().unwrap_or(u64::MAX),
            Some(SizeErr::InvalidSuffix),
        ),
    }
}

/// `humblock` (`human.c:413-461`) plus `human_options` (`human.c:463-473`): the unit a size
/// specification sets, and why it refused. A specification that yields 0 is replaced by the
/// default block size, and reported as `LONGINT_INVALID` (which is how `df -B 0` says
/// `invalid -B argument '0'`, and why `DF_BLOCK_SIZE=0` quietly means 1024).
fn unit_from_spec(
    spec: Option<&str>,
    posixly_correct: bool,
    prev: u64,
) -> (BlockSize, Option<SizeErr>) {
    let Some(spec) = spec else {
        // not text at all: `xstrtoumax` reads no number and no valid suffix, and leaves the
        // value it was given — `output_block_size`, which is 0 until a unit option sets it.
        return (
            BlockSize {
                bytes: prev,
                autoscale: false,
                base_1024: false,
                want_b: false,
                si: false,
            },
            Some(SizeErr::Invalid),
        );
    };
    // The obsolescent `--block-size=human-readable`/`=si` names (`human.c:400-405`,
    // `human.c:431-435`).
    match spec {
        "human-readable" => {
            return (
                BlockSize {
                    bytes: 1,
                    autoscale: true,
                    base_1024: true,
                    want_b: false,
                    si: true,
                },
                None,
            );
        }
        "si" => {
            return (
                BlockSize {
                    bytes: 1,
                    autoscale: true,
                    base_1024: false,
                    want_b: false,
                    si: true,
                },
                None,
            );
        }
        _ => {}
    }
    let spec = spec.strip_prefix('\'').unwrap_or(spec); // `'` asks for digit grouping
    let (v, err) = size_spec(spec, prev);
    let mut b = BlockSize {
        bytes: v,
        autoscale: false,
        base_1024: false,
        want_b: false,
        si: false,
    };
    // `human.c:446-455`: the `human_SI`/`human_B`/`human_base_1024` bits are set only for a
    // specification with no digit in it at all (`-B KiB`, `-B K`), never for `-B 1KB`.
    if !spec.chars().any(|ch| ch.is_ascii_digit()) {
        let t = spec.as_bytes();
        let last = t.last().copied().unwrap_or(b'\0');
        b.si = true; // `human.c:439`
        b.want_b = last == b'B';
        b.base_1024 = last != b'B' || t.get(t.len().saturating_sub(2)) == Some(&b'i');
    }
    if v == 0 {
        let mut d = BlockSize::default_posix();
        d.bytes = u64::from(!posixly_correct) * 1024 + u64::from(posixly_correct) * 512;
        return (d, Some(err.unwrap_or(SizeErr::Invalid)));
    }
    (b, err)
}

/// `default_block_size()` (`human.c:407-411`) and the environment rules of `df.c:1730-1740`:
/// `DF_BLOCK_SIZE`, then `BLOCK_SIZE`, then `BLOCKSIZE`, then 512 with `POSIXLY_CORRECT`.
/// The status `human_options` returns is dropped there, so a bad value leaves the default.
fn default_unit(env: &std::collections::BTreeMap<OsString, OsString>) -> BlockSize {
    let posixly = env.contains_key(OsStr::new("POSIXLY_CORRECT"));
    for k in ["DF_BLOCK_SIZE", "BLOCK_SIZE", "BLOCKSIZE"] {
        if let Some(v) = env.get(OsStr::new(k)) {
            // humblock only falls through to the next variable when the previous one is
            // unset, never when its value is bad or empty (`human.c:419-422`).
            let spec = String::from_utf8(v.as_encoded_bytes().to_vec()).ok(); // lint: allow(lossy) a size specification that is not text is not a size
            let (b, _) = unit_from_spec(spec.as_deref(), posixly, 0);
            return b;
        }
    }
    let mut d = BlockSize::default_posix();
    d.bytes = if posixly { 512 } else { 1024 };
    d
}

/// The field list of `--output=…`, in GNU's order of processing (`df.c:431-497`): an unknown
/// field (`df.c:456-457`) and a field used twice (`df.c:460-466`) end the run there,
/// through `usage (EXIT_FAILURE)` (`df.c:1522-1582`; `exit (status)` at `df.c:1581`).
fn decode_output_arg(list: &[u8], cols: &mut Vec<Column>) -> Result<(), UsageError> {
    for name in list.split(|b| *b == b',') {
        let c = match name {
            b"source" => Column::Source,
            b"fstype" => Column::Fstype,
            b"itotal" => Column::Itotal,
            b"iused" => Column::Iused,
            b"iavail" => Column::Iavail,
            b"ipcent" => Column::IusePct,
            b"size" => Column::Size,
            b"used" => Column::Used,
            b"avail" => Column::Avail,
            b"pcent" => Column::Pct,
            b"file" => Column::File,
            b"target" => Column::Target,
            _ => {
                return Err(UsageError::new(format!(
                    "option --output: field {} unknown",
                    quote_name(path_of(name).as_os_str(), QuoteStyle::Locale)
                )));
            }
        };
        if cols.contains(&c) {
            return Err(UsageError::new(format!(
                "option --output: field {} used more than once",
                quote_name(OsStr::new(column_name(c)), QuoteStyle::Locale)
            )));
        }
        cols.push(c);
    }
    Ok(())
}

/// The `arg` name of a field, for GNU's "used more than once" message (`field_data[][].arg`,
/// `df.c:178-214`).
pub fn column_name(c: Column) -> &'static str {
    match c {
        Column::Source => "source",
        Column::Fstype => "fstype",
        Column::Itotal => "itotal",
        Column::Iused => "iused",
        Column::Iavail => "iavail",
        Column::IusePct => "ipcent",
        Column::Size => "size",
        Column::Used => "used",
        Column::Avail => "avail",
        Column::Pct => "pcent",
        Column::File => "file",
        Column::Target => "target",
    }
}

/// The columns `--output` would print with no field list: `all_args_string` (`df.c:216-218`).
pub const ALL_COLUMNS: &[Column] = &[
    Column::Source,
    Column::Fstype,
    Column::Itotal,
    Column::Iused,
    Column::Iavail,
    Column::IusePct,
    Column::Size,
    Column::Used,
    Column::Avail,
    Column::Pct,
    Column::File,
    Column::Target,
];

/// `get_field_list` (`df.c:503-566`): which columns the mode prints.
fn field_list(mode: HeaderMode, print_type: bool, out: &[Column]) -> Vec<Column> {
    let mut v = vec![Column::Source];
    if mode == HeaderMode::Output {
        return if out.is_empty() {
            ALL_COLUMNS.to_vec()
        } else {
            out.to_vec()
        };
    }
    if print_type {
        v.push(Column::Fstype);
    }
    v.extend(match mode {
        HeaderMode::Inodes => [
            Column::Itotal,
            Column::Iused,
            Column::Iavail,
            Column::IusePct,
        ],
        _ => [Column::Size, Column::Used, Column::Avail, Column::Pct],
    });
    v.push(Column::Target);
    v
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<DfArgs, UsageError> {
    // The values come from the replay, not from clap: GNU's behaviour depends on the order
    // the options were written in (see the module note).
    let _ = m;
    let t = OptTable::new(&command());
    let posixly = c.env.contains_key(OsStr::new("POSIXLY_CORRECT"));
    // api-0.80 (`OPTIONS_IN_ORDER`, 04 §2): with a cut, `c.args` stops before the option
    // the core's option check failed on. Every check below that one is inside
    // `df.c:1613-1728`, so it is answered for the cut arguments as well; what the
    // reference does after its loop (`df.c:1729-1770`) is not: `parse` returns at the
    // cut, and the value it hands back is dropped (`registry.rs:229-233`).
    let cut = c.options_cut;

    let mut a = DfArgs {
        columns: Vec::new(),
        header: HeaderMode::Default,
        // `human_output_opts = -1` (`df.c:1601`): no unit option seen yet.
        block: BlockSize {
            bytes: 0,
            autoscale: false,
            base_1024: false,
            want_b: false,
            si: false,
        },
        show_all: false,
        show_local: false,
        total: false,
        types: Vec::new(),
        exclude_types: Vec::new(),
        operands: Vec::new(),
        tty: c.stdout_tty,
        refuse: Vec::new(),
    };
    let mut unit_given = false;
    let mut posix_format = false;
    let mut print_type = false;
    let mut out_cols: Vec<Column> = Vec::new();

    for ev in events(&c.args, &t) {
        match ev {
            Ev::Stop => {}
            Ev::Operand(w) => a.operands.push(w),
            Ev::Flag(id) => match id {
                "all" => a.show_all = true,
                "inodes" => {
                    if a.header == HeaderMode::Output {
                        return Err(mutual("-i", "--output"));
                    }
                    a.header = HeaderMode::Inodes;
                }
                "human-readable" => {
                    // df.c:1642-1645 (`-H` at 1646-1649)
                    a.block = BlockSize {
                        bytes: 1,
                        autoscale: true,
                        base_1024: true,
                        want_b: false,
                        si: true,
                    };
                    unit_given = true;
                }
                "si" => {
                    a.block = BlockSize {
                        bytes: 1,
                        autoscale: true,
                        base_1024: false,
                        want_b: false,
                        si: true,
                    };
                    unit_given = true;
                }
                "kilo" => {
                    a.block = BlockSize {
                        bytes: 1024,
                        autoscale: false,
                        base_1024: false,
                        want_b: false,
                        si: false,
                    };
                    unit_given = true;
                }
                "megabytes" => {
                    a.block = BlockSize {
                        bytes: 1024 * 1024,
                        autoscale: false,
                        base_1024: false,
                        want_b: false,
                        si: false,
                    };
                    unit_given = true;
                }
                "local" => a.show_local = true,
                "portability" => {
                    // df.c:1669-1676; `--output`'s own half is `if (posix_format &&
                    // header_mode == DEFAULT_MODE)` at df.c:1703-1707, so the name the
                    // message carries is the option that came second.
                    if a.header == HeaderMode::Output {
                        return Err(mutual("-P", "--output"));
                    }
                    posix_format = true;
                }
                "print-type" => {
                    if a.header == HeaderMode::Output {
                        return Err(mutual("-T", "--output"));
                    }
                    print_type = true;
                }
                "total" => a.total = true,
                "version-sysv" => {} // df.c:1690-1692: accepted and ignored
                "sync" | "no-sync" => {
                    // spec card §3: listed in --help, refused here. The reference
                    // accepts both at `df.c:1677-1682`, so under a cut it reports no
                    // error at this point: the getopt error the core stopped at is what
                    // GNU prints (`cargo xtask gnu-run df -- --sync -Q`), and it wins.
                    if !cut {
                        return Err(UsageError::unsupported(if id == "sync" {
                            "--sync"
                        } else {
                            "--no-sync"
                        }));
                    }
                }
                _ => {}
            },
            Ev::Val(id, val, long) => match id {
                "block-size" => {
                    // df.c:1626-1633: `human_options` then `xstrtol_fatal`, which ends
                    // the run inside the loop with the option named as written and no
                    // "Try" line (`lib/xstrtol-error.c:86` reports, `:96-97` exits). In
                    // a loop, so a cut reports it too: `df -B x -Q` never reaches `-Q`.
                    let v = val.unwrap_or_default();
                    // A size specification is digits and suffix letters; a byte sequence
                    // that is not text is not one, and `xstrtoumax` refuses it where the
                    // first byte is neither a digit nor a suffix letter.
                    let spec = String::from_utf8(v.clone()).ok();
                    let (b, err) = unit_from_spec(spec.as_deref(), posixly, a.block.bytes);
                    if let Some(e) = err {
                        // `xstrtol_fatal` (`df.c:1630-1631`, `lib/xstrtol-error.c:91-98`):
                        // the name as written, no "Try" line, status 1.
                        let name = if long {
                            "--block-size".to_string()
                        } else {
                            "-B".to_string()
                        };
                        // `lib/xstrtol-error.c:62-86`: the message by errno class, the
                        // option as written (`-c` at 76-82, `long_options[opt_idx].name`
                        // at 84), the value between plain single quotes — not through
                        // quotearg, which is why this is `'…'` where the other messages
                        // are ‘…’.
                        let shown = String::from_utf8_lossy(&v).into_owned(); // lint: allow(lossy) an error message shows the argument as typed
                        let msg = match e {
                            SizeErr::Invalid => format!("invalid {name} argument '{shown}'"),
                            SizeErr::InvalidSuffix => {
                                format!("invalid suffix in {name} argument '{shown}'")
                            }
                            SizeErr::TooLarge => {
                                format!("{name} argument '{shown}' too large")
                            }
                        };
                        return Err(UsageError::fatal(msg, 1));
                    }
                    a.block = b;
                    unit_given = true;
                }
                "output" => {
                    // df.c:1697-1715: the three conflict checks, then `decode_output_arg
                    // (optarg)` at 1714-1715. All inside the loop: reported under a cut
                    // as well.
                    if a.header == HeaderMode::Inodes {
                        return Err(mutual("-i", "--output"));
                    }
                    if posix_format && a.header == HeaderMode::Default {
                        return Err(mutual("-P", "--output"));
                    }
                    if print_type {
                        return Err(mutual("-T", "--output"));
                    }
                    a.header = HeaderMode::Output;
                    // `df.c:1667-1672`: only a written field list is decoded; a bare
                    // `--output` leaves none, and `get_field_list` then adds all of them.
                    if let Some(list) = val {
                        decode_output_arg(&list, &mut out_cols)?;
                    }
                }
                // `-t`/`-x`/`-F` prepend their type: `df.c:1684-1688` and `df.c:1693-1695`
                // call `add_fs_type`/`add_excluded_fs_type` (`df.c:1499-1507`,
                // `df.c:1512-1520`), which push at the head of the list.
                "type" => a.types.push(val.unwrap_or_default()),
                "exclude-type" => a.exclude_types.push(val.unwrap_or_default()),
                _ => {}
            },
        }
    }

    // NOTES.md, "In-loop and post-loop checks": everything above answers `df.c:1613-1728`,
    // its option loop, and so is answered under a cut as well. From here the reference is
    // past that loop — the block size of the environment (`df.c:1730-1740`), the header
    // mode (`df.c:1742-1747`) and the type both selected and excluded (`df.c:1749-1770`)
    // — which it reaches only after getopt has read every option. Under a cut nothing
    // there is answered, and the value is dropped by the core (`registry.rs:229-233`),
    // which prints its own getopt error instead.
    if cut {
        return Ok(a);
    }

    if !unit_given {
        // `df.c:1730-1739`: the environment is consulted only when no unit option was
        // given, and not at all in POSIX output format — there the block size is the
        // default one, 512 with `POSIXLY_CORRECT` and 1024 without.
        a.block = if posix_format {
            let mut d = BlockSize::default_posix();
            d.bytes = if posixly { 512 } else { 1024 };
            d
        } else {
            default_unit(&c.env)
        };
    }
    // df.c:1737-1742
    if !matches!(a.header, HeaderMode::Inodes | HeaderMode::Output) {
        if a.block.autoscale {
            a.header = HeaderMode::Human;
        } else if posix_format {
            a.header = HeaderMode::Posix;
        }
    }
    a.columns = field_list(a.header, print_type, &out_cols);

    // df.c:1749-1770: a type both selected and excluded is reported for each selected
    // type, in the order `add_fs_type` prepended them (the reverse of the command line),
    // and then `df` returns 1 without reading any mount table (`df.c:1768-1769`).
    let excl = &a.exclude_types;
    for t in a.types.iter().rev() {
        if excl.iter().any(|x| x == t) {
            a.refuse.push(format!(
                "file system type {} both selected and excluded",
                quote_name(path_of(t).as_os_str(), QuoteStyle::Locale)
            ));
        }
    }
    a.types.reverse();
    a.exclude_types.reverse();
    Ok(a)
}

/// `df.c:1611` (`msg_mut_excl`): the "options X and Y are mutually exclusive" message.
fn mutual(a: &str, b: &str) -> UsageError {
    UsageError::new(format!("options {a} and {b} are mutually exclusive"))
}

/// A parsed `DfArgs` for a command line, through the same three steps the core takes
/// (`OptTable::validate`, clap, `parse`). Shared by this module's tests and by the unit
/// tests of the modules that read arguments.
#[cfg(test)]
pub(crate) fn parsed(argv: &[&str], env: &[(&str, &str)]) -> Result<DfArgs, String> {
    let c = command();
    let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
    OptTable::new(&c).validate(&raw)?;
    match c.try_get_matches_from(std::iter::once("df").chain(argv.iter().copied())) {
        Ok(m) => {
            let ctx = ParseCtx {
                prog: "df".into(),
                args: raw,
                env: env
                    .iter()
                    .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                    .collect(),
                ..Default::default()
            };
            parse(&m, &ctx).map_err(|e| e.message)
        }
        Err(e) => Err(e.to_string()),
    }
}

/// What the core does for an applet with `OPTIONS_IN_ORDER` (`api-0.80`): `OptTable::check_at`
/// runs first; when it fails at argument *k*, `parse()` is called on the arguments before
/// *k* with `options_cut` set (`crates/gvnix-applet-api/src/registry.rs:217-234`), and an
/// error it returns there is what the user sees. `Err("")` stands for the core's own
/// getopt message, which this helper does not render.
#[cfg(test)]
pub(crate) fn core_parsed(argv: &[&str]) -> Result<DfArgs, String> {
    let c = command();
    let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
    let (args, cut) = match OptTable::new(&c).check_at(&raw) {
        Ok(_) => (raw, false),
        Err((at, _)) => (raw[..at].to_vec(), true),
    };
    let with_name = {
        let mut v = vec![OsString::from("df")];
        v.extend(args.iter().cloned());
        v
    };
    match c.try_get_matches_from(&with_name) {
        Ok(m) => {
            let ctx = ParseCtx {
                prog: "df".into(),
                args,
                options_cut: cut,
                ..Default::default()
            };
            parse(&m, &ctx).map_err(|e| e.message)
        }
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(argv: &[&str], env: &[(&str, &str)]) -> Result<DfArgs, String> {
        parsed(argv, env)
    }

    fn a(argv: &[&str]) -> DfArgs {
        run(argv, &[]).expect("parses")
    }

    fn err(argv: &[&str]) -> String {
        run(argv, &[]).expect_err("refused")
    }

    /// The default table: the six fields of `default_args_string` (`df.c:216-218`).
    const DEF: [Column; 6] = [
        Column::Source,
        Column::Size,
        Column::Used,
        Column::Avail,
        Column::Pct,
        Column::Target,
    ];

    #[test]
    fn defaults_list_local_real_mounts_in_1k_blocks() {
        let x = a(&[]);
        assert_eq!(&x.columns, &DEF[..]);
        assert_eq!(x.header, HeaderMode::Default);
        assert_eq!(
            x.block,
            BlockSize {
                bytes: 1024,
                autoscale: false,
                base_1024: false,
                want_b: false,
                si: false,
            }
        );
        assert!(!x.show_all && !x.show_local && !x.total && !x.tty);
        assert!(x.types.is_empty() && x.exclude_types.is_empty() && x.operands.is_empty());
        assert!(x.refuse.is_empty());
    }

    #[test]
    fn every_long_option_in_scope_parses() {
        // One of each, in the order the spec card's §3 table lists them.
        let x = a(&[
            "--all",
            "--block-size=1M",
            "--local",
            "--portability",
            "--type=ext4",
            "--exclude-type=nfs",
            "--total",
        ]);
        assert!(x.show_all && x.show_local && x.total);
        assert_eq!(x.header, HeaderMode::Posix);
        assert_eq!(x.block.bytes, 1024 * 1024);
        assert_eq!(x.types, vec![b"ext4".to_vec()]);
        assert_eq!(x.exclude_types, vec![b"nfs".to_vec()]);
        // `-i`, `-T`, `-h` and `-H` change the header or the unit, and cannot all be
        // combined, so they are exercised one at a time.
        assert_eq!(a(&["--inodes"]).header, HeaderMode::Inodes);
        assert!(a(&["--print-type"]).columns.contains(&Column::Fstype));
        assert!(a(&["--human-readable"]).block.autoscale);
        assert!(!a(&["--si"]).block.base_1024 && a(&["--si"]).block.autoscale);
    }

    #[test]
    fn combined_short_flags_and_their_values() {
        let x = a(&["-al", "--out=source,target", "-ttmpfs", "-x", "nfs", "f"]);
        assert!(x.show_all && x.show_local);
        assert_eq!(&x.columns, &[Column::Source, Column::Target]);
        assert_eq!(x.types, vec![b"tmpfs".to_vec()]);
        assert_eq!(x.exclude_types, vec![b"nfs".to_vec()]);
        assert_eq!(x.operands, vec![OsString::from("f")]);
    }

    #[test]
    fn a_value_as_a_separate_argument_and_inside_a_cluster() {
        for argv in [
            vec!["-B", "512"],
            vec!["-B512"],
            vec!["--block-size", "512"],
            vec!["--block-size=512"],
        ] {
            assert_eq!(a(&argv).block.bytes, 512, "{argv:?}");
        }
        // `-B` inside a cluster takes the rest of the cluster, as getopt does.
        assert_eq!(a(&["-kB300"]).block.bytes, 300);
        assert_eq!(
            a(&["-t", "ext4", "--type", "xfs"]).types,
            vec![b"xfs".to_vec(), b"ext4".to_vec()]
        );
    }

    #[test]
    fn a_value_that_starts_with_a_dash_is_still_the_value() {
        // glibc reads the next argument as the value of `B:`, `t:`, `x:` (`df.c:1616`) whatever
        // it starts with, so these must not become option errors. Declaring the valued options
        // with `allow_hyphen_values` is what makes `command()` accept them; `parse` already
        // replayed them this way (`events`), and `du` has had it all along (`valued()`).
        assert_eq!(a(&["-x", "-t"]).exclude_types, vec![b"-t".to_vec()]);
        assert_eq!(a(&["-t", "-x"]).types, vec![b"-x".to_vec()]);
        assert_eq!(a(&["-F", "-1"]).types, vec![b"-1".to_vec()]);
        assert_eq!(
            a(&["--exclude-type", "--local"]).exclude_types,
            vec![b"--local".to_vec()]
        );
        // `-B` reaches `xstrtol_fatal` (`df.c:1626-1633`, `lib/xstrtol-error.c:86`) with the
        // value as typed: no Try line, and the option named as written.
        assert_eq!(err(&["-B", "-1", "/"]), "invalid -B argument '-1'");
        assert_eq!(
            err(&["--block-size=-1"]),
            "invalid --block-size argument '-1'"
        );
        assert_eq!(err(&["-B", "-1"]), "invalid -B argument '-1'");
        // Inside the option loop, so under a cut it is answered first (`OPTIONS_IN_ORDER`,
        // api-0.80): `df -B -1 -Q` never reaches `-Q`.
        let e = core_parsed(&["-B", "-1", "-Q"]).expect_err("refused");
        assert_eq!(e, "invalid -B argument '-1'");
        // A bare `--output` keeps its no-value meaning, and a following option is read as an
        // option (`df.c:1713-1715`): this is `--output` plus `-h`, not `--output=-h`.
        let x = a(&["--output", "-h"]);
        assert_eq!(x.header, HeaderMode::Output);
        assert!(x.block.autoscale);
        assert!(x.columns.contains(&Column::Pct));
    }

    #[test]
    fn abbreviated_long_options_are_accepted_as_gnu_abbreviates_them() {
        assert!(a(&["--a"]).show_all);
        assert!(a(&["--tot"]).total);
        assert!(a(&["--pr"]).columns.contains(&Column::Fstype));
        assert_eq!(a(&["--blo", "7"]).block.bytes, 7);
        assert_eq!(a(&["--type", "x"]).types, vec![b"x".to_vec()]);
        assert_eq!(a(&["--exc", "y"]).exclude_types, vec![b"y".to_vec()]);
        assert_eq!(a(&["--out=source"]).columns, vec![Column::Source]);
        // An abbreviation of two options is the reference's error, listing both.
        let e = err(&["--t", "x"]);
        assert!(e.contains("--total") && e.contains("--type"), "{e}");
    }

    #[test]
    fn the_end_of_options_marker_makes_everything_an_operand() {
        let x = a(&["--", "-a", "--total", ""]);
        assert!(!x.show_all && !x.total);
        assert_eq!(
            x.operands,
            vec![
                OsString::from("-a"),
                OsString::from("--total"),
                OsString::new()
            ]
        );
    }

    #[test]
    fn the_options_gnu_accepts_and_the_card_does_not_list() {
        // `-v` is a no-op "for SysV compatibility"; `-F` is `-t`; `-m` is 1 MiB blocks.
        assert!(a(&["-v"]).columns == DEF[..]);
        assert_eq!(a(&["-F", "xfs"]).types, vec![b"xfs".to_vec()]);
        assert_eq!(a(&["-m"]).block.bytes, 1024 * 1024);
        assert_eq!(a(&["-k"]).block.bytes, 1024);
        // `-total` is not `--total`: one dash is a cluster, and `t` takes the rest of it,
        // so this is `df -t otal` — GNU's `df -total` says `no file systems processed`.
        assert_eq!(a(&["-total"]).types, vec![b"otal".to_vec()]);
    }

    #[test]
    fn out_of_scope_options_are_refused_by_name() {
        for argv in [["--sync"], ["--no-sync"]] {
            let e = err(&argv);
            assert!(e.contains("not supported by gvnix yet"), "{e}");
        }
    }

    #[test]
    fn unknown_options_are_usage_errors() {
        assert!(err(&["--bogus"]).contains("unrecognized option"));
        assert!(err(&["-Q"]).contains("invalid option"));
        assert!(err(&["-t"]).contains("requires an argument"));
    }

    #[test]
    fn the_mutually_exclusive_pairs_gnu_names() {
        // df.c:1618-1626, 1640-1647, 1663-1670: the message names the short option and
        // `--output`, whichever came first.
        for (argv, first) in [
            (vec!["--output=source", "-i"], "-i"),
            (vec!["-i", "--output=source"], "-i"),
            (vec!["--output=source", "-T"], "-T"),
            (vec!["-T", "--output=source"], "-T"),
            (vec!["--output=source", "-P"], "-P"),
        ] {
            let e = err(&argv);
            assert_eq!(
                e,
                format!("options {first} and --output are mutually exclusive"),
                "{argv:?}"
            );
        }
    }

    #[test]
    fn output_fields_are_validated_as_gnu_validates_them() {
        assert!(err(&["--output=nope"]).contains("field ‘nope’ unknown"));
        assert!(
            err(&["--output=target,source,target"]).contains("field ‘target’ used more than once")
        );
        // An empty list is every field (`--output=` with nothing after it).
        assert_eq!(a(&["--output"]).columns.len(), 12);
        // An *empty* list is not the same as no list: `decode_output_field ("")` finds no
        // field in it, and says so (measured with `cargo xtask gnu-run df -- --output=`).
        assert_eq!(
            err(&["--output="]),
            "option --output: field \u{2018}\u{2019} unknown"
        );
        // Repeating --output adds to it, in the order written.
        assert_eq!(
            a(&["--output=target", "--output=source"]).columns,
            vec![Column::Target, Column::Source]
        );
    }

    // --- api-0.80: `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt error").
    // NOTES.md, "In-loop and post-loop checks", is the list; these are the pairs the
    // goldens `df-err-order-*` record from GNU.

    #[test]
    fn an_in_loop_value_error_is_reported_before_a_later_getopt_error() {
        // `df.c` checks these inside its option loop (`df.c:1626-1633` for `-B`,
        // `df.c:1713-1715` for `--output`, `df.c:1634-1641`/`1661-1676`/`1697-1712` for
        // the mutually exclusive pairs), so glibc never reaches the option after them.
        for (argv, want) in [
            (vec!["-B", "x", "-Q"], "invalid -B argument 'x'"),
            (
                vec!["--block-size=x", "--bogus"],
                "invalid --block-size argument 'x'",
            ),
            (
                vec!["-B512", "-B", "x", "-a", "-Q"],
                "invalid -B argument 'x'",
            ),
            (
                vec!["--output=bad", "-Q"],
                "option --output: field \u{2018}bad\u{2019} unknown",
            ),
            (
                vec!["--output=target,target", "--bogus"],
                "option --output: field \u{2018}target\u{2019} used more than once",
            ),
            (
                vec!["-i", "--output=source", "-Q"],
                "options -i and --output are mutually exclusive",
            ),
            (
                vec!["-T", "--output=source", "-Q"],
                "options -T and --output are mutually exclusive",
            ),
        ] {
            let e = core_parsed(&argv).expect_err("the value, not the later option");
            assert_eq!(e, want, "{argv:?}");
        }
    }

    #[test]
    fn the_first_bad_value_in_the_command_line_wins() {
        // Both are in the loop, so the one glibc reads first is the one reported
        // (`cargo xtask gnu-run df -- --output=bad -B x`, `df -- -B x --output=bad`).
        assert_eq!(
            core_parsed(&["--output=bad", "-B", "x"]).expect_err("the field first"),
            "option --output: field \u{2018}bad\u{2019} unknown",
        );
        assert_eq!(
            core_parsed(&["-B", "x", "--output=bad"]).expect_err("the block size first"),
            "invalid -B argument 'x'",
        );
    }

    #[test]
    fn a_cut_answers_nothing_for_the_checks_gnu_makes_after_its_loop() {
        // `df.c:1749-1770` comes after the loop, so with a getopt error after it the
        // reference reports only that error: `df -t ext4 -x ext4 -Q` is glibc's
        // `invalid option -- 'Q'` (`cargo xtask gnu-run df`). Under no cut the same
        // arguments do carry the refusal to `run` (the case above and `df-err-type-both`).
        let x = core_parsed(&["-t", "ext4", "-x", "ext4", "-Q"]).expect("the cut stops here");
        assert!(x.refuse.is_empty(), "a cut answers no post-loop check");
        // The out-of-scope options are the core's to refuse, not the reference's to
        // report inside the loop (`df.c:1677-1682` accepts both), so under a cut they
        // add no error either: `df --sync -Q` is glibc's message (`df-edge-sync-
        // then-getopt`, and NOTES.md).
        // The out-of-scope options are refused by us, not reported by the reference inside
        // its loop (`df.c:1677-1682` accepts both), so a cut over `--sync` is no error
        // of ours and the core's getopt message is what the user sees
        // (`df-err-order-sync-then-getopt`, NOTES.md). Without a cut they are still
        // refused (`df-edge-sync`, `df-edge-no-sync`).
        assert!(
            core_parsed(&["--sync", "-Q"]).is_ok(),
            "`--sync` before a getopt error is no error of ours"
        );
        assert!(
            core_parsed(&["--no-sync", "--bogus"]).is_ok(),
            "the same for the negation"
        );
        for argv in [["--sync"], ["--no-sync"]] {
            assert!(
                core_parsed(&argv).is_err(),
                "{argv:?} is refused when the whole command line parses"
            );
        }
        // The environment block size (`df.c:1730-1740`) is post-loop too, but what the
        // loop already decided is kept: nothing else under a cut is re-read.
        let x = core_parsed(&["-h", "-Q"]).expect("no error");
        assert!(x.block.autoscale, "the loop's own effect is kept");
    }

    #[test]
    fn a_type_both_selected_and_excluded_is_a_run_time_refusal() {
        // Not a usage error: GNU prints it with error(0,0,…) and exits 1 without reading a
        // table (df.c:1749-1770), once per selected type, newest first.
        let x = a(&["-t", "ext4", "-x", "ext4", "-t", "ext3", "-x", "ext3"]);
        assert_eq!(
            x.refuse,
            vec![
                "file system type ‘ext3’ both selected and excluded",
                "file system type ‘ext4’ both selected and excluded",
            ]
        );
    }

    #[test]
    fn posix_format_never_reads_the_environment_block_size() {
        // df.c:1730-1739: the whole environment rule is inside `if (human_output_opts ==
        // -1)`, and `posix_format` takes the other branch. Found by upstream's
        // test_ignore_block_size_from_env_in_posix_portability_mode.
        let env = [("DF_BLOCK_SIZE", "111"), ("POSIXLY_CORRECT", "1")];
        assert_eq!(run(&["-P"], &env).unwrap().block.bytes, 512);
        assert_eq!(run(&[], &env).unwrap().block.bytes, 111);
        // …and a unit option on the command line hides the environment either way.
        assert_eq!(run(&["-k"], &env).unwrap().block.bytes, 1024);
        assert_eq!(run(&["-B", "7"], &env).unwrap().block.bytes, 7);
    }

    #[test]
    fn the_environment_chain_stops_at_the_first_variable_that_is_set() {
        // human.c:417-421: only an *unset* DF_BLOCK_SIZE falls through to BLOCK_SIZE.
        let e = run(&[], &[("DF_BLOCK_SIZE", "111"), ("BLOCK_SIZE", "222")]).unwrap();
        assert_eq!(e.block.bytes, 111);
        let e = run(&[], &[("BLOCK_SIZE", "222"), ("BLOCKSIZE", "333")]).unwrap();
        assert_eq!(e.block.bytes, 222);
        // A value that is not a size, or one that reads as 0, is replaced by the default
        // and *not* reported (human_options sets LONGINT_INVALID and df drops it).
        for bad in ["invalid", "0", "0K", "-3"] {
            let e = run(&[], &[("DF_BLOCK_SIZE", bad), ("BLOCK_SIZE", "222")]).unwrap();
            assert_eq!(e.block.bytes, 1024, "DF_BLOCK_SIZE={bad}");
            assert!(!e.block.autoscale);
        }
        // POSIXLY_CORRECT changes only the default.
        let e = run(&[], &[("POSIXLY_CORRECT", "1")]).unwrap();
        assert_eq!(e.block.bytes, 512);
    }

    #[test]
    fn the_last_unit_option_wins_and_human_modes_are_ordered() {
        assert_eq!(a(&["-h", "-H"]).block, a(&["-H"]).block);
        assert_eq!(a(&["-H", "-h"]).block, a(&["-h"]).block);
        assert_eq!(a(&["-h", "-k"]).block.bytes, 1024);
        assert!(!a(&["-h", "-k"]).block.autoscale);
        assert_eq!(a(&["-B", "3000", "-B", "1000"]).block.bytes, 1000);
        // -h/-H set the header unless -i or --output already fixed it (df.c:1742-1747).
        assert_eq!(a(&["-h"]).header, HeaderMode::Human);
        assert_eq!(a(&["-h", "-i"]).header, HeaderMode::Inodes);
        assert_eq!(a(&["-h", "--output=source"]).header, HeaderMode::Output);
        assert_eq!(a(&["-P"]).header, HeaderMode::Posix);
        assert_eq!(a(&["-P", "-h"]).header, HeaderMode::Human);
    }

    #[test]
    fn size_specifications_are_read_as_gnulib_reads_them() {
        // `xstrtoumax (s, &ptr, 0, …, "eEgGkKmMpPtTyYzZ0")` plus human.c's suffix pass.
        for (spec, bytes) in [
            ("1", 1),
            ("0x10", 16),
            ("0b10100", 20),
            ("010", 8),
            ("1K", 1024),
            ("1k", 1024),
            ("1KiB", 1024),
            ("1KB", 1000),
            ("1M", 1024 * 1024),
            ("1MB", 1000000),
            ("999", 999),
        ] {
            let (v, e) = size_spec(spec, 0);
            assert_eq!((v, e), (bytes, None), "{spec}");
        }
        // A bare unit: the reference ends at the *default* block size with the SI bits
        // set (`df -B K --output=size` prints `1K-blocks`, measured), which is what
        // `unit_from_spec` reports; `0B` is not a unit at all, and the value it reads
        // (none) leaves `prev` behind, as xstrtoumax leaves *val.
        let (v, e) = size_spec("K", 0);
        assert_eq!((v, e), (1024, None));
        assert_eq!(
            unit_from_spec(Some("K"), false, 0).0,
            BlockSize {
                bytes: 1024,
                autoscale: false,
                base_1024: true,
                want_b: false,
                si: true,
            }
        );
        let (v, e) = size_spec("0B", 7);
        assert_eq!((v, e), (0, None));
        // A specification that reads 0 is replaced by the default and reported invalid,
        // whichever way the 0 was reached — `df -B0B` and `DF_BLOCK_SIZE=0` both end here.
        assert_eq!(
            unit_from_spec(Some("0B"), false, 7),
            (
                BlockSize {
                    bytes: 1024,
                    autoscale: false,
                    base_1024: false,
                    want_b: false,
                    si: false,
                },
                Some(SizeErr::Invalid)
            )
        );
        // `e` is a multiplier only in its upper-case form (`df -B1e` is refused, `df -B1E`
        // is not — both measured), and a digit after a multiplier is not a suffix either.
        let (v, e) = size_spec("1e6", 0);
        assert_eq!((v, e), (1, Some(SizeErr::InvalidSuffix)));
        let (v, e) = size_spec("1e", 0);
        assert_eq!((v, e), (1, Some(SizeErr::InvalidSuffix)));
        let (v, e) = size_spec("1E", 0);
        // gnulib's multipliers are powers of 1024 whatever the case (xstrtol.c): `E` is
        // 2^60. The `1E-blocks` header comes from the value, so it agrees with GNU.
        assert_eq!((v, e), (1u64 << 60, None));
        let (v, e) = size_spec("1fb", 0);
        assert_eq!((v, e), (1, Some(SizeErr::InvalidSuffix)));
        let (v, e) = size_spec("", 5);
        assert_eq!((v, e), (5, Some(SizeErr::Invalid)));
        let (_, e) = size_spec("1Y", 0);
        assert_eq!(e, Some(SizeErr::TooLarge));
    }

    #[test]
    fn a_bad_block_size_says_what_gnu_says() {
        // xstrtol_fatal names the option as written, and the reason by errno class.
        assert_eq!(err(&["-B", "1fb"]), "invalid suffix in -B argument '1fb'");
        assert_eq!(
            err(&["--block-size=1fb"]),
            "invalid suffix in --block-size argument '1fb'"
        );
        assert_eq!(err(&["-B", "0"]), "invalid -B argument '0'");
        assert_eq!(err(&["-B", "0B"]), "invalid -B argument '0B'");
        assert_eq!(
            err(&["--block-size=0"]),
            "invalid --block-size argument '0'"
        );
        assert!(err(&["--block-size=1Y"]).contains("--block-size argument '1Y' too large"));
    }
}
