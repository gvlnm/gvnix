use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `-f, --force`, `-n, --no-clobber`, `-u, --update`,
// `-t DIR`, `-T`, `-v, --verbose`, `--strip-trailing-slashes`.
//
// Out of scope (spec card §3): `-i` (the tty prompt), `-b`/`--backup`, `-Z`, `--exchange`.
// They stay in `command()` so `--help` lists them, and `parse()` refuses them with
// `UsageError::unsupported`. The same happens to the remaining GNU options the card does
// not list — `-S/--suffix`, `--debug`, `--no-copy`, and the `-Z` alias `--context` —
// because none of them can be honoured without backups, SELinux or `--exchange`, and 08 §2
// forbids half-implementing a flag. (NOTES.md, "Options the card leaves open".)
//
// `command()` starts from upstream's `uu_app()` (08 §1.1 approach 3),
// `vendor/uutils-coreutils/src/uu/mv/src/mv.rs:233-347`. Kept: every option id name, the
// short/long spellings, `-t`'s and `-S`'s values, `--backup`/`--update`'s optional values
// (`require_equals`), `-Z`/`--context`, `infer_long_args(true)`, the `files` positional
// with `num_args(1..)`. Changed, each marked below: the order is GNU's `long_options`
// (src/mv.c:63-81 of coreutils 9.4) because the core prints glibc's ambiguity list in
// declaration order (04 §2); the help text is GNU's (`mv.c:285-320`) instead of
// `translate!`; `-Z` and `--context` are one option (GNU's table maps both to `'Z'`,
// `mv.c:65`); `-b`/`--backup` and `-u`/`--update` are split the way upstream splits them
// (`backup_no_args`, `update_no_args`), because GNU's optstring `"bfint:uvS:TZ"`
// (`mv.c:367`) gives `-b` and `-u` no value while their long forms have an optional one;
// clap's automatic `-h`/`-V` are off (GNU's optstring has neither, so `mv -h` is
// `invalid option -- 'h'` — measured); and the positional is not `.required(true)`:
// GNU's own message is `missing file operand` (`mv.c:403-410`).

/// The option ids, as in upstream `src/uu/mv/src/mv.rs` (`OPT_*`/`ARG_FILES`). `HELP` and
/// `VERSION` are ours (upstream takes them from clap).
mod options {
    pub const BACKUP: &str = "backup";
    pub const BACKUP_NO_ARGS: &str = "backup-no-args";
    pub const CONTEXT: &str = "context";
    pub const DEBUG: &str = "debug";
    pub const EXCHANGE: &str = "exchange";
    pub const FORCE: &str = "force";
    pub const INTERACTIVE: &str = "interactive";
    pub const NO_CLOBBER: &str = "no-clobber";
    pub const NO_COPY: &str = "no-copy";
    pub const NO_TARGET_DIRECTORY: &str = "no-target-directory";
    pub const STRIP_TRAILING_SLASHES: &str = "strip-trailing-slashes";
    pub const SUFFIX: &str = "suffix";
    pub const TARGET_DIRECTORY: &str = "target-directory";
    pub const UPDATE: &str = "update";
    pub const UPDATE_NO_ARGS: &str = "update-no-args";
    pub const VERBOSE: &str = "verbose";
    pub const FILES: &str = "files";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// GNU's `x->interactive` (`src/copy.h`): what to do when the destination exists.
/// `-f` is `I_ALWAYS_YES`, `-n` is `I_ALWAYS_NO`, `--update=none` is `I_ALWAYS_SKIP`;
/// `I_ASK_USER` (`-i`) is out of scope (card §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interactive {
    Unspecified,
    Yes,
    No,
    Skip,
}

