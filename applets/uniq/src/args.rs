use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

use crate::upstream::{DEFAULT_WHICH, Delimiters, Keys, Which};

// In-scope flags (spec card §2, plus the obsolete spellings GNU's optstring accepts — spec
// card §3 puts every GNU option of this command in scope):
//   -c, --count                    prefix lines by the number of occurrences
//   -d, --repeated                 only print duplicate lines, one for each group
//   -D, --all-repeated[=METHOD]  print all duplicate lines;
//                                METHOD={none(default),prepend,separate}
//   --group[=METHOD]             show all items, separating groups with an empty line;
//                                METHOD={separate(default),prepend,append,both}
//   -f, --skip-fields=N          avoid comparing the first N fields   (obsolete: -N)
//   -s, --skip-chars=N           avoid comparing the first N characters (obsolete: +N)
//   -w, --check-chars=N          compare no more than N characters in lines
//   -i, --ignore-case            ignore differences in case when comparing
//   -u, --unique                 only print unique lines
//   -z, --zero-terminated        line delimiter is NUL, not newline
//   [INPUT [OUTPUT]]             at most two operands; a third is GNU's "extra operand"
//
// GNU's optstring is `"-0123456789Dcdf:is:uw:z"` (uniq.c:515): the ten digits ARE options,
// and `D` takes NO argument — measured, `-Dseparate` is `-D` and then `-s eparate`,
// `uniq: eparate: invalid number of bytes to skip`. Only the long forms carry an optional
// argument. `--help`/`--version` are long-only `SetTrue` flags with the ids the core
// recognises (04 §2), because GNU's optstring has neither `-h` nor `-V`.
//
// No value is checked by clap: the options are replayed over `c.args` by `scan` below,
// because GNU's answers are not clap's (`uniq -f x -c` prints ONE line, exit 1, no `Try`
// line; `uniq --all-repeated=x` prints an argmatch block and a `Try` line; `uniq a b c`
// says `extra operand 'c'`). The core runs the same getopt model over the arguments
// before `parse` is called (`crates/gvnix-applet-api/src/getopt.rs`), so an option the
// table rejects never reaches this code.

/// Option ids: upstream's (`src/uu/uniq/src/uniq.rs`, `pub mod options`), except `D_FLAG`
/// (the short spelling of `-D`, which takes no value), `HELP`, `VERSION` and `FILE`.
mod options {
    pub const ALL_REPEATED: &str = "all-repeated";
    pub const CHECK_CHARS: &str = "check-chars";
    pub const COUNT: &str = "count";
    pub const GROUP: &str = "group";
    pub const IGNORE_CASE: &str = "ignore-case";
    pub const REPEATED: &str = "repeated";
    pub const SKIP_CHARS: &str = "skip-chars";
    pub const SKIP_FIELDS: &str = "skip-fields";
    pub const UNIQUE: &str = "unique";
    pub const ZERO: &str = "zero-terminated";
    pub const D_FLAG: &str = "D";
    pub const FILE: &str = "file";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// Ids for GNU's ten digit options; their names never appear in a message.
const OBS_IDS: [&str; 10] = [
    "obs-0", "obs-1", "obs-2", "obs-3", "obs-4", "obs-5", "obs-6", "obs-7", "obs-8", "obs-9",
];

/// `--help`/`--version`: glibc prints from inside its option loop and exits, so nothing
/// after it is read and none of the checks after the loop run (uniq.c:632-633).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// What this invocation prints and what it compares: `uniq.c`'s option-loop state,
/// resolved into one run.
#[derive(Clone, Debug)]
pub struct UniqArgs {
    /// Which lines of a group print: GNU's `output_unique`, `output_first_repeated`,
    /// `output_later_repeated` (uniq.c:74-79).
    pub which: Which,
    /// How groups are separated: the `--all-repeated`/`--group` METHOD tables.
    pub delimiters: Delimiters,
    /// The comparison: fields and characters skipped, characters compared, case.
    pub keys: Keys,
    /// `-c`: makes the `count` field present (spec card §4.1) and prints the prefix.
    pub count: bool,
    /// `-z`: the line terminator is NUL.
    pub zero: bool,
    /// At most two: `[INPUT [OUTPUT]]`.
    pub operands: Vec<OsString>,
    /// A `--help`/`--version` was asked for: print and exit, read nothing.
    pub display: Option<Display>,
}

/// How the option loop stopped.
#[derive(Clone, Debug)]
enum Stop {
    /// A glibc option error, an argmatch failure, or one of GNU's checks after its loop:
    /// `error (0, 0, ...)` then `usage (EXIT_FAILURE)` — the message, the `Try` line,
    /// exit 1.
    Usage(String),
    /// A value `size_opt` refused: `error (EXIT_FAILURE, 0, ...)` (uniq.c:233-245) — one
    /// message, exit 1, and no `Try` line.
    Refused(String),
}

/// Whether an output option was used, and whether `--group` was: the flags GNU's
/// post-loop conflict checks read (uniq.c:485 `output_option_used`,
/// uniq.c:133 `grouping != GM_NONE`).
#[derive(Clone, Copy, Debug)]
struct Used {
    output: bool,
    grouping: bool,
}

/// How `-f`'s value arrives: the documented option resets what the obsolete digits
/// accumulated, the digits accumulate in order (uniq.c:471-487 `enum Skip_field_option_type`,
/// used at 559-565 and 600-602).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FieldOptionType {
    None,
    Obsolete,
    New,
}

/// The largest `size_t`: GNU saturates `-f`/`-s`/`-w` there (`MIN (size, SIZE_MAX)`,
/// uniq.c:244), so the huge values G9's `edge-huge` cases pass are accepted and allocate
/// nothing (08 §2).
const SIZE_MAX: usize = usize::MAX;

// ---------------------------------------------------------------- command(): upstream's `uu_app()`

pub fn command() -> clap::Command {
    use options::*;
    // upstream: src/uu/uniq/src/uniq.rs (`uu_app`), adapted as recorded in UPSTREAM.md:
    // long options in GNU's `long_options` order (uniq.c:140-152) so an ambiguous
    // abbreviation lists the candidates as glibc does; GNU's short names, including the
    // ten digit options and a value-less `-D`; GNU's English help text (uniq.c:156-215)
    // instead of uucore's localized strings; `--help`/`--version` long-only; the operands
    // unbounded so a third one is GNU's `extra operand`, not clap's error; and no
    // `handle_obsolete` argument pre-filter (upstream's) — `scan` reads the obsolete
    // values the way GNU's switch does.
    clap::Command::new("uniq")
        .about(
            "Filter adjacent matching lines from INPUT (or standard input),\nwriting to OUTPUT (or standard output).\n\nWith no options, matching lines are merged to the first occurrence."
        )
        .override_usage("uniq [OPTION]... [INPUT [OUTPUT]]")
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
                .disable_version_flag(true)
        .infer_long_args(true)
        // A later `-f`, `-s`, `-w` or `-D`/`--all-repeated`/`--group` replaces the earlier
        // one, as GNU's assignment does (upstream's `uu_app` sets this too).
        .args_override_self(true)
        .arg(flag(COUNT, Some('c'), Some(COUNT), "prefix lines by the number of occurrences"))
        .arg(
            flag(
                REPEATED,
                Some('d'),
                Some(REPEATED),
                "only print duplicate lines, one for each group"
            )
        )
        .arg(flag(D_FLAG, Some('D'), None, "print all duplicate lines"))
        .arg(
            optional(
                ALL_REPEATED,
                ALL_REPEATED,
                "like -D, but allow separating groups with an empty line;\nMETHOD={none(default),prepend,separate}"
            )
        )
        .arg(
            optional(
                GROUP,
                GROUP,
                "show all items, separating groups with an empty line;\nMETHOD={separate(default),prepend,append,both}"
            )
        )
        .arg(
            flag(
                IGNORE_CASE,
                Some('i'),
                Some(IGNORE_CASE),
                "ignore differences in case when comparing"
            )
        )
        .arg(flag(UNIQUE, Some('u'), Some(UNIQUE), "only print unique lines"))
        .arg(
            valued(
                SKIP_FIELDS,
                Some('f'),
                SKIP_FIELDS,
                "avoid comparing the first N fields"
            )
        )
        .arg(
            valued(
                SKIP_CHARS,
                Some('s'),
                SKIP_CHARS,
                "avoid comparing the first N characters"
            )
        )
        .arg(
            valued(
                CHECK_CHARS,
                Some('w'),
                CHECK_CHARS,
                "compare no more than N characters in lines"
            )
        )
        .arg(flag(ZERO, Some('z'), Some(ZERO), "line delimiter is NUL, not newline"))
        .args(OBS_IDS.iter().zip(b'0'..=b'9').map(|(id, d)| {
            flag(id, Some(d as char), None, "").hide(true)
        }))
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::SetTrue)
                .help("display this help and exit")
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::SetTrue)
                .help("output version information and exit")
        )
        .arg(
            Arg::new(FILE)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString))
                .hide(true)
        )
        .after_help(
            "\nA field is a run of blanks (usually spaces and/or TABs), then non-blank\ncharacters. Fields are skipped before chars.\n\nNote: 'uniq' does not detect repeated lines unless they are adjacent.\nYou may want to sort the input first, or use 'sort -u' without 'uniq'.\n\nWith no INPUT, or when INPUT is -, read standard input; with no OUTPUT, or\nwhen OUTPUT is -, write standard output.\n\n-N (obsolete) means the same as -f N, and +N the same as -s N.\n"
        )
}

