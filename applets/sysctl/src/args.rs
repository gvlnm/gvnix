use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2):
//   VARIABLE… — `kernel.ostype`, `kernel/ostype`, or a directory (`kernel`)
//   -a, -A, -X, --all — (the capital letters are accepted aliases, as in procps)
//   -n, --values —
//   -N, --names —
//   -e, --ignore — ignores only *unknown* keys (G12 round 1, measured in 4.0.4)
//   -b, --binary — values with no key and no newline, concatenated
//   -r, --pattern REGEX — extended regex on the names; an invalid regex matches nothing
//   -q, --quiet —
//   --deprecated — include deprecated parameters in the listing (release sweep 12a:
//            procps accepts it; 0.1's -a hides the two keys procps marks deprecated,
//            and the flag lists them too, NOTES.md)
//   --dry-run — claimed (§8): procps' own option, a no-op on reads (job 365, NOTES.md)
//   -h, --help, -V, --version —
//   -d — alias of -h (procps' own help text lists it)
//   -x, -o — do nothing; with no operands and no -a (but at least one argument):
//            `sysctl: no variables specified` + Try, exit 1 (G12 round 2 item 6)

// Out of scope (§3): -w, VARIABLE=VALUE, -p[=FILE], -f[=FILE], --system → exit 1

/// procps-ng 4.0.4 `sysctl` usage text, byte for byte as the reference prints it
/// (`cargo xtask gnu-run sysctl -- -h`, stdout, exit 0; the same text goes to stderr with
/// exit 1 when `sysctl` is called with no operands and no `-a`, measured the same way).
pub const USAGE_TEXT: &str = "\nUsage:\n sysctl [options] [variable[=value] ...]\n\nOptions:\n  -a, --all            display all variables\n  -A                   alias of -a\n  -X                   alias of -a\n      --deprecated     include deprecated parameters to listing\n      --dry-run        Print the key and values but do not write\n  -b, --binary         print value without new line\n  -e, --ignore         ignore unknown variables errors\n  -N, --names          print variable names without values\n  -n, --values         print only values of the given variable(s)\n  -p, --load[=<file>]  read values from file\n  -f                   alias of -p\n      --system         read values from all system directories\n  -r, --pattern <expression>\n                       select setting that match expression\n  -q, --quiet          do not echo variable set\n  -w, --write          enable writing a value to variable\n  -o                   does nothing\n  -x                   does nothing\n  -d                   alias of -h\n\n -h, --help     display this help and exit\n -V, --version  output version information and exit\n\nFor more details see sysctl(8).\n";

/// `sysctl -V` / `--version`: the core's text (08 §2, api-0.137). The first line keeps the
/// reference's shape (`sysctl from gvnix (procps-ng compatible) 4.0.4`) so a script reading
/// the version still works, but it never claims to *be* procps-ng; gvnix's own version is
/// `--gvnix-version`. An applet never hand-writes this (the lint refuses it).
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Sysctl as gvnix_applet_api::AppletImpl>::META)
}

/// §3: writing is out of scope in 0.1; the card fixes this message, exit 1.
pub const SETTING_UNSUPPORTED: &str = "setting parameters is not supported yet";

#[derive(Clone, Debug)]
pub struct SysctlArgs {
    pub help: bool,
    pub version: bool,
    pub variables: Vec<String>,
    pub all: bool,
    pub names: bool,
    pub values: bool,
    pub ignore: bool,
    pub binary: bool,
    pub pattern: Option<String>,
    pub quiet: bool,
    /// `--deprecated`: list the parameters procps marks deprecated (`-a` hides them
    /// otherwise). Job 365 (release sweep 12a): procps accepts the flag; `--de` and
    /// `--d`'s possibilities must include it.
    pub deprecated: bool,
    /// `--dry-run` (claimed, §8): accepted and ignored on reads — procps acts on it only
    /// when writing, and 0.1 refuses every write (NOTES.md, job 365).
    pub dry_run: bool,
    /// Whether the command line carried at least one argument. procps splits the two
    /// no-operand answers on `argc`: a completely empty command line (argc < 2) prints
    /// the whole usage text on stderr (measured: bare `sysctl`), while any argument at
    /// all — a flag getopt consumes, like `-r ostype` or `-x` — leaves no operand and
    /// prints `sysctl: no variables specified` + Try, exit 1 (G12 round 2 item 6).
    pub had_args: bool,
}