#[derive(Clone, Debug)]
pub struct MvArgs {
    /// GNU's `x->interactive`, from the last of `-f`, `-n`, `--update=all|none`.
    pub interactive: Interactive,
    /// `-u`/`--update[=older]`: GNU's `x->update`. Always false with `-n` (`mv.c:452`).
    pub update: bool,
    /// `-t DIR`: move every operand into DIR.
    pub target_directory: Option<OsString>,
    /// `-T`: treat DEST as a normal file, never as a directory.
    pub no_target_directory: bool,
    /// `-v`.
    pub verbose: bool,
    /// `--strip-trailing-slashes`: applied to the operands after the rename probe,
    /// exactly where `mv.c:443-446` does it.
    pub strip_trailing_slashes: bool,
    /// Whether this stage's stdin is a terminal — `x.stdin_tty = isatty (STDIN_FILENO)`
    /// (`mv.c:152`), the `x->stdin_tty` half of `abandon_move` (copy.c:2070-2074). Not
    /// `-i` (card §3, refused): this asks only about a destination the user cannot
    /// write, which is in scope (card §2's last row, clarified with api-0.79).
    pub stdin_tty: bool,
    /// The SOURCE/DEST operands, in order.
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("mv")
        // clap prints this for `--version`; the core sets the same on its copy of the
        // command (crates/gvnix-applet-api/src/registry.rs:157), and clap's
        // `ArgAction::Version` debug-asserts that a version is set.
        .version(<crate::Mv as AppletImpl>::META.version)
        .about("Move (rename) files")
        .override_usage(
            "mv [OPTION]... [-T] SOURCE DEST\n\
             \x20 or:  mv [OPTION]... SOURCE... DIRECTORY\n\
             \x20 or:  mv [OPTION]... -t DIRECTORY SOURCE...",
        )
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated option; which one wins is decided in `parse()`, in
        // argument order, as `mv.c`'s `getopt_long` switch does.
        .args_override_self(true)
        .infer_long_args(true)
        // ---- GNU's long_options order (mv.c:63-81) ----
        .arg(
            Arg::new(BACKUP)
                .long(BACKUP)
                .value_name("CONTROL")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("")
                .help("make a backup of each existing destination file"),
        )
        .arg(
            Arg::new(BACKUP_NO_ARGS)
                .short('b')
                .action(ArgAction::SetTrue)
                .help("like --backup but does not accept an argument"),
        )
        .arg(
            // GNU's table has one entry for both spellings: `{"context", no_argument,
            // nullptr, 'Z'}` (mv.c:65), so `-Z` and `--context` are one option here.
            Arg::new(CONTEXT)
                .short('Z')
                .long(CONTEXT)
                .action(ArgAction::SetTrue)
                .help(
                    "set SELinux security context of destination \
                       file to default type",
                ),
        )
        .arg(
            Arg::new(DEBUG)
                .long(DEBUG)
                .action(ArgAction::SetTrue)
                .help("explain how a file is copied.  Implies -v"),
        )
        .arg(
            Arg::new(FORCE)
                .short('f')
                .long(FORCE)
                .action(ArgAction::SetTrue)
                .help("do not prompt before overwriting"),
        )
        .arg(
            Arg::new(INTERACTIVE)
                .short('i')
                .long(INTERACTIVE)
                .action(ArgAction::SetTrue)
                .help("prompt before overwrite"),
        )
        .arg(
            Arg::new(NO_CLOBBER)
                .short('n')
                .long(NO_CLOBBER)
                .action(ArgAction::SetTrue)
                .help("do not overwrite an existing file"),
        )
        .arg(
            Arg::new(NO_COPY)
                .long(NO_COPY)
                .action(ArgAction::SetTrue)
                .help("do not copy if renaming fails"),
        )
        .arg(
            Arg::new(NO_TARGET_DIRECTORY)
                .short('T')
                .long(NO_TARGET_DIRECTORY)
                .action(ArgAction::SetTrue)
                .help("treat DEST as a normal file"),
        )
        .arg(
            Arg::new(STRIP_TRAILING_SLASHES)
                .long(STRIP_TRAILING_SLASHES)
                .action(ArgAction::SetTrue)
                .help("remove any trailing slashes from each SOURCE argument"),
        )
        .arg(
            Arg::new(SUFFIX)
                .short('S')
                .long(SUFFIX)
                .value_name("SUFFIX")
                .allow_hyphen_values(true)
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .help("override the usual backup suffix"),
        )
        .arg(
            Arg::new(TARGET_DIRECTORY)
                .short('t')
                .long(TARGET_DIRECTORY)
                .value_name("DIRECTORY")
                .allow_hyphen_values(true)
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .help("move all SOURCE arguments into DIRECTORY"),
        )
        .arg(
            Arg::new(UPDATE)
                .long(UPDATE)
                .value_name("UPDATE")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("")
                .value_parser(value_parser!(OsString))
                .help(
                    "control which existing files are updated; \
                       UPDATE={all,none,older(default)}.  See below",
                ),
        )
        .arg(
            Arg::new(UPDATE_NO_ARGS)
                .short('u')
                .action(ArgAction::SetTrue)
                .help("equivalent to --update[=older]"),
        )
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .action(ArgAction::SetTrue)
                .help("explain what is being done"),
        )
        // `--exchange` is upstream's, not GNU's (card §3): listed and refused.
        .arg(
            Arg::new(EXCHANGE)
                .long(EXCHANGE)
                .action(ArgAction::SetTrue)
                .help("exchange SOURCE and DEST atomically (not a GNU option)"),
        )
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::Help)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::Version)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new(FILES)
                .action(ArgAction::Append)
                .num_args(1..)
                .value_parser(value_parser!(OsString))
                .value_hint(clap::ValueHint::AnyPath),
        )
}

/// An option occurrence, in the order `getopt_long` would hand it to `mv.c`'s switch:
/// the id, and the spelling the user typed (`-Z` or `--context`), for the message of an
/// out-of-scope option.
#[derive(Debug)]
struct Event {
    id: &'static str,
    /// What the user typed, as GNU quotes it in `invalid option -- 'x'` style: a short
    /// option as `-x`, a long one as `--long`.
    spelling: String,
    /// For a long option with an optional value: whether a value was written at all
    /// (`--update` no, `--update=` and `--update=all` yes). GNU tells those apart.
    has_value: bool,
    /// That value, when there was one. `ArgMatches` cannot answer this: with
    /// `args_override_self(true)` a repeated option keeps only its last value, and GNU's
    /// switch runs every occurrence in order.
    value: Option<OsString>,
}