fn flag(
    id: &'static str,
    short: Option<char>,
    long: Option<&'static str>,
    help: &'static str,
) -> Arg {
    let a = Arg::new(id).action(ArgAction::SetTrue).help(help);
    let a = match short {
        Some(s) => a.short(s),
        None => a,
    };
    match long {
        Some(l) => a.long(l),
        None => a,
    }
}

fn valued(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
    let a = Arg::new(id)
        .long(long)
        .action(ArgAction::Set)
        // A required value, as GNU's optstring `f:` is: that is what makes the core's
        // model answer `option requires an argument -- 'f'`. `allow_hyphen_values` is
        // glibc's: the next argument is the value whatever it starts with (measured:
        // `uniq -f -1` refuses the value `-1`, which is not an option error).
        .num_args(1)
        .allow_hyphen_values(true)
        .value_name("N")
        .value_parser(value_parser!(OsString))
        .help(help);
    match short {
        Some(s) => a.short(s),
        None => a,
    }
}

fn optional(id: &'static str, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .long(long)
        .action(ArgAction::Set)
        // glibc's optional argument: inline only (`--group=X`), never the next argument;
        // a bare `--group`/`--all-repeated` gets the default its own `case` assigns, which
        // `scan` decides, so clap is handed an empty value and never a missing one.
        .num_args(0..=1)
        .require_equals(true)
        .default_missing_value("")
        .value_parser(value_parser!(OsString))
        .help(help)
}

/// The text of `uniq --help` (stdout, exit 0): clap's rendering of the table above —
/// GNU's usage line, its option rows and its notes (G11: every in-scope option listed).
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with("\n") {
        t.push('\n');
    }
    t
}

/// `uniq --version`: GNU's layout with our one version (G11: `AppletMeta.version`).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Uniq as gvnix_applet_api::AppletImpl>::META)
}

// ---------------------------------------------------------------- parse(): GNU's option loop

#[derive(Debug)]
struct Scan {
    which: Which,
    delimiters: Delimiters,
    group_method: Delimiters,
    keys: Keys,
    count: bool,
    zero: bool,
    used: Used,
    operands: Vec<OsString>,
    display: Option<Display>,
    stopped: Option<Stop>,
    field_option_type: FieldOptionType,
    /// GNU keeps ONE `skip_fields` (uniq.c:51, assigned at 561-564 and 601-603): a digit
    /// after a documented `-f` starts its accumulation over again (the `== SFO_NEW` test
    /// at 559), and the last spelling of either option wins. The type is only ever read
    /// inside the loop, never after it.
    skip_fields: usize,
}

pub fn parse(_m: &ArgMatches, c: &ParseCtx) -> Result<UniqArgs, UsageError> {
    // Values come from the replay below, not from clap's matches (see the note above
    // `command`).
    let s = scan(c, &OptTable::new(&command()));

    if let Some(stop) = s.stopped {
        return match stop {
            // GNU ends there with `error (EXIT_FAILURE, ...)`: one message, exit 1, no
            // `Try` line. With `options_cut` (04 §2, api-0.80) this is exactly what the
            // core wants back: the value check GNU ran before reading the option it failed
            // on (`head -n x -c`'s counterpart).
            Stop::Refused(msg) => Err(UsageError::fatal(msg, 1)),
            // A glibc option error, an argmatch failure, or a post-loop `usage (EXIT_FAILURE)`.
            Stop::Usage(msg) => Err(UsageError::new(msg).with_code(1)),
        };
    }

    if let Some(d) = s.display {
        return Ok(UniqArgs {
            which: DEFAULT_WHICH,
            delimiters: Delimiters::None,
            keys: s.keys,
            count: s.count,
            zero: s.zero,
            operands: s.operands.clone(),
            display: Some(d),
        });
    }

    // The checks GNU makes after its option loop, in the reference's order (uniq.c:639-659),
    // and none of them on a cut: the core's getopt error comes before them, and the value
    // returned on a cut is dropped (04 §2).
    if !c.options_cut {
        if s.used.grouping && s.used.output {
            return Err(
                UsageError::new("--group is mutually exclusive with -c/-d/-D/-u").with_code(1),
            );
        }
        if s.used.grouping && s.count {
            return Err(
                UsageError::new("grouping and printing repeat counts is meaningless").with_code(1),
            );
        }
        if s.count && s.which.later_repeated {
            return Err(UsageError::new(
                "printing all duplicated lines and repeat counts is meaningless",
            )
            .with_code(1));
        }
    }

    Ok(resolved(&s))
}

/// The arguments of a scan that finished: which `-f` value won, and `--group`'s path
/// (GNU's `check_file` first branch, uniq.c:321-369: every line is printed, groups
/// separated by the METHOD).
fn resolved(s: &Scan) -> UniqArgs {
    let keys = Keys {
        skip_fields: s.skip_fields,
        skip_chars: s.keys.skip_chars,
        compare_at_most: s.keys.compare_at_most,
        ignore_case: s.keys.ignore_case,
    };
    if s.used.grouping {
        // `--group` conflicts with every output option, so all it adds is "print every
        // line of every group".
        return UniqArgs {
            which: Which {
                unique: s.which.unique,
                first_repeated: s.which.first_repeated,
                later_repeated: true,
            },
            delimiters: s.group_method,
            keys,
            count: s.count,
            zero: s.zero,
            operands: s.operands.clone(),
            display: None,
        };
    }
    UniqArgs {
        which: s.which,
        delimiters: s.delimiters,
        keys,
        count: s.count,
        zero: s.zero,
        operands: s.operands.clone(),
        display: None,
    }
}