pub fn command() -> clap::Command {
    // Long options in procps' `long_options` order (sysctl.c: all, deprecated, dry-run,
    // binary, ignore, names, values, load, system, pattern, quiet, write, help, version):
    // the core's ambiguity messages list them in this order (04 §2), so `--d` says
    // `'--deprecated' '--dry-run'` and `--v` says `'--values' '--version'` (measured in
    // 4.0.4; release sweep 12a).
    clap::Command::new("sysctl")
        .infer_long_args(true)
        // procps' getopt loop accepts a repeated flag without complaint (`sysctl -aa`)
        // and lets the last -r win; clap 4.6 errors on a repeated SetTrue/Set unless
        // self-override is allowed.
        .args_override_self(true)
        .about("Show or modify kernel parameters at runtime")
        // clap's own -h/-V texts differ from procps' — the reference prints, measured
        // with `cargo xtask gnu-run sysctl -- -h` / `-- -V`.
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new("variables")
                .value_name("VARIABLE[=VALUE]")
                .num_args(0..)
                .action(ArgAction::Append),
        )
        .arg(
            Arg::new("all")
                .short('a')
                // -A and -X are procps' case-sensitive aliases of -a (measured: `-A -r x`
                // lists; they are NOT distinct options in getopt's table either).
                .visible_short_aliases(['A', 'X'])
                .long("all")
                .action(ArgAction::SetTrue)
                .help("display all variables"),
        )
        .arg(
            Arg::new("deprecated")
                .long("deprecated")
                .action(ArgAction::SetTrue)
                .help("include deprecated parameters to listing"),
        )
        .arg(
            // Claimed (§8, lib.rs): procps' own `--dry-run`. The core reserves the exact
            // name; claiming leaves `--dry-run` and its abbreviations (`--dr`, job 365)
            // to the applet, which ignores it on reads.
            Arg::new("dry_run")
                .long("dry-run")
                .action(ArgAction::SetTrue)
                .help("Print the key and values but do not write"),
        )
        .arg(
            Arg::new("binary")
                .short('b')
                .long("binary")
                .action(ArgAction::SetTrue)
                .help("print value without new line"),
        )
        .arg(
            Arg::new("ignore")
                .short('e')
                .long("ignore")
                .action(ArgAction::SetTrue)
                .help("ignore unknown variables errors"),
        )
        .arg(
            Arg::new("names")
                .short('N')
                .long("names")
                .action(ArgAction::SetTrue)
                .help("print variable names without values"),
        )
        .arg(
            Arg::new("values")
                .short('n')
                .long("values")
                .action(ArgAction::SetTrue)
                .help("print only values of the given variable(s)"),
        )
        .arg(
            // procps' long name is `--load[=FILE]` (its help text, and the review):
            // the file is optional, so `-p` alone parses here and parse() refuses it (§3).
            Arg::new("load")
                .short('p')
                .long("load")
                .value_name("FILE")
                .num_args(0..=1)
                .default_missing_value("")
                .action(ArgAction::Set)
                .help("read values from file (not supported)"),
        )
        .arg(
            Arg::new("config")
                .short('f')
                .value_name("FILE")
                .num_args(0..=1)
                .default_missing_value("")
                .action(ArgAction::Set)
                .help("alias of -p (not supported)"),
        )
        .arg(
            Arg::new("system")
                .long("system")
                .action(ArgAction::SetTrue)
                .help("read values from all system directories (not supported)"),
        )
        .arg(
            Arg::new("pattern")
                .short('r')
                .long("pattern")
                .value_name("REGEX")
                .action(ArgAction::Set)
                .help("select setting that match expression"),
        )
        .arg(
            Arg::new("quiet")
                .short('q')
                .long("quiet")
                .action(ArgAction::SetTrue)
                .help("do not echo variable set"),
        )
        // Out of scope flags (§3): kept in command() so --help lists them,
        // parse() returns UsageError::unsupported
        .arg(
            Arg::new("write")
                .short('w')
                .action(ArgAction::SetTrue)
                .help("write a value to variable (not supported)"),
        )
        .arg(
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
        // -d is procps' alias of -h (its help text says so; measured: `-d` anywhere
        // prints the help, exit 0).
        .arg(
            Arg::new("helpd")
                .short('d')
                .action(ArgAction::SetTrue)
                .help("alias of -h"),
        )
        // procps' own no-op flags: `-x` and `-o` do nothing (its help text lists them).
        .arg(
            Arg::new("noop_o")
                .short('o')
                .action(ArgAction::SetTrue)
                .help("does nothing"),
        )
        .arg(
            Arg::new("noop_x")
                .short('x')
                .action(ArgAction::SetTrue)
                .help("does nothing"),
        )
}