/// The options of `args` in argument order. The core has already validated them the way
/// glibc would (04 §2), so every name here resolves; the walk exists because GNU's switch
/// is order-dependent in two ways `ArgMatches` does not answer: a second `-t` is an error
/// (`mv.c:379`), and of `-f`, `-n`, `--update=all|none` only the last one takes effect
/// (`mv.c:377-411`, and `mv.c`'s own help says so). It uses the core's own option table
/// (`gvnix_applet_api::getopt`) rather than a second copy of the option shapes.
fn events(args: &[OsString]) -> Vec<Event> {
    let table = OptTable::new(&command());
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let bytes = a.as_encoded_bytes();
        if bytes == b"--" {
            break; // the end of options: the rest are operands
        }
        if let Some(long) = bytes.strip_prefix(b"--") {
            let (name, inline) = match long.iter().position(|&c| c == b'=') {
                Some(p) => (&long[..p], Some(&long[p + 1..])),
                None => (long, None),
            };
            let name = String::from_utf8_lossy(name).into_owned();
            let LongMatch::Found(full, kind) = table.lookup_long(&name) else {
                continue; // the core reports it
            };
            let required = kind == ValueKind::Required;
            let mut value = inline.map(os_from_bytes);
            if required && inline.is_none() {
                value = args.get(i).cloned();
                i += 1; // its value is the next argument
            }
            out.push(Event {
                id: id_of_long(&full),
                spelling: format!("--{full}"),
                has_value: inline.is_some(),
                value,
            });
            continue;
        }
        let Some(cluster) = bytes.strip_prefix(b"-") else {
            continue; // an operand
        };
        let mut chars = cluster.iter().peekable();
        while let Some(&c) = chars.next() {
            let Some(kind) = table.short(char::from(c)) else {
                break; // the core reports an unknown option
            };
            let ch = char::from(c);
            let mut ev = Event {
                id: id_of_short(ch),
                spelling: format!("-{ch}"),
                has_value: false,
                value: None,
            };
            match kind {
                // `-t DIR` / `-tDIR`: the value is the rest of the cluster or the next
                // argument; either way it is not another option, so the cluster ends
                // here (glibc's getopt does the same).
                ValueKind::Required => {
                    let rest: Vec<u8> = chars.copied().collect();
                    ev.value = Some(if rest.is_empty() {
                        let v = args.get(i).cloned();
                        i += 1;
                        v.unwrap_or_default()
                    } else {
                        os_from_bytes(&rest)
                    });
                    out.push(ev);
                    break;
                }
                // `-b`, `-u`: no value (GNU's optstring gives them none).
                ValueKind::None | ValueKind::Optional => out.push(ev),
            }
        }
    }
    out
}

/// The id of a resolved long name (the only ones in `command()`).
/// An `OsString` from raw argument bytes (the encoding question lives in `platform/`).
fn os_from_bytes(b: &[u8]) -> OsString {
    crate::platform::path_from_bytes(b).into_os_string()
}

fn id_of_long(name: &str) -> &'static str {
    use options::*;
    match name {
        BACKUP => BACKUP,
        CONTEXT => CONTEXT,
        DEBUG => DEBUG,
        EXCHANGE => EXCHANGE,
        FORCE => FORCE,
        INTERACTIVE => INTERACTIVE,
        NO_CLOBBER => NO_CLOBBER,
        NO_COPY => NO_COPY,
        NO_TARGET_DIRECTORY => NO_TARGET_DIRECTORY,
        STRIP_TRAILING_SLASHES => STRIP_TRAILING_SLASHES,
        SUFFIX => SUFFIX,
        TARGET_DIRECTORY => TARGET_DIRECTORY,
        UPDATE => UPDATE,
        VERBOSE => VERBOSE,
        HELP => HELP,
        VERSION => VERSION,
        // every long name comes from `command()` above; an empty id matches no rule here,
        // which is how `parse()` treats an option it has no business with (04 §7 forbids
        // `unreachable!` outside tests).
        _ => "",
    }
}

fn id_of_short(c: char) -> &'static str {
    use options::*;
    match c {
        'b' => BACKUP_NO_ARGS,
        'Z' => CONTEXT,
        'f' => FORCE,
        'i' => INTERACTIVE,
        'n' => NO_CLOBBER,
        'T' => NO_TARGET_DIRECTORY,
        'S' => SUFFIX,
        't' => TARGET_DIRECTORY,
        'u' => UPDATE_NO_ARGS,
        'v' => VERBOSE,
        _ => "", // as in `id_of_long`
    }
}