/// GNU's option loop (uniq.c:512-637) replayed over the arguments: glibc's order, GNU's
/// long-option abbreviations, and the reference's answer for each argument. `c.args` are
/// the arguments as typed; with `options_cut` they stop before the option the core failed
/// on, which is the point GNU's own value checks ran.
fn scan(c: &ParseCtx, table: &OptTable) -> Scan {
    let mut s = Scan {
        which: DEFAULT_WHICH,
        delimiters: Delimiters::None,
        group_method: Delimiters::None,
        keys: Keys {
            skip_fields: 0,
            skip_chars: 0,
            compare_at_most: None,
            ignore_case: false,
        },
        count: false,
        zero: false,
        used: Used {
            output: false,
            grouping: false,
        },
        operands: Vec::new(),
        display: None,
        stopped: None,
        field_option_type: FieldOptionType::None,
        skip_fields: 0,
    };
    let args: &[OsString] = &c.args;
    // Two rules GNU reads from the environment; neither is set in the reference's container,
    // which is what every measurement here reflects. `POSIXLY_CORRECT` ends option reading
    // after the first operand (uniq.c:486 and the loop test at 519), and a POSIX of
    // 200112..200808 refuses the obsolete `+N` spelling (uniq.c:223-228 `strict_posix2`,
    // lib/posixver.c:15-30).
    let posixly = c.env_str("POSIXLY_CORRECT").is_some();
    let strict2 = strict_posix2(c.env_str("_POSIX2_VERSION"));
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
        if b == b"--" {
            // glibc: the rest are operands, and the `+N` rule does not apply to them.
            s.operands.extend_from_slice(&args[i..]);
            return s;
        }
        if let Some(long) = b.strip_prefix(b"--") {
            let split = long.iter().position(|x| *x == b'=');
            let name: &[u8] = match split {
                Some(p) => &long[..p],
                None => long,
            };
            let inline: Option<&[u8]> = match split {
                Some(p) => Some(&long[p + 1..]),
                None => None,
            };
            let key = String::from_utf8_lossy(name).into_owned(); // lint: allow(lossy) names are ASCII
            let (full, kind) = match table.lookup_long(&key) {
                LongMatch::Ambiguous(cands) => {
                    let list: Vec<String> = cands.iter().map(|n| format!("'--{n}'")).collect();
                    let tok = String::from_utf8_lossy(b); // lint: allow(lossy) glibc text
                    s.stopped = Some(Stop::Usage(format!(
                        "option '{tok}' is ambiguous; possibilities: {}",
                        list.join(" ")
                    )));
                    return s;
                }
                LongMatch::None => {
                    let tok = String::from_utf8_lossy(b); // lint: allow(lossy) glibc text
                    s.stopped = Some(Stop::Usage(format!("unrecognized option '{tok}'")));
                    return s;
                }
                LongMatch::Found(full, kind) => (full, kind),
            };
            match (kind, inline) {
                (ValueKind::None, Some(_)) => {
                    s.stopped = Some(Stop::Usage(format!(
                        "option '--{full}' doesn't allow an argument"
                    )));
                    return s;
                }
                (ValueKind::None, None) => {
                    if !apply_long(&mut s, &full, None) {
                        return s;
                    }
                }
                (ValueKind::Optional, v) => {
                    if !apply_long(&mut s, &full, v) {
                        return s;
                    }
                }
                (ValueKind::Required, Some(v)) => {
                    if !apply_long(&mut s, &full, Some(v)) {
                        return s;
                    }
                }
                (ValueKind::Required, None) => {
                    if i >= args.len() {
                        s.stopped = Some(Stop::Usage(format!(
                            "option '--{full}' requires an argument"
                        )));
                        return s;
                    }
                    let v = args[i].as_encoded_bytes();
                    i += 1;
                    if !apply_long(&mut s, &full, Some(v)) {
                        return s;
                    }
                }
            }
            continue;
        }
        let Some(cluster) = b.strip_prefix(b"-").filter(|x| !x.is_empty()) else {
            // An operand: GNU reaches it through `case 1:` (uniq.c:530-545). A leading
            // `+N` is the obsolete `--skip-chars` unless this POSIX is a strict one;
            // otherwise it is a file, and a third file is `extra operand`
            // (uniq.c:538-541).
            // `obsolete_skip_chars` answers the `+N` shape itself (`token[0] == b'+'`,
            // `token.len() >= 2`, uniq.c:530-531), so only the strict-POSIX test is added
            // here.
            if !strict2 && let Some(v) = obsolete_skip_chars(b) {
                s.keys.skip_chars = v;
                continue;
            }
            if s.operands.len() == 2 {
                let name = quote_name(
                    crate::platform::os_from_bytes(b).as_os_str(),
                    QuoteStyle::Locale,
                );
                s.stopped = Some(Stop::Usage(format!("extra operand {}", name)));
                return s;
            }
            s.operands.push(a.clone());
            if posixly && s.operands.len() == 1 {
                // With `POSIXLY_CORRECT` set, nothing after the first operand is an option.
                s.operands.extend_from_slice(&args[i..]);
                return s;
            }
            continue;
        };
        let mut k = 0;
        while k < cluster.len() {
            let c1 = cluster[k] as char;
            if let Some(d) = digit_of(c1) {
                // GNU's optstring lists the digits: `-N` is the obsolete `--skip-fields`
                // (uniq.c:547-566).
                apply_digit(&mut s, d);
                k += 1;
                continue;
            }
            match table.short(c1) {
                None => {
                    s.stopped = Some(Stop::Usage(format!("invalid option -- '{c1}'")));
                    return s;
                }
                Some(ValueKind::None) => {
                    if !apply_short(&mut s, c1, None) {
                        return s;
                    }
                    k += 1;
                }
                Some(ValueKind::Required) => {
                    // glibc: the rest of the cluster is the value, else the next argument is,
                    // whatever it starts with (`uniq -f -1`, measured).
                    let value: &[u8] = match k + 1 < cluster.len() {
                        true => &cluster[k + 1..],
                        false => match i < args.len() {
                            true => {
                                let v = args[i].as_encoded_bytes();
                                i += 1;
                                v
                            }
                            false => {
                                s.stopped = Some(Stop::Usage(format!(
                                    "option requires an argument -- '{c1}'"
                                )));
                                return s;
                            }
                        },
                    };
                    if !apply_short(&mut s, c1, Some(value)) {
                        return s;
                    }
                    break;
                }
                Some(ValueKind::Optional) => {
                    // Unreachable for `uniq`: its optstring gives no short option an
                    // argument (that is what makes `-Dx` two options). Answered so every
                    // kind the table can hold is covered.
                    if !apply_short(&mut s, c1, None) {
                        return s;
                    }
                    break;
                }
            }
        }
    }
    s
}

/// The obsolete `-N` digit (uniq.c:559-565): a documented `-f` before it resets
/// the accumulated value (`if (skip_field_option_type == SFO_NEW) skip_fields = 0;`,
/// uniq.c:559-561), the digits accumulate in order (`DECIMAL_DIGIT_ACCUMULATE`,
/// uniq.c:562), and an overflow answers `SIZE_MAX` (uniq.c:563-565). Measured with the
/// reference: `uniq -1 -0` skips ten fields, `uniq -0 -1` skips one, `uniq -f1 -2` skips
/// two (which is why upstream's argument pre-filter, whose own concatenation puts the
/// newer digits first, is not reused: see UPSTREAM.md).
fn apply_digit(s: &mut Scan, d: usize) {
    if s.field_option_type == FieldOptionType::New {
        s.skip_fields = 0;
    }
    let next = s.skip_fields.saturating_mul(10).saturating_add(d);
    // `SIZE_MAX` is `usize::MAX` here, so saturation is exactly GNU's `skip_fields =
    // SIZE_MAX` on overflow (uniq.c:563-565) and its `MIN (size, SIZE_MAX)` (uniq.c:244).
    s.skip_fields = next.min(SIZE_MAX);
    s.field_option_type = FieldOptionType::Obsolete
}