/// Whether the command line carried at least one argument: something clap matched on
/// the line itself, not a flag left at its default (`false`). This is procps' `argc`
/// test after the getopt loop, used for the two no-operand answers (G12 round 2 item 6).
fn any_arg(m: &clap::ArgMatches) -> bool {
    m.ids().any(|id| {
        !matches!(
            m.value_source(id.as_str()),
            None | Some(clap::parser::ValueSource::DefaultValue)
        )
    })
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<SysctlArgs, UsageError> {
    // -h / -d / -V win over everything, matching procps' getopt loop (measured:
    // `-d kernel.ostype`, `-x -d` and `-d -q x` all print the help, exit 0).
    if m.get_flag("help") || m.get_flag("helpd") || m.get_flag("version") {
        return Ok(SysctlArgs {
            help: m.get_flag("help") || m.get_flag("helpd"),
            version: m.get_flag("version"),
            variables: Vec::new(),
            all: false,
            names: false,
            values: false,
            ignore: false,
            binary: false,
            pattern: None,
            quiet: false,
            deprecated: false,
            dry_run: false,
            had_args: any_arg(m),
        });
    }

    // §3: writing is out of scope in 0.1. Card text, measured in procps 4.0.4:
    // `sysctl: setting parameters is not supported yet`, exit 1. `fatal` gives the
    // `<prog>: ` prefix and no "Try" line.
    if m.get_flag("write") {
        return Err(UsageError::fatal(SETTING_UNSUPPORTED, 1));
    }
    // -p/--load[=FILE] and -f[=FILE]: the file is optional in procps, so all four forms
    // parse; the card (§3) fixes one refusal for writing.
    if m.value_source("load").is_some() || m.value_source("config").is_some() {
        return Err(UsageError::fatal(SETTING_UNSUPPORTED, 1));
    }
    if m.get_flag("system") {
        return Err(UsageError::fatal(SETTING_UNSUPPORTED, 1));
    }

    // Check for VARIABLE=VALUE assignments (out of scope)
    let variables: Vec<String> = m
        .get_many::<String>("variables")
        .map(|v| v.cloned().collect())
        .unwrap_or_default();

    for v in &variables {
        if v.contains('=') {
            return Err(UsageError::fatal(SETTING_UNSUPPORTED, 1));
        }
    }

    let all = m.get_flag("all");
    let names = m.get_flag("names");
    let quiet = m.get_flag("quiet");

    // -N and -q cannot coexist (unless -a is used) — procps' own check after the getopt
    // loop (measured: the message, the Try line, exit 1). Not an option-table error: the
    // Try line stays on stderr (api-0.146 moves only the option table's errors), so the
    // message carries it and no second line follows (`fatal`'s hint is false).
    if names && quiet && !all {
        return Err(UsageError::fatal(
            "options -N and -q cannot coexist\nTry `sysctl --help' for more information.",
            1,
        ));
    }

    let pattern = m.get_one::<String>("pattern").cloned();

    Ok(SysctlArgs {
        help: false,
        version: false,
        variables,
        all,
        names,
        values: m.get_flag("values"),
        ignore: m.get_flag("ignore"),
        binary: m.get_flag("binary"),
        pattern,
        quiet,
        deprecated: m.get_flag("deprecated"),
        dry_run: m.get_flag("dry_run"),
        // Any argument at all: a flag, an operand, anything clap saw on the line.
        had_args: any_arg(m),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_defaults() {
        let m = command().try_get_matches_from(["sysctl"]).unwrap();
        let a = parse(&m, &ParseCtx::default()).unwrap();
        assert!(!a.all);
        assert!(!a.names);
        assert!(!a.values);
        assert!(a.variables.is_empty());
    }

    #[test]
    fn parse_all_flag() {
        let m = command().try_get_matches_from(["sysctl", "-a"]).unwrap();
        let a = parse(&m, &ParseCtx::default()).unwrap();
        assert!(a.all);
    }

    #[test]
    fn parse_variables() {
        let m = command()
            .try_get_matches_from(["sysctl", "kernel.ostype"])
            .unwrap();
        let a = parse(&m, &ParseCtx::default()).unwrap();
        assert_eq!(a.variables, vec!["kernel.ostype"]);
    }

    #[test]
    fn parse_write_unsupported() {
        let m = command().try_get_matches_from(["sysctl", "-w"]).unwrap();
        assert!(parse(&m, &ParseCtx::default()).is_err());
    }

    #[test]
    fn parse_names_quiet_conflict() {
        let m = command()
            .try_get_matches_from(["sysctl", "-N", "-q", "kernel.ostype"])
            .unwrap();
        let err = parse(&m, &ParseCtx::default()).unwrap_err();
        assert!(err.to_string().contains("cannot coexist"));
    }

    #[test]
    fn parse_pattern() {
        let m = command()
            .try_get_matches_from(["sysctl", "-r", "^kernel"])
            .unwrap();
        let a = parse(&m, &ParseCtx::default()).unwrap();
        assert_eq!(a.pattern, Some("^kernel".to_string()));
    }

    // G12 round 1: procps accepts -A and -X as aliases of -a and lists them in its help.
    #[test]
    fn parse_all_aliases() {
        for flag in ["-A", "-X", "-A -X"] {
            let argv: Vec<String> = std::iter::once("sysctl".to_string())
                .chain(flag.split(' ').map(|s| s.to_string()))
                .collect();
            let m = command().try_get_matches_from(argv).unwrap();
            assert!(parse(&m, &ParseCtx::default()).unwrap().all, "{flag}");
        }
    }

    /// procps: `-d` is an alias of -h, whatever follows it (measured: `-d -q kernel.ostype`,
    /// `-x -d`, `-d -s` all print the help, exit 0).
    #[test]
    fn parse_d_is_help() {
        for argv in [
            &["-d"][..],
            &["-d", "kernel.ostype"][..],
            &["-x", "-d"][..],
            &["-d", "-q", "kernel.ostype"][..],
        ] {
            let full: Vec<String> = std::iter::once("sysctl".to_string())
                .chain(argv.iter().map(|s| (*s).to_string()))
                .collect();
            let m = command().try_get_matches_from(full).unwrap();
            let a = parse(&m, &ParseCtx::default()).unwrap();
            assert!(a.help, "{argv:?}");
            assert!(a.variables.is_empty(), "{argv:?}");
        }
    }

    /// procps' help lists `-x` and `-o` as doing nothing; alone they reach the
    /// `no variables specified` refusal in run() (measured: exit 1, two lines on stderr).
    /// A completely empty command line is the other answer (the usage text), so parse
    /// records whether any argument was given at all (G12 round 2 item 6).

    #[test]
    fn parse_noop_flags() {
        for flag in ["-x", "-o"] {
            let m = command().try_get_matches_from(["sysctl", flag]).unwrap();
            let a = parse(&m, &ParseCtx::default()).unwrap();
            assert!(a.had_args, "{flag}");
            assert!(a.variables.is_empty());
        }
        let m = command().try_get_matches_from(["sysctl"]).unwrap();
        assert!(!parse(&m, &ParseCtx::default()).unwrap().had_args);
        let m = command()
            .try_get_matches_from(["sysctl", "-r", "ostype"])
            .unwrap();
        assert!(parse(&m, &ParseCtx::default()).unwrap().had_args);
    }

    /// §3: `-p`/`-f` take an optional file (procps' `--load[=FILE]`), so every form
    /// parses and is refused by the card's message, not by clap's "requires an argument".
    #[test]
    fn parse_load_forms_refused() {
        for argv in [
            &["-p"][..],
            &["-p", "/etc/sysctl.conf"][..],
            &["--load"][..],
            &["--load=/etc/sysctl.conf"][..],
            &["-f"][..],
            &["-f", "/etc/sysctl.conf"][..],
        ] {
            let full: Vec<String> = std::iter::once("sysctl".to_string())
                .chain(argv.iter().map(|s| (*s).to_string()))
                .collect();
            let m = command().try_get_matches_from(full).unwrap();
            let err = parse(&m, &ParseCtx::default()).unwrap_err();
            assert_eq!(err.to_string(), SETTING_UNSUPPORTED, "{argv:?}");
            assert_eq!(err.code, Some(1), "{argv:?}");
        }
    }

    /// Job 365 (release sweep 12a): `--deprecated` and `--dry-run` are procps' options
    /// and must resolve in every unique abbreviation (`--de`, `--dr`, `--dry`, …); both
    /// are no-ops on reads (NOTES.md).
    #[test]
    fn parse_deprecated_and_dry_run() {
        let m = command()
            .try_get_matches_from(["sysctl", "--de", "-r", "^vm", "kernel.ostype"])
            .unwrap();
        let a = parse(&m, &ParseCtx::default()).unwrap();
        assert!(a.deprecated, "--de");
        assert_eq!(a.pattern.as_deref(), Some("^vm"));
        for flag in ["--dry-run", "--dr", "--dry"] {
            let m = command()
                .try_get_matches_from(["sysctl", flag, "kernel.ostype"])
                .unwrap();
            let a = parse(&m, &ParseCtx::default()).unwrap();
            assert!(a.dry_run, "{flag}");
            assert_eq!(a.variables, vec!["kernel.ostype"], "{flag}");
        }
    }

    /// Job 365: the ambiguity possibilities list the options in procps' `long_options`
    /// order — `--d`: `'--deprecated' '--dry-run'`; `--v`: `'--values' '--version'`
    /// (measured in 4.0.4). The core renders them from the declaration order.
    #[test]
    fn ambiguity_possibilities_are_in_glibc_order() {
        let table = gvnix_applet_api::getopt::OptTable::new(&command());
        let d = table.lookup_long("d");
        let gvnix_applet_api::getopt::LongMatch::Ambiguous(d) = d else {
            panic!("--d must be ambiguous: {d:?}");
        };
        assert_eq!(d, vec!["deprecated", "dry-run"], "--d");
        let v = table.lookup_long("v");
        let gvnix_applet_api::getopt::LongMatch::Ambiguous(v) = v else {
            panic!("--v must be ambiguous: {v:?}");
        };
        assert_eq!(v, vec!["values", "version"], "--v");
        // and the unique abbreviations resolve
        for (a, full) in [("de", "deprecated"), ("dr", "dry-run"), ("du", "")].iter() {
            match table.lookup_long(a) {
                gvnix_applet_api::getopt::LongMatch::Found(n, _) => {
                    assert_eq!(&n, full, "{a}");
                }
                other if full.is_empty() => {
                    assert!(
                        matches!(other, gvnix_applet_api::getopt::LongMatch::None),
                        "{a}: {other:?}"
                    );
                }
                other => panic!("{a}: {other:?}"),
            }
        }
    }
}