/// `mv.c:390-401` (`case 'u'`) and the `--update` parameter list. GNU's `XARGMATCH`
/// (gnulib `lib/xargmatch.c:184-235`) accepts any unambiguous prefix of `all`, `none`,
/// `older`; a value that is a prefix of several is `ambiguous argument`, one that is a
/// prefix of none is `invalid argument`, and both are followed by the list of valid
/// arguments and the Try line (measured: `cargo xtask gnu-run mv -- --update=bogus a b`,
/// `… --update= a b`, `… --update=o a b`).
///
/// `Ok(Some(true))` is `x.update = true` (`older`), `Ok(Some(false))` is `all`, and
/// `Ok(None)` is `none`, which sets `x.interactive = I_ALWAYS_SKIP` instead.
fn update_value(v: &OsStr) -> Result<Option<bool>, UsageError> {
    let b = v.as_encoded_bytes();
    let cands: Vec<&str> = ["all", "none", "older"]
        .iter()
        .filter(|w| w.as_bytes().starts_with(b))
        .copied()
        .collect();
    let word = match cands.as_slice() {
        [one] => *one,
        [] => {
            return Err(argmatch_msg(v, false));
        }
        many => {
            let _ = many; // the values are listed as the fixed set (`update_type_string`)
            return Err(argmatch_msg(v, true));
        }
    };
    Ok(match word {
        "all" => Some(false),
        "older" => Some(true),
        _ => None,
    })
}

/// `argmatch_invalid` + `argmatch_valid` (gnulib `lib/argmatch.c:141-150`, `156-178`) for
/// the `update_type_string` table of `mv.c:55-58`: the message, then "Valid arguments
/// are:" with one line per accepted value.
///
/// Every name in it goes through gnulib's `quote()` — `‘all’` in a UTF-8 locale and
/// `'all'` under `LC_ALL=C`, which is the environment `mv-review/prompts.py` runs in.
/// The option name and the list were hard-coded with the typographic pair here, so the
/// C locale was a GNU answer this applet did not give (review round 2, FINDING 5c).
/// [`quote_arg`] is what the other applets that build an `xargmatch` message do
/// (`applets/du/src/args.rs:340-368`, `applets/ls/src/args.rs:211-234`).
fn argmatch_msg(bad: &OsStr, ambiguous: bool) -> UsageError {
    let mut m = format!(
        "{kind} argument {bad} for {opt}",
        kind = if ambiguous { "ambiguous" } else { "invalid" },
        bad = quote_name(bad, QuoteStyle::Locale),
        opt = quote_arg("--update"),
    );
    m.push_str("\nValid arguments are:");
    for w in ["all", "none", "older"] {
        m.push_str(format!("\n  - {}", quote_arg(w)).as_str());
    }
    UsageError::new(m)
}