/// `case 'c' ... case 'z'` of GNU's switch (uniq.c:569-631), for a short option.
fn apply_short(s: &mut Scan, c: char, value: Option<&[u8]>) -> bool {
    match c {
        'c' => {
            s.count = true;
            s.used.output = true;
        }
        'd' => {
            s.which.unique = false;
            s.used.output = true;
        }
        'D' => {
            s.which.unique = false;
            s.which.later_repeated = true;
            s.used.output = true;
            // The short `-D` carries no argument, so this spelling always resets the method
            // to none (uniq.c:579-581): `-D` after `--all-repeated=prepend` removes the
            // separators, and `-D --all-repeated=separate` keeps them (measured, and
            // upstream's `test_repeated_all_repeated_uses_final_delimiter`).
            s.delimiters = Delimiters::None;
        }
        'i' => {
            s.keys.ignore_case = true;
        }
        'u' => {
            s.which.first_repeated = false;
            s.used.output = true;
        }
        'z' => {
            s.zero = true;
        }
        'f' => {
            s.field_option_type = FieldOptionType::New;
            let v = value.unwrap_or(b"");
            match size_opt(v) {
                Some(n) => {
                    s.skip_fields = n;
                }
                _ => {
                    s.stopped = Some(Stop::Refused(format!(
                        "{}: invalid number of fields to skip",
                        shown(v)
                    )));
                    return false;
                }
            }
        }
        's' => {
            let v = value.unwrap_or(b"");
            match size_opt(v) {
                Some(n) => {
                    s.keys.skip_chars = n;
                }
                _ => {
                    s.stopped = Some(Stop::Refused(format!(
                        "{}: invalid number of bytes to skip",
                        shown(v)
                    )));
                    return false;
                }
            }
        }
        'w' => {
            let v = value.unwrap_or(b"");
            match size_opt(v) {
                Some(n) => {
                    s.keys.compare_at_most = Some(n);
                }
                _ => {
                    s.stopped = Some(Stop::Refused(format!(
                        "{}: invalid number of bytes to compare",
                        shown(v)
                    )));
                    return false;
                }
            }
        }
        // Every other character is refused by the table before this point (`-h`, `-V`, and
        // anything else GNU's optstring omits).
        _ => {}
    }
    true
}

/// The same options reached by long name: glibc maps them to the same option characters
/// (uniq.c:140-152), and the two METHOD options go through `XARGMATCH` (uniq.c:585-587,
/// uniq.c:591-597).
fn apply_long(s: &mut Scan, long: &str, value: Option<&[u8]>) -> bool {
    use options::*;
    match long {
        COUNT => apply_short(s, 'c', None),
        REPEATED => apply_short(s, 'd', None),
        IGNORE_CASE => apply_short(s, 'i', None),
        UNIQUE => apply_short(s, 'u', None),
        ZERO => apply_short(s, 'z', None),
        SKIP_FIELDS => apply_short(s, 'f', value),
        SKIP_CHARS => apply_short(s, 's', value),
        CHECK_CHARS => apply_short(s, 'w', value),
        ALL_REPEATED => {
            s.which.unique = false;
            s.which.later_repeated = true;
            s.used.output = true;
            match value {
                None => {
                    // `--all-repeated` with no METHOD: `delimit_groups = DM_NONE`
                    // (uniq.c:579-581); the option is `-D` in every other respect.
                    s.delimiters = Delimiters::None;
                    true
                }
                Some(v) => match argmatch_method(v, "--all-repeated", &ALL_REPEATED_TABLE) {
                    Ok(d) => {
                        s.delimiters = d;
                        true
                    }
                    Err(m) => {
                        s.stopped = Some(Stop::Usage(m));
                        false
                    }
                },
            }
        }
        GROUP => {
            s.used.grouping = true;
            // A bare `--group` is `separate` (uniq.c:591-594).
            let v = match value {
                Some(v) => v,
                None => b"separate",
            };
            match argmatch_method(v, "--group", &GROUP_TABLE) {
                Ok(d) => {
                    s.group_method = d;
                    true
                }
                Err(m) => {
                    s.stopped = Some(Stop::Usage(m));
                    false
                }
            }
        }
        HELP => {
            s.display = Some(Display::Help);
            false
        }
        VERSION => {
            s.display = Some(Display::Version);
            false
        }
        _ => true,
    }
}

/// The METHOD tables in GNU's order (uniq.c:92-97, uniq.c:123-128): the order the
/// "Valid arguments are:" block lists the names.
const ALL_REPEATED_TABLE: [(&str, Delimiters); 3] = [
    ("none", Delimiters::None),
    ("prepend", Delimiters::Prepend),
    ("separate", Delimiters::Separate),
];
const GROUP_TABLE: [(&str, Delimiters); 4] = [
    ("prepend", Delimiters::Prepend),
    ("append", Delimiters::Append),
    ("separate", Delimiters::Separate),
    ("both", Delimiters::Both),
];

/// glibc's `XARGMATCH`: an exact name, else an unambiguous prefix of one, else the
/// reference's diagnostic — `argmatch_invalid` (lib/argmatch.c:143-150) plus `argmatch_valid`
/// (lib/argmatch.c:156-176), then `usage (EXIT_FAILURE)`, hence the `Try` line and exit 1.
/// Measured: `--all-repeated=n`, `--group=bot` and `--all-repeated=separat` are accepted
/// (prefixes), `--all-repeated=NONE` is not (case matters), and `--group=` is
/// "ambiguous argument"; the same shape `applets/date/src/args.rs` (`argmatch`) uses.
fn argmatch_method(
    value: &[u8],
    opt: &str,
    table: &[(&str, Delimiters)],
) -> Result<Delimiters, String> {
    if let Some((_, v)) = table.iter().find(|(n, _)| n.as_bytes() == value) {
        return Ok(*v);
    }
    let matches: Vec<&(&str, Delimiters)> = table
        .iter()
        .filter(|(n, _)| n.as_bytes().starts_with(value))
        .collect();
    if matches.len() == 1 {
        return Ok(matches[0].1);
    }
    let kind = if matches.is_empty() {
        "invalid"
    } else {
        "ambiguous"
    };
    // GNU's `argmatch_valid` prints the WHOLE table, in its own order, whether the value
    // matched nothing or several.
    let list = table
        .iter()
        .map(|(n, _)| format!("  - {}", quote_arg(n)))
        .collect::<Vec<_>>()
        .join("\n");
    let want = String::from_utf8_lossy(value).to_string();
    Err(format!(
        "{kind} argument {} for {}\nValid arguments are:\n{list}",
        quote_arg(want.as_str()),
        quote_arg(opt)
    ))
}

/// A value GNU's `size_opt` accepts (uniq.c:233-245, `xstrtoumax (opt, nullptr, 10,
/// &size, "")`): leading blanks, an optional `+`, decimal digits, nothing after. A `-`
/// sign is refused (measured: `uniq -f -1` answers `uniq: -1: invalid number of fields
/// to skip`), and a value too large for `size_t` is accepted and saturates
/// (`LONGINT_OVERFLOW` is not an error, then `MIN (size, SIZE_MAX)`).
fn size_opt(value: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < value.len() && is_space_byte(value[i]) {
        i += 1;
    }
    if i < value.len() && value[i] == b'+' {
        i += 1;
    }
    let digits_at = i;
    let mut acc: usize = 0;
    while i < value.len() {
        let d = digit_of_byte(value[i])?;
        acc = acc.saturating_mul(10).saturating_add(d);
        i += 1;
    }
    if i == digits_at {
        // No digits: an empty value, a lone sign, or blanks only.
        return None;
    }
    Some(acc)
}

/// The argument bytes as GNU prints them: `"%s"`, unquoted (measured: `uniq: 12x:
/// invalid number of fields to skip`). A non-UTF-8 argument cannot be a number, and its
/// text is all this message needs.
fn shown(value: &[u8]) -> String {
    String::from_utf8_lossy(value).into_owned() // lint: allow(lossy) GNU prints the bytes
}

/// `strtoumax`'s leading-whitespace set (`isspace` in the C locale; `isblank` is the
/// space and TAB subset).
fn is_space_byte(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\n' || b == 0x0b || b == 0x0c || b == b'\r'
}

fn digit_of_byte(b: u8) -> Option<usize> {
    if b.is_ascii_digit() {
        return Some((b - b'0') as usize);
    }
    None
}