pub fn parse(m: &ArgMatches, ctx: &ParseCtx) -> Result<MvArgs, UsageError> {
    use options::*;
    let ev = events(&ctx.args);

    // Spec card §3 and the note at the top of this file: out of scope, refused rather
    // than half-implemented — in argument order, as GNU's switch would reach them.
    for e in &ev {
        if matches!(
            e.id,
            INTERACTIVE | BACKUP | BACKUP_NO_ARGS | CONTEXT | EXCHANGE | DEBUG | NO_COPY | SUFFIX
        ) {
            return Err(UsageError::unsupported(&e.spelling));
        }
    }

    // `mv.c:379-381`: a second `-t` is `error (EXIT_FAILURE, …)` — no usage line, exit 1.
    // It is diagnosed while the options are read, so it comes before the `-T` checks.
    if 1 < ev.iter().filter(|e| e.id == TARGET_DIRECTORY).count() {
        return Err(UsageError::fatal(
            "multiple target directories specified",
            1,
        ));
    }

    let operands: Vec<OsString> = m
        .get_many::<OsString>(FILES)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();

    // GNU's option loop: `-f`/`-n` set `x.interactive`; `--update=all|none` set it too,
    // but only while it is not already `I_ALWAYS_NO` (`mv.c:395-409`).
    let mut interactive = Interactive::Unspecified;
    let mut update = false;
    for e in &ev {
        match e.id {
            FORCE => interactive = Interactive::Yes,
            NO_CLOBBER => interactive = Interactive::No,
            UPDATE_NO_ARGS => update = true, // `-u`: `x.update = true` (mv.c:391-393)
            UPDATE => {
                let v = e.value.clone().unwrap_or_default();
                if !e.has_value {
                    // a bare `--update`: GNU sees `optarg == nullptr` and sets
                    // `x.update = true` (mv.c:391-393).
                    update = true;
                } else {
                    match update_value(v.as_os_str())? {
                        Some(older) => {
                            // `--update=all` resets `x.interactive` (mv.c:399-403)
                            if interactive != Interactive::No {
                                update = older;
                                if !older {
                                    interactive = Interactive::Unspecified;
                                }
                            }
                        }
                        None => {
                            if interactive != Interactive::No {
                                interactive = Interactive::Skip;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // `mv.c:448-450`: `-n` wins over `-u` in either order.
    if interactive == Interactive::No {
        update = false;
    }

    // `mv.c:403-410`: the missing-operand messages, then `usage (EXIT_FAILURE)`.
    let target_directory = m.get_one::<OsString>(TARGET_DIRECTORY).cloned();
    if operands.len() <= usize::from(target_directory.is_none()) {
        if operands.is_empty() {
            return Err(UsageError::new("missing file operand"));
        }
        return Err(UsageError::new(format!(
            "missing destination file operand after {}",
            quote_name(operands[0].as_os_str(), QuoteStyle::ShellEscapeAlways)
        )));
    }

    // `mv.c:415-425`: with `-T`, `-t` is refused and a third operand is `extra operand`.
    let no_target_directory = m.get_flag(NO_TARGET_DIRECTORY);
    if no_target_directory {
        if target_directory.is_some() {
            return Err(UsageError::fatal(
                "cannot combine --target-directory (-t) and --no-target-directory (-T)",
                1,
            ));
        }
        if 2 < operands.len() {
            return Err(UsageError::new(format!(
                "extra operand {}",
                quote_name(operands[2].as_os_str(), QuoteStyle::ShellEscapeAlways)
            )));
        }
    }

    Ok(MvArgs {
        interactive,
        update,
        target_directory,
        no_target_directory,
        verbose: m.get_flag(VERBOSE),
        strip_trailing_slashes: m.get_flag(STRIP_TRAILING_SLASHES),
        // `ParseCtx::stdin_tty` (api-0.53, as `applets/rm/src/args.rs:109-113` uses it).
        stdin_tty: ctx.stdin_tty,
        operands,
    })
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "mv".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(
            std::iter::once(OsString::from("mv")).chain(args.iter().map(OsString::from)),
        )
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> MvArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// G3 item 1: every in-scope flag, alone, in a cluster, long, with `=`, abbreviated.
    #[test]
    fn the_in_scope_flags() {
        let a = p(&["x", "y"]);
        assert_eq!(a.interactive, Interactive::Unspecified);
        assert!(!a.update && !a.verbose && !a.no_target_directory && !a.strip_trailing_slashes);
        assert_eq!(a.target_directory, None);
        assert_eq!(a.operands, [OsString::from("x"), OsString::from("y")]);

        assert_eq!(p(&["-f", "x", "y"]).interactive, Interactive::Yes);
        assert_eq!(p(&["--force", "x", "y"]).interactive, Interactive::Yes);
        assert_eq!(
            p(&["--for", "x", "y"]).interactive,
            Interactive::Yes,
            "abbrev"
        );
        assert_eq!(p(&["-n", "x", "y"]).interactive, Interactive::No);
        assert_eq!(p(&["--no-clobber", "x", "y"]).interactive, Interactive::No);
        assert_eq!(p(&["--no-clob", "x", "y"]).interactive, Interactive::No);
        let a = p(&["-u", "x", "y"]);
        assert!(a.update, "-u sets x.update");
        assert_eq!(a.interactive, Interactive::Unspecified);
        let a = p(&["--update", "x", "y"]);
        assert!(a.update, "a bare --update is `-u` (mv.c:391-393)");
        assert!(p(&["--update=older", "x", "y"]).update);
        assert!(!p(&["--update=all", "x", "y"]).update);
        assert_eq!(
            p(&["--update=none", "x", "y"]).interactive,
            Interactive::Skip
        );
        assert!(p(&["--up=o", "x", "y"]).update, "prefix of one");
        assert!(p(&["-v", "x", "y"]).verbose);
        assert!(p(&["--verbose", "x", "y"]).verbose);
        assert!(p(&["--verb", "x", "y"]).verbose);
        assert!(p(&["-T", "x", "y"]).no_target_directory);
        assert!(p(&["--no-target-dir", "x", "y"]).no_target_directory);
        assert!(p(&["--strip-trailing-slashes", "x", "y"]).strip_trailing_slashes);
        assert!(p(&["--strip-trail", "x", "y"]).strip_trailing_slashes);
        assert_eq!(
            p(&["-t", "d", "x"]).target_directory.as_deref(),
            Some(OsStr::new("d"))
        );
        assert_eq!(
            p(&["--target-directory=d", "x"])
                .target_directory
                .as_deref(),
            Some(OsStr::new("d"))
        );
        assert_eq!(
            p(&["--target-directory", "d", "x"])
                .target_directory
                .as_deref(),
            Some(OsStr::new("d")),
            "a separate value"
        );
        assert_eq!(
            p(&["-td", "x"]).target_directory.as_deref(),
            Some(OsStr::new("d")),
            "an inline value for a short option"
        );
    }

    #[test]
    fn clusters_and_repeated_options() {
        let a = p(&["-fv", "x", "y"]);
        assert_eq!(a.interactive, Interactive::Yes);
        assert!(a.verbose);
        let a = p(&["-vn", "x", "y"]);
        assert_eq!(a.interactive, Interactive::No);
        assert!(a.verbose);
        let a = p(&["-vu", "x", "y"]);
        assert!(a.verbose && a.update);
        let a = p(&["-un", "x", "y"]);
        assert_eq!(a.interactive, Interactive::No);
        assert!(
            !a.update,
            "-n wins over -u in one cluster too (mv.c:448-450)"
        );
        // a repeated flag is not an error (GNU re-runs the same `case`)
        let a = p(&["-f", "-f", "x", "y"]);
        assert_eq!(a.interactive, Interactive::Yes);
        let a = p(&["-u", "-u", "x", "y"]);
        assert!(a.update);
        // `-t`'s value may look like an option (glibc takes the next word for `t:`)
        assert_eq!(
            p(&["-t", "-f", "x"]).target_directory.as_deref(),
            Some(OsStr::new("-f"))
        );
        assert_eq!(p(&["-t", "-f", "x"]).interactive, Interactive::Unspecified);
    }

    /// GNU: "If you specify more than one of -i, -f, -n, only the final one takes
    /// effect." Same for `--update=all|none` (`mv.c:377-411`).
    #[test]
    fn the_last_of_the_overwrite_options_wins() {
        assert_eq!(p(&["-f", "-n", "x", "y"]).interactive, Interactive::No);
        assert_eq!(p(&["-n", "-f", "x", "y"]).interactive, Interactive::Yes);
        assert_eq!(p(&["-fn", "x", "y"]).interactive, Interactive::No);
        assert_eq!(p(&["-nf", "x", "y"]).interactive, Interactive::Yes);
        assert_eq!(
            p(&["-n", "--update=all", "x", "y"]).interactive,
            Interactive::No,
            "--update=all is ignored while -n is set (mv.c:395)"
        );
        assert_eq!(
            p(&["--update=none", "-f", "x", "y"]).interactive,
            Interactive::Yes
        );
        assert_eq!(
            p(&["-f", "--update=none", "x", "y"]).interactive,
            Interactive::Skip
        );
        // `-n` beats `-u` in either order (mv.c:448-450)
        assert!(!p(&["-n", "-u", "x", "y"]).update);
        assert!(!p(&["-u", "-n", "x", "y"]).update);
        assert!(!p(&["--update=older", "-n", "x", "y"]).update);
        assert_eq!(
            p(&["--update=none", "-n", "x", "y"]).interactive,
            Interactive::No
        );
        assert_eq!(
            p(&["--update=all", "x", "y"]).interactive,
            Interactive::Unspecified
        );
    }

    #[test]
    fn options_after_operands_are_still_options() {
        // GNU's optstring has no `+`, so options may follow the operands.
        let a = p(&["x", "y", "-v"]);
        assert!(a.verbose);
        assert_eq!(a.operands, [OsString::from("x"), OsString::from("y")]);
        let a = p(&["x", "-t", "d"]);
        assert_eq!(a.target_directory.as_deref(), Some(OsStr::new("d")));
        assert_eq!(a.operands, [OsString::from("x")]);
        // `--` ends the options: what follows is an operand
        let a = p(&["--", "-v", "-n"]);
        assert!(!a.verbose);
        assert_eq!(a.operands, [OsString::from("-v"), OsString::from("-n")]);
    }

    #[test]
    fn operand_forms() {
        let a = p(&["one", "two three", "./-x", "f/g"]);
        assert_eq!(a.operands.len(), 4);
        assert_eq!(a.operands[1], OsString::from("two three"));
        // `-` is a file name for mv, not the stage input
        let a = p(&["-", "b"]);
        assert_eq!(a.operands, [OsString::from("-"), OsString::from("b")]);
        let a = p(&["a", "--", "-x"]);
        assert_eq!(a.operands, [OsString::from("a"), OsString::from("-x")]);
        // an empty operand is an operand
        let a = p(&["", "x"]);
        assert_eq!(a.operands, [OsString::from(""), OsString::from("x")]);
    }

    /// `mv.c:403-410`: `missing file operand`, or `missing destination file operand
    /// after X`; both are `usage (EXIT_FAILURE)`, so exit 1 with the Try line.
    #[test]
    fn missing_operands() {
        for args in [&[][..], &["-v"][..], &["-fn"][..], &["--"][..]] {
            assert_eq!(err(args).message, "missing file operand", "{args:?}");
            assert!(err(args).hint);
            assert_eq!(err(args).code, None, "mv's usage exit is USAGE_EXIT (1)");
        }
        for args in [&["x"][..], &["-v", "x"][..], &["-T", "x"][..]] {
            assert_eq!(
                err(args).message,
                "missing destination file operand after 'x'",
                "{args:?}"
            );
            assert!(err(args).hint);
        }
        // with `-t` one operand is enough, so these are the same messages as above
        assert_eq!(err(&["-t", "d"]).message, "missing file operand");
        assert_eq!(
            err(&["-t", "d", "-T"]).message,
            "missing file operand",
            "the missing-operand check comes before the -T checks (mv.c:403)"
        );
        // the operand is quoted as GNU's `quoteaf` does
        assert_eq!(
            err(&["we'ird"]).message,
            "missing destination file operand after \"we'ird\""
        );
    }

    /// `mv.c:415-425`.
    #[test]
    fn target_directory_conflicts() {
        // `cannot combine …` is a `die()`: exit 1, no Try line.
        for args in [
            &["-t", "d", "-T", "x", "y"][..],
            &["-T", "-t", "d", "x", "y"][..],
            &["--target-directory=d", "--no-target-directory", "x", "y"][..],
        ] {
            let e = err(args);
            assert_eq!(
                e.message,
                "cannot combine --target-directory (-t) and --no-target-directory (-T)"
            );
            assert_eq!(e.code, Some(1), "{args:?}");
            assert!(!e.hint, "{args:?}");
        }
        // a second `-t` is diagnosed while the options are read, before the -T check
        let e = err(&["-t", "d", "-T", "-t", "e", "x", "y"]);
        assert_eq!(e.message, "multiple target directories specified");
        assert_eq!(e.code, Some(1));
        assert!(!e.hint);
        // `-T` with a third operand: `extra operand`, then `usage` (exit 1 with the Try line)
        let e = err(&["-T", "a", "b", "c"]);
        assert_eq!(e.message, "extra operand 'c'");
        assert!(e.hint);
        assert_eq!(e.code, None);
        assert_eq!(
            err(&["-T", "a", "b", "c d"]).message,
            "extra operand 'c d'",
            "the *third* operand is named (mv.c:420)"
        );
    }

    /// GNU's `XARGMATCH` messages for the `--update` parameter (gnulib
    /// `lib/xargmatch.c:184-235`), measured with `cargo xtask gnu-run mv`.
    #[test]
    fn update_parameters_are_argmatch() {
        assert!(!p(&["--update=all", "x", "y"]).update);
        assert_eq!(p(&["--update=n", "x", "y"]).interactive, Interactive::Skip);
        assert!(p(&["--update=old", "x", "y"]).update);
        // a bare `--update` is `-u`; `--update=` is the empty *argument*, which is refused
        assert!(p(&["--update", "x", "y"]).update);
        // `--update=o` is *not* ambiguous: only `older` starts with `o` (measured:
        // `cargo xtask gnu-run mv -- --update=o x y` exits 0).
        assert!(p(&["--update=o", "x", "y"]).update);
        for (v, head) in [
            ("bogus", "invalid argument ‘bogus’ for ‘--update’"),
            ("", "ambiguous argument ‘’ for ‘--update’"),
            ("nonsense", "invalid argument ‘nonsense’ for ‘--update’"),
        ] {
            let opt = format!("--update={v}");
            let args = [opt.as_str(), "x", "y"];
            let e = err(&args);
            assert_eq!(
                e.message,
                format!("{head}\nValid arguments are:\n  - ‘all’\n  - ‘none’\n  - ‘older’"),
                "{v:?}"
            );
            assert!(e.hint, "xargmatch_error ends with the Try line");
            assert_eq!(e.code, None);
        }
        // a value that is not UTF-8 is not a parameter: GNU says `invalid argument` and
        // prints the bytes C-escaped. The golden harness passes UTF-8 arguments only
        // (api-0.6), so it is pinned here.
        let mut argv = vec![
            OsString::from("mv"),
            <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"--update=\xff")
                .to_os_string(),
            OsString::from("x"),
            OsString::from("y"),
        ];
        let m = command()
            .try_get_matches_from(argv.clone())
            .expect("clap takes any bytes as the value of --update");
        argv.remove(0);
        let e = parse(
            &m,
            &ParseCtx {
                prog: "mv".into(),
                args: argv,
                ..Default::default()
            },
        )
        .expect_err("not an update parameter");
        assert!(
            e.message.starts_with("invalid argument ") && e.code.is_none(),
            "{}",
            e.message
        );
    }

    /// FINDING 5c of review round 2: the quoting of that refusal follows the run's
    /// locale, as gnulib's `quote()` does. `mv-review/prompts.py` runs every case with
    /// `LC_ALL=C`, where GNU writes `invalid argument 'bogus' for '--update'` and lists
    /// the values as `'all'`, `'none'`, `'older'`; the applet wrote the typographic
    /// pair in both places. `CodesetScope` is the core's way to pin the codeset of
    /// the stage being parsed: `crates/gvnix-applet-api/src/locale.rs:93-115` and the way `applets/sort/src/keys.rs:242` uses it).
    #[test]
    fn the_update_refusal_is_quoted_by_the_locale() {
        use gvnix_applet_api::locale::{Codeset, CodesetScope};
        for (cs, loc, bad, opt, listed) in [
            (
                Codeset::SingleByte,
                "the C locale",
                "'bogus'",
                "'--update'",
                "  - 'all'",
            ),
            (
                Codeset::Utf8,
                "a UTF-8 locale",
                "‘bogus’",
                "‘--update’",
                "  - ‘all’",
            ),
        ] {
            let _scope = CodesetScope::set(cs);
            let e = err(&["--update=bogus", "x", "y"]);
            for want in [bad, opt, listed] {
                assert!(
                    e.message.contains(want),
                    "{}: {} must appear in {}",
                    loc,
                    want,
                    e.message,
                );
            }
        }
    }

    /// The walk of `ctx.args` is glibc-shaped: `-t` takes the next argument, a cluster is
    /// split, `--` ends the options, and the spellings are kept for the messages.
    #[test]
    fn the_walk_is_glibc_shaped() {
        let e = events(&[
            OsString::from("-fv"),
            OsString::from("--update=none"),
            OsString::from("-t"),
            OsString::from("-n"), // the value of -t, not an option
            OsString::from("x"),
            OsString::from("--"),
            OsString::from("-v"), // after `--`: an operand
        ]);
        assert_eq!(
            e.iter()
                .map(|x| (
                    x.id,
                    x.spelling.as_str(),
                    x.has_value,
                    x.value.clone().unwrap_or_default(),
                ))
                .collect::<Vec<_>>(),
            vec![
                ("force", "-f", false, OsString::new()),
                ("verbose", "-v", false, OsString::new()),
                // the value comes with the event: `ArgMatches` would keep only the last
                // of a repeated option (08: every occurrence is validated in order)
                ("update", "--update", true, OsString::from("none")),
                ("target-directory", "-t", false, OsString::from("-n")),
            ]
        );
        // `-bX` and `-uX`: GNU's optstring gives `-b` and `-u` no value, so `X` is
        // another option of the cluster.
        assert_eq!(
            events(&[OsString::from("-bu"), OsString::from("x")])
                .iter()
                .map(|x| x.id)
                .collect::<Vec<_>>(),
            vec!["backup-no-args", "update-no-args"]
        );
        assert_eq!(
            events(&[OsString::from("-tDIR"), OsString::from("x")])
                .iter()
                .map(|x| x.id)
                .collect::<Vec<_>>(),
            vec!["target-directory"]
        );
    }

    /// Two `--update` parameters: GNU runs its switch per occurrence, so the last wins —
    /// and every one of them is validated (measured: `cargo xtask gnu-run mv --
    /// --update=bogus --update=all f1 f2`).
    #[test]
    fn repeated_update_parameters_are_taken_in_order() {
        assert_eq!(
            p(&["--update=none", "--update=all", "x", "y"]).interactive,
            Interactive::Unspecified
        );
        assert_eq!(
            p(&["--update=all", "--update=none", "x", "y"]).interactive,
            Interactive::Skip
        );
        assert_eq!(
            p(&["-v", "--update=n", "--update=a", "x", "y"]).interactive,
            Interactive::Unspecified
        );
        let e = err(&["--update=bogus", "--update=all", "x", "y"]);
        assert!(e.message.starts_with("invalid argument ‘bogus’"), "{e:?}");
        // `-t` twice is the option-loop error, whatever the values are
        let e = err(&["-t", "a", "-t", "b", "x", "y"]);
        assert_eq!(e.message, "multiple target directories specified");
    }

    /// Card §3 and the note at the top of the file: listed in `--help`, refused here.
    #[test]
    fn out_of_scope_options_are_refused() {
        for (args, want) in [
            (vec!["-i", "x", "y"], "-i"),
            (vec!["--interactive", "x", "y"], "--interactive"),
            (vec!["-b", "x", "y"], "-b"),
            (vec!["--backup", "x", "y"], "--backup"),
            (vec!["--backup=numbered", "x", "y"], "--backup"),
            (vec!["-Z", "x", "y"], "-Z"),
            (vec!["--context", "x", "y"], "--context"),
            (vec!["--exchange", "x", "y"], "--exchange"),
            (vec!["--debug", "x", "y"], "--debug"),
            (vec!["--no-copy", "x", "y"], "--no-copy"),
            (vec!["-S", ".bak", "x", "y"], "-S"),
            (vec!["--suffix=.bak", "x", "y"], "--suffix"),
            (vec!["-v", "-i", "x", "y"], "-i"),
        ] {
            let e = err(&args);
            assert_eq!(
                e.message,
                format!("option '{want}' is not supported by gvnix yet"),
                "{args:?}"
            );
            assert!(e.hint, "a usage error keeps the Try line");
        }
    }

    /// The options `--help` lists (G11): every in-scope one, plus the refused ones.
    #[test]
    fn help_lists_every_option() {
        let h = command().render_help().to_string();
        for want in [
            "-f, --force",
            "-n, --no-clobber",
            "-t, --target-directory <DIRECTORY>",
            "-T, --no-target-directory",
            "-u",
            "--update",
            "-v, --verbose",
            "--strip-trailing-slashes",
            "-i, --interactive",
            "-b",
            "--backup",
            "-Z, --context",
            "-S, --suffix <SUFFIX>",
            "--debug",
            "--no-copy",
            "--exchange",
            "--help",
            "--version",
        ] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
    }
}