fn digit_of(c: char) -> Option<usize> {
    digit_of_byte(c as u8)
}

/// The obsolete `+N` skip-chars operand (uniq.c:530-537): `optarg[0] == '+'`, a value
/// that parses, and `size <= SIZE_MAX`. Unlike `-s`, an overflowing value is refused there
/// (`LONGINT_OK` is required), so it stays a file operand.
fn obsolete_skip_chars(token: &[u8]) -> Option<usize> {
    if token.len() < 2 || token[0] != b'+' {
        return None;
    }
    let mut acc: usize = 0;
    for byte in token[1..].iter() {
        let n = digit_of_byte(*byte)?;
        if acc > (SIZE_MAX - n) / 10 {
            return None;
        }
        acc = acc * 10 + n;
    }
    Some(acc)
}

/// Whether this POSIX refuses the obsolete `+N` spelling: `strict_posix2` (uniq.c:223-228)
/// is `200112 <= posix2_version () < 200809`, and `posix2_version` (lib/posixver.c:15-30)
/// is `_POSIX2_VERSION` when that is a whole number, else the system default — 200809 on
/// the reference, where `+1` is accepted (measured).
fn strict_posix2(value: Option<String>) -> bool {
    if value.is_none() {
        return false;
    }
    let s = value.unwrap_or("".to_string());
    let t = s.trim();
    if t.len() != 6 {
        return false;
    }
    for c in t.chars() {
        if !c.is_ascii_digit() {
            return false;
        }
    }
    ("200112".."200809").contains(&t)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The messages below are the reference's own words, recorded with
    // `cargo xtask gnu-run uniq -- <args>` in the C.UTF-8 locale the reference runs in
    // (GNU's `quote()` prints ‘ ’ around a name); the same cases are pinned as goldens
    // in tests/golden/errors.yaml.

    /// `ParseCtx` as the core fills it (04 §2): the arguments as typed, the stage's
    /// environment, and api-0.80's `options_cut`.
    fn ctx_for(args: Vec<OsString>, cut: bool, env: Vec<(&str, &str)>) -> ParseCtx {
        let e: std::collections::BTreeMap<OsString, OsString> = env
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
        ParseCtx {
            prog: "uniq".into(),
            args,
            env: e,
            options_cut: cut,
            ..Default::default()
        }
    }

    /// The applet's own answer: `parse` over every argument, as a stage whose getopt
    /// model passes.
    fn parsed(argv: &[&str]) -> Result<UniqArgs, UsageError> {
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = command().try_get_matches_from(
            std::iter::once(OsString::from("uniq")).chain(raw.iter().cloned()),
        );
        match m {
            Err(e) => panic!("clap must take {argv:?}: {e}"),
            Ok(m) => parse(&m, &ctx_for(raw, false, Vec::new())),
        }
    }

    /// The core's pipeline for an applet with `OPTIONS_IN_ORDER` (`registry.rs:323-341`):
    /// its getopt model runs first; when that fails at argument *k*, `parse()` is called
    /// on the arguments before *k* with `options_cut = true`, and an error it returns
    /// there is what the user sees; otherwise the model's own message is.
    fn core_parse(argv: &[&str]) -> Result<UniqArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut) = match OptTable::new(&cmd).check_at(&raw) {
            Err((at, message)) => {
                let head = raw[..at.min(raw.len())].to_vec();
                match parse_with(cmd, head, true) {
                    Err(e) => return Err(e),
                    Ok(_) => return Err(UsageError::new(message).with_code(1)),
                }
            }
            Ok(keep) => (raw[..keep.min(raw.len())].to_vec(), false),
        };
        parse_with(cmd, args, cut)
    }

    fn parse_with(cmd: Command, args: Vec<OsString>, cut: bool) -> Result<UniqArgs, UsageError> {
        let m = cmd.try_get_matches_from(
            std::iter::once(OsString::from("uniq")).chain(args.iter().cloned()),
        );
        match m {
            Err(e) => panic!("clap must take the core's arguments: {e}"),
            Ok(m) => parse(&m, &ctx_for(args, cut, Vec::new())),
        }
    }

    fn a(argv: &[&str]) -> UniqArgs {
        match parsed(argv) {
            Ok(x) => x,
            Err(e) => panic!("{argv:?} must parse: {m}", m = e.message),
        }
    }

    fn a_env(argv: &[&str], env: Vec<(&str, &str)>) -> UniqArgs {
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = command().try_get_matches_from(
            std::iter::once(OsString::from("uniq")).chain(raw.iter().cloned()),
        );
        match parse(&m.expect("clap"), &ctx_for(raw, false, env)) {
            Ok(x) => x,
            Err(e) => panic!("{argv:?} must parse: {m}", m = e.message),
        }
    }

    /// An applet answer: its message, the exit code, and whether the `Try '… --help'`
    /// line follows (GNU prints no hint for a value refused inside the loop, uniq.c:242).
    fn err(argv: &[&str]) -> UsageError {
        match parsed(argv) {
            Ok(_) => panic!("{argv:?} must be refused"),
            Err(e) => e,
        }
    }

    /// The same through the core, for arguments its getopt model rejects first.
    fn core_err(argv: &[&str]) -> UsageError {
        match core_parse(argv) {
            Err(e) => e,
            Ok(x) => panic!("{argv:?} must be refused by the core, got {x:?}"),
        }
    }

    fn cerr(argv: &[&str]) -> UsageError {
        match core_parse(argv) {
            Ok(_) => panic!("{argv:?} must be refused"),
            Err(e) => e,
        }
    }

    #[test]
    fn defaults_are_the_reference_starting_state() {
        // uniq.c:497-505: `output_unique = output_first_repeated = true`,
        // `output_later_repeated = false`, `check_chars = SIZE_MAX`, nothing skipped.
        let x = a(&[]);
        assert_eq!(x.which, DEFAULT_WHICH);
        assert_eq!(x.delimiters, Delimiters::None);
        assert_eq!(
            x.keys,
            Keys {
                skip_fields: 0,
                skip_chars: 0,
                compare_at_most: None,
                ignore_case: false,
            },
        );
        assert!(!x.count && !x.zero);
        assert!(x.operands.is_empty());
        assert_eq!(x.display, None);
    }

    #[test]
    fn the_output_flags_set_the_reference_variables() {
        // uniq.c:569-577 (`-c`, `-d`), 579-587 (`-D`), 615-617 (`-u`); the long forms
        // map to the same option characters (uniq.c:140-152).
        let x = a(&["-c"]);
        assert!(x.count);
        assert_eq!(
            x.which, DEFAULT_WHICH,
            "-c changes no output flag, only countmode"
        );
        assert_eq!(
            a(&["-d"]).which,
            Which {
                unique: false,
                first_repeated: true,
                later_repeated: false,
            },
        );
        assert_eq!(
            a(&["-D"]).which,
            Which {
                unique: false,
                first_repeated: true,
                later_repeated: true,
            },
        );
        assert_eq!(
            a(&["-u"]).which,
            Which {
                unique: true,
                first_repeated: false,
                later_repeated: false,
            },
        );
        assert_eq!(a(&["--repeated"]).which, a(&["-d"]).which);
        assert_eq!(a(&["--unique"]).which, a(&["-u"]).which);
        assert!(a(&["--count"]).count);
        assert_eq!(a(&["--all-repeated"]).which, a(&["-D"]).which);
        assert_eq!(a(&["--all-repeated"]).delimiters, Delimiters::None);
    }

    #[test]
    fn the_comparison_flags() {
        // uniq.c:600-603 (`-f`), 610-612 (`-s`), 620-622 (`-w`), 606 (`-i`), 625 (`-z`).
        assert_eq!(a(&["-f", "2"]).keys.skip_fields, 2);
        assert_eq!(
            a(&["-f2"]).keys.skip_fields,
            2,
            "the value is the rest of the cluster"
        );
        assert_eq!(a(&["--skip-fields", "3"]).keys.skip_fields, 3);
        assert_eq!(a(&["--skip-fields=4"]).keys.skip_fields, 4);
        assert_eq!(a(&["-s", "2"]).keys.skip_chars, 2);
        assert_eq!(a(&["-s5"]).keys.skip_chars, 5);
        assert_eq!(a(&["--skip-chars", "6"]).keys.skip_chars, 6);
        assert_eq!(a(&["-w", "3"]).keys.compare_at_most, Some(3));
        assert_eq!(a(&["-w3"]).keys.compare_at_most, Some(3));
        assert_eq!(a(&["--check-chars=7"]).keys.compare_at_most, Some(7));
        assert_eq!(a(&["--check-chars", "8"]).keys.compare_at_most, Some(8));
        assert!(a(&["-i"]).keys.ignore_case && a(&["--ignore-case"]).keys.ignore_case);
        assert!(a(&["-z"]).zero && a(&["--zero-terminated"]).zero);
        // `-f -1`: the value is taken whatever it starts with (glibc), so the refusal
        // names the value and `-1` is never read as an option.
        assert_eq!(
            err(&["-f", "-1"]).message,
            "-1: invalid number of fields to skip"
        );
    }

    #[test]
    fn the_last_option_wins() {
        // GNU assigns its variables inside the loop, so the final spelling decides.
        assert_eq!(a(&["-f", "3", "-f", "1"]).keys.skip_fields, 1);
        assert_eq!(a(&["-s", "9", "-s", "0"]).keys.skip_chars, 0);
        assert_eq!(a(&["-w", "4", "-w", "2"]).keys.compare_at_most, Some(2));
        // A later `-D` resets the METHOD: its short form carries no argument (uniq.c:579-
        // 581 assigns DM_NONE when `optarg == nullptr`).
        assert_eq!(
            a(&["--all-repeated=prepend", "-D"]).delimiters,
            Delimiters::None
        );
        assert_eq!(
            a(&["-D", "--all-repeated=separate"]).delimiters,
            Delimiters::Separate
        );
        assert_eq!(
            a(&["--group=both", "--group=append"]).delimiters,
            Delimiters::Append
        );
        assert_eq!(a(&["-f1", "--skip-fields=2"]).keys.skip_fields, 2);
    }

    #[test]
    fn the_method_tables_accept_prefixes() {
        // glibc's `XARGMATCH` (uniq.c:585-587, 591-597) takes an exact name or an
        // unambiguous prefix of one; a bare option gets its own `case`'s default.
        for (v, d) in [
            ("none", Delimiters::None),
            ("prepend", Delimiters::Prepend),
            ("separate", Delimiters::Separate),
            ("n", Delimiters::None),
            ("non", Delimiters::None),
            ("p", Delimiters::Prepend),
            ("s", Delimiters::Separate),
        ] {
            let arg = format!("--all-repeated={v}");
            assert_eq!(a(&[arg.as_str()]).delimiters, d, "{v}");
        }
        for (v, d) in [
            ("separate", Delimiters::Separate),
            ("prepend", Delimiters::Prepend),
            ("append", Delimiters::Append),
            ("both", Delimiters::Both),
            ("b", Delimiters::Both),
            ("a", Delimiters::Append),
            ("s", Delimiters::Separate),
        ] {
            let arg = format!("--group={v}");
            let x = a(&[arg.as_str()]);
            assert_eq!(x.delimiters, d, "{v}");
            assert!(
                x.which.later_repeated,
                "--group prints every line of every group"
            );
        }
        assert_eq!(
            a(&["--all-repeated"]).delimiters,
            Delimiters::None,
            "default none"
        );
        assert_eq!(
            a(&["--group"]).delimiters,
            Delimiters::Separate,
            "default separate"
        );
        // `--group` takes its METHOD inline only (glibc's optional_argument): the next
        // argument is never its value, so `x` here is an operand.
        assert_eq!(a(&["--group", "x"]).operands, vec![OsString::from("x")]);
    }

    #[test]
    fn combined_short_flags() {
        // one cluster, read character by character as glibc does
        let x = a(&["-cd"]);
        assert!(x.count && !x.which.unique && x.which.first_repeated);
        let x = a(&["-iz"]);
        assert!(x.keys.ignore_case && x.zero);
        let x = a(&["-du"]);
        assert!(!x.which.unique && !x.which.first_repeated);
        let x = a(&["-D", "--all-repeated=prepend"]);
        assert!(x.which.later_repeated && x.delimiters == Delimiters::Prepend);
        let x = a(&["-u", "-f1"]);
        assert!(!x.which.first_repeated && x.keys.skip_fields == 1);
        // the combinations the reviewer fuzzes:
        let x = a(&["-f1", "-s2", "-w3", "-i", "-z"]);
        assert_eq!(
            x.keys,
            Keys {
                skip_fields: 1,
                skip_chars: 2,
                compare_at_most: Some(3),
                ignore_case: true,
            },
        );
        assert!(x.zero);
        // `-w3i`: the rest of the cluster is `-w`'s value, so the value is "3i", which
        // `size_opt` refuses (measured: GNU answers the same words) — `i` is never a flag.
        let e = err(&["-w3i"]);
        assert_eq!(e.message, "3i: invalid number of bytes to compare");
        assert!(
            !e.hint,
            "a bad value inside the loop prints no hint (uniq.c:242)"
        );
    }

    #[test]
    fn long_abbreviations_and_ambiguity() {
        // the candidates are listed in `long_options` declaration order (uniq.c:140-152)
        assert!(a(&["--cou"]).count);
        assert_eq!(
            a(&["--all-r=sep"]).delimiters,
            Delimiters::Separate,
            "the METHOD value may be abbreviated too"
        );
        // `--all-r` is a prefix of `--all-repeated` (glibc's abbreviation), `--grp` is NOT
        // of `--group`: measured, GNU answers `unrecognized option '--grp=both'`.
        assert_eq!(a(&["--all-r=separate"]).delimiters, Delimiters::Separate);
        assert_eq!(
            cerr(&["--grp=both"]).message,
            "unrecognized option '--grp=both'"
        );
        assert!(!a(&["--uniq"]).which.first_repeated);
        assert_eq!(
            cerr(&["--s"]).message,
            "option '--s' is ambiguous; possibilities: '--skip-fields' '--skip-chars'",
        );
        assert_eq!(
            cerr(&["--definitely-invalid"]).message,
            "unrecognized option '--definitely-invalid'",
        );
    }

    #[test]
    fn the_short_d_takes_no_argument() {
        // GNU's optstring is `-0123456789Dcdf:is:uw:z` (uniq.c:515): `D` has no colon,
        // so `-Dseparate` is `-D` and then `-s eparate` (measured).
        let e = err(&["-Dseparate"]);
        assert_eq!(e.message, "eparate: invalid number of bytes to skip");
        assert!(
            !e.hint,
            "a value refused inside the loop prints no hint (uniq.c:242)"
        );
        assert_eq!(e.code, Some(1));
        let x = a(&["-D"]);
        assert!(x.which.later_repeated && x.delimiters == Delimiters::None);
    }

    #[test]
    fn the_number_grammar_of_size_opt() {
        // uniq.c:233-245: `xstrtoumax (opt, nullptr, 10, &size, "")` — leading blanks,
        // an optional '+', digits, nothing after; LONGINT_OVERFLOW is not an error, and
        // the result is `MIN (size, SIZE_MAX)` (uniq.c:244).
        assert_eq!(a(&["-f", " +12"]).keys.skip_fields, 12);
        assert_eq!(a(&["-s", "\t+7"]).keys.skip_chars, 7);
        assert_eq!(a(&["-w", "007"]).keys.compare_at_most, Some(7));
        assert_eq!(
            a(&["-f", "99999999999999999999999"]).keys.skip_fields,
            usize::MAX
        );
        for v in ["x", "-1", "1x", "+", " "] {
            let e = err(&["-f", v]);
            assert_eq!(
                e.message,
                format!("{v}: invalid number of fields to skip"),
                "{v}"
            );
            assert!(!e.hint && e.code == Some(1), "{v}");
        }
        // An empty value is refused the same way (nothing to parse).
        assert_eq!(
            err(&["-f", ""]).message,
            ": invalid number of fields to skip"
        );
    }

    #[test]
    fn the_obsolete_digit() {
        // uniq.c:547-566: `DECIMAL_DIGIT_ACCUMULATE`, and the reset when the documented
        // `-f` came first (`if (skip_field_option_type == SFO_NEW) skip_fields = 0;`,
        // 559-561). Measured against the reference, as every case below is.
        assert_eq!(a(&["-2"]).keys.skip_fields, 2);
        assert_eq!(a(&["-21"]).keys.skip_fields, 21);
        assert_eq!(
            a(&["-1", "-0"]).keys.skip_fields,
            10,
            "accumulated in argv order"
        );
        assert_eq!(a(&["-0", "-1"]).keys.skip_fields, 1);
        assert_eq!(
            a(&["-f5", "-2"]).keys.skip_fields,
            2,
            "SFO_NEW resets the value"
        );
        assert_eq!(
            a(&["-f5", "-2", "-3"]).keys.skip_fields,
            23,
            "then the digits accumulate"
        );
        assert_eq!(
            a(&["-f1", "-2", "-f4"]).keys.skip_fields,
            4,
            "a later -f wins"
        );
        assert_eq!(
            a(&["-99999999999999999999999999999"]).keys.skip_fields,
            usize::MAX
        );
        assert_eq!(
            a(&["-0", "-0"]).keys.skip_fields,
            0,
            "-0 twice is still zero"
        );
    }

    #[test]
    fn the_obsolete_plus_n() {
        // uniq.c:530-537 (`case 1:`): `optarg[0] == '+'`, `LONGINT_OK` and `size <=
        // SIZE_MAX` are required — unlike `-s`, an overflowing value is refused there.
        assert_eq!(a(&["+3"]).keys.skip_chars, 3);
        assert_eq!(a(&["+0"]).keys.skip_chars, 0);
        let x = a(&["+99999999999999999999999"]);
        assert_eq!(x.keys.skip_chars, 0);
        assert_eq!(x.operands, vec![OsString::from("+99999999999999999999999")]);
        for bad in ["+", "++", "+x", "+1x"] {
            let x = a(&[bad]);
            assert_eq!(x.keys.skip_chars, 0, "{bad}");
            assert_eq!(x.operands, vec![OsString::from(bad)], "{bad}");
        }
        // After `--` the rule does not apply (the loop test at uniq.c:514-521).
        assert_eq!(a(&["--", "+3"]).operands, vec![OsString::from("+3")]);
        // POSIXLY_CORRECT ends option reading after the first operand (uniq.c:483, 519).
        let x = a_env(&["f", "+3"], Vec::from([("POSIXLY_CORRECT", "1")]));
        assert_eq!(x.keys.skip_chars, 0);
        assert_eq!(x.operands, vec![OsString::from("f"), OsString::from("+3")]);
    }

    #[test]
    fn strict_posix2_refuses_the_obsolete_plus_form() {
        // uniq.c:223-228 is `200112 <= posix2_version () < 200809` (lib/posixver.c:15-30
        // reads `_POSIX2_VERSION` when it is a whole number; the reference's default is
        // 200809, where `+1` is accepted — measured).
        for v in ["200112", "200801", "200501"] {
            let x = a_env(&["+3"], Vec::from([("_POSIX2_VERSION", v)]));
            assert_eq!(x.keys.skip_chars, 0, "{v}");
            assert_eq!(x.operands, vec![OsString::from("+3")], "{v}");
        }
        for v in ["200809", "200111", "20080", "x20012", "2008099"] {
            assert_eq!(
                a_env(&["+3"], Vec::from([("_POSIX2_VERSION", v)]))
                    .keys
                    .skip_chars,
                3,
                "{v}"
            );
        }
    }

    #[test]
    fn the_getopt_errors_are_the_core_model() {
        // glibc's own words: the core's model produces these (04 §2), the applet's replay
        // answers the same for the arguments it is given.
        assert_eq!(cerr(&["-Q"]).message, "invalid option -- 'Q'");
        assert_eq!(cerr(&["-f"]).message, "option requires an argument -- 'f'");
        assert_eq!(
            cerr(&["--skip-fields"]).message,
            "option '--skip-fields' requires an argument",
        );
        assert_eq!(
            cerr(&["--count=1"]).message,
            "option '--count' doesn't allow an argument"
        );
        for e in [cerr(&["-Q"]), cerr(&["-f"]), cerr(&["--count=1"])] {
            assert!(e.hint && e.code == Some(1));
        }
    }

    #[test]
    fn operands_stop_at_two() {
        // `-` names the stage input (`file[0] = "-"`, uniq.c:491), `--` ends the options,
        // and a third operand is GNU's `extra operand` (uniq.c:538-541) quoted by
        // `quote()` in the reference's locale.
        assert_eq!(a(&["-"]).operands, vec![OsString::from("-")]);
        assert_eq!(a(&["--", "-x"]).operands, vec![OsString::from("-x")]);
        assert_eq!(a(&["-", "-"]).operands.len(), 2);
        assert_eq!(
            a(&["a", "b"]).operands,
            vec![OsString::from("a"), OsString::from("b"),]
        );
        let e = err(&["a", "b", "c"]);
        assert_eq!(e.message, "extra operand ‘c’");
        assert!(e.hint && e.code == Some(1));
        assert_eq!(err(&["a", "b", "x y"]).message, "extra operand ‘x y’");
        // an apostrophe inside the name stays inside the ‘ ’ quotes (measured)
        assert_eq!(err(&["a", "b", "it's"]).message, "extra operand ‘it's’");
    }

    #[test]
    fn the_argmatch_errors() {
        // lib/argmatch.c:143-150 (`argmatch_invalid`) and :156-176 (`argmatch_valid`):
        // the whole table in GNU's order (uniq.c:92-97 for the METHOD of
        // `--all-repeated`, uniq.c:123-128 for `--group`), then `usage (EXIT_FAILURE)`.
        let e = err(&["--all-repeated=x"]);
        assert_eq!(
            e.message,
            "invalid argument ‘x’ for ‘--all-repeated’\nValid arguments are:\n  - ‘none’\n  - ‘prepend’\n  - ‘separate’",
        );
        assert!(e.hint && e.code == Some(1));
        assert_eq!(
            err(&["--group=x"]).message,
            "invalid argument ‘x’ for ‘--group’\nValid arguments are:\n  - ‘prepend’\n  - ‘append’\n  - ‘separate’\n  - ‘both’",
        );
        // case matters: `NONE` is neither a name nor a prefix of one
        assert!(
            err(&["--all-repeated=NONE"])
                .message
                .starts_with("invalid argument ‘NONE’")
        );
        // an empty value is a prefix of every name: `ambiguous argument`
        let e = err(&["--group="]);
        assert!(e.message.starts_with("ambiguous argument ‘’"), "{e:?}");
        assert!(e.message.contains("Valid arguments are:"), "{e:?}");
    }

    #[test]
    fn the_post_loop_conflict_checks() {
        // uniq.c:642-646, then :648-653, then :655-660, in that order; each is
        // `error (0, 0, …)` followed by `usage (EXIT_FAILURE)`, so the hint is there.
        for o in ["-c", "-d", "-D", "-u"] {
            let e = err(&[o, "--group"]);
            assert_eq!(
                e.message, "--group is mutually exclusive with -c/-d/-D/-u",
                "{o} first"
            );
            let e = err(&["--group", o]);
            assert_eq!(
                e.message, "--group is mutually exclusive with -c/-d/-D/-u",
                "{o} second"
            );
            assert!(e.hint && e.code == Some(1), "{o}");
        }
        // `-c` with `-D` / `--all-repeated` (spec card §7 pitfall 6): every combination
        // the reviewer asks about, checked against GNU with `cargo xtask gnu-run`.
        for argv in [
            ["-c", "-D"],
            ["-D", "-c"],
            ["-c", "--all-repeated"],
            ["--all-repeated=prepend", "-c"],
            ["-cd", "-D"],
        ] {
            let e = err(&argv);
            assert_eq!(
                e.message, "printing all duplicated lines and repeat counts is meaningless",
                "{argv:?}",
            );
            assert!(e.hint && e.code == Some(1), "{argv:?}");
        }
        // The check at uniq.c:648 is unreachable in GNU as well: `countmode` is set only
        // by `-c`, which sets `output_option_used`, so the one at 642 always answers first.
        assert_eq!(
            err(&["--group", "-c"]).message,
            "--group is mutually exclusive with -c/-d/-D/-u",
        );
    }

    #[test]
    fn help_and_version_end_the_run() {
        // uniq.c:629-631: glibc prints from inside its option loop and exits, so nothing
        // after it is read and none of the post-loop checks run.
        assert_eq!(a(&["--help"]).display, Some(Display::Help));
        assert_eq!(a(&["--version"]).display, Some(Display::Version));
        assert_eq!(a(&["--hel"]).display, Some(Display::Help));
        assert_eq!(a(&["--ver"]).display, Some(Display::Version));
        // A value refused BEFORE them wins (the loop reaches it first) …
        assert_eq!(
            err(&["-f", "x", "--help"]).message,
            "x: invalid number of fields to skip",
        );
        // … nothing after them is read: no option error, no conflict check.
        let x = core_parse(&["--help", "--definitely-invalid"]).expect("--help ends the run");
        assert_eq!(x.display, Some(Display::Help));
        let x = core_parse(&["--version", "-Q"]).expect("--version ends the run");
        assert_eq!(x.display, Some(Display::Version));
        let x = core_parse(&["--group", "-d", "--help"])
            .expect("--help ends the run, no conflict check");
        assert_eq!(x.display, Some(Display::Help));
        // the flags before it are still read, but the run prints and exits
        let x = a(&["-c", "--help"]);
        assert_eq!(x.display, Some(Display::Help));
        assert!(x.operands.is_empty());
    }

    #[test]
    fn an_in_loop_value_error_wins_a_later_getopt_error() {
        // api-0.80 (`OPTIONS_IN_ORDER`, 04 §2): `size_opt` runs at uniq.c:600-603,
        // :610-612, :620-622 and the two `XARGMATCH`es at :585-587, :591-597 — all
        // INSIDE the loop — so the bad value is reported and the later bad option never
        // is. The same pairs are recorded as goldens from GNU (`uniq-order-*`).
        let ar = "invalid argument ‘x’ for ‘--all-repeated’\nValid arguments are:\n  - ‘none’\n  - ‘prepend’\n  - ‘separate’";
        let gr = "invalid argument ‘x’ for ‘--group’\nValid arguments are:\n  - ‘prepend’\n  - ‘append’\n  - ‘separate’\n  - ‘both’";
        assert_eq!(
            core_err(&["-f", "x", "-Q"]).message,
            "x: invalid number of fields to skip"
        );
        assert_eq!(
            core_err(&["-s", "x", "-Q"]).message,
            "x: invalid number of bytes to skip"
        );
        assert_eq!(
            core_err(&["-w", "x", "-Q"]).message,
            "x: invalid number of bytes to compare"
        );
        assert_eq!(core_err(&["--all-repeated=x", "-Q"]).message, ar);
        assert_eq!(core_err(&["--group=x", "-Q"]).message, gr);
        // the same against a long option's error, and against a missing value
        assert_eq!(
            core_err(&["-f", "x", "--bogus"]).message,
            "x: invalid number of fields to skip"
        );
        assert_eq!(
            core_err(&["-s", "x", "--bogus"]).message,
            "x: invalid number of bytes to skip"
        );
        assert_eq!(
            core_err(&["-f", "x", "-s"]).message,
            "x: invalid number of fields to skip"
        );
        assert_eq!(
            core_err(&["-s", "x", "-w"]).message,
            "x: invalid number of bytes to skip"
        );
        assert_eq!(core_err(&["--group=x", "-f"]).message, gr);
        // `-D bogus -Q`: `-D` has no in-loop value check (its short form takes no
        // argument, uniq.c:515), so `bogus` is an operand and the only error is getopt's.
        assert_eq!(
            core_parse(&["-D", "bogus", "-Q"]).map(|x| x.count),
            Err(UsageError::new("invalid option -- 'Q'").with_code(1)),
        );
    }

    #[test]
    fn a_getopt_error_wins_a_post_loop_check() {
        // The three conflict checks sit AFTER the loop (uniq.c:642-660), so with
        // `options_cut` the applet must answer `Ok` and let the core's getopt error
        // through: `--group -d -Q` reports `-Q` and never the mutual exclusion.
        for argv in [
            ["--group", "-d", "-Q"],
            ["--group", "-c", "-Q"],
            ["-c", "-D", "-Q"],
        ] {
            let e = core_parse(&argv);
            match e {
                Err(x) => assert_eq!(x.message, "invalid option -- 'Q'", "{argv:?}"),
                Ok(x) => panic!("{argv:?} must be refused by the core, got {x:?}"),
            }
        }
        // Without a getopt error, the same arguments do report the conflict.
        assert!(parsed(&["--group", "-d"]).is_err());
        // and the cut arguments themselves are kept: a bad value before the getopt error
        // still wins (see `an_in_loop_value_error_wins_a_later_getopt_error`).
    }

    #[test]
    fn the_action_table_of_spec_card_5() {
        // always `uniq.read` with Path(INPUT); a second operand adds `uniq.write`;
        // `--help`/`--version` do nothing at all (uniq.c:629-631 ends the run); `-`
        // names the stage input and is never a path resource (04 §5).
        let none: Vec<(&str, Vec<Resource>)> = Vec::new();
        let nores = Vec::new();
        let acts = |argv: &[&str]| -> Vec<(&str, Vec<Resource>)> {
            let x = a(argv);
            crate::actions::actions(&x, &PlanCtx::default())
                .iter()
                .map(|x| (x.name, x.resources.clone()))
                .collect()
        };
        // with no operand the read is still there, on the stage input: no path resource
        assert_eq!(acts(&[]), vec![("uniq.read", nores.clone())]);
        assert_eq!(
            acts(&["f"]),
            vec![("uniq.read", vec![Resource::Path(PathBuf::from("f"))])],
        );
        assert_eq!(
            acts(&["a", "b"]),
            vec![
                ("uniq.read", vec![Resource::Path(PathBuf::from("a"))]),
                ("uniq.write", vec![Resource::Path(PathBuf::from("b"))]),
            ],
        );
        assert_eq!(
            acts(&["-", "b"]),
            vec![
                ("uniq.read", nores.clone()),
                ("uniq.write", vec![Resource::Path(PathBuf::from("b"))]),
            ],
        );
        for argv in [["--help"], ["--version"]] {
            assert_eq!(acts(&argv), none, "{argv:?}");
        }
        // every name an invocation emits is in the manifest, and every manifest row has a
        // doc string (08 §5, checked by `xtask lint-applet` too)
        for x in crate::actions::actions(&a(&["-c", "f"]), &PlanCtx::default()) {
            assert!(
                crate::actions::MANIFEST.iter().any(|d| d.name == x.name),
                "an emitted action is not in the manifest",
            );
        }
        for d in crate::actions::MANIFEST {
            assert!(!d.doc.is_empty(), "manifest entry has no doc");
        }
    }
}
