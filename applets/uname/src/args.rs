use crate::schema::Field;
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()` (08 §1.1
// approach 3), with three documented adaptations: the long options are declared in GNU 9.4
// `uname.c`'s `long_options` order (04 §2: the core's ambiguity messages list possibilities
// in that order), `-A/--all-labeled` is dropped (it is not a GNU 9.4 option — GNU answers
// `invalid option -- 'A'`), and `--help`/`--version` are declared as long-only flags
// because GNU rejects `-h`/`-V`. GNU's table, for reference:
//
//   all, kernel-name, sysname (obsolescent), nodename, kernel-release, release
//   (obsolescent), kernel-version, machine, processor, hardware-platform,
//   operating-system, help, version
//
// The obsolescent aliases are kept as hidden clap aliases, exactly as upstream has them:
// GNU accepts `--sysname` and `--release`, and they take part in prefix matching.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnameOptions {
    pub all: bool,
    pub kernel_name: bool,
    pub nodename: bool,
    pub kernel_release: bool,
    pub kernel_version: bool,
    pub machine: bool,
    pub processor: bool,
    pub hardware_platform: bool,
    pub operating_system: bool,
}

impl UnameOptions {
    /// upstream: src/uu/uname `UNameOutput::new` — "no option at all" means `-s`.
    pub fn none(&self) -> bool {
        !(self.all
            || self.kernel_name
            || self.nodename
            || self.kernel_release
            || self.kernel_version
            || self.machine
            || self.processor
            || self.hardware_platform
            || self.operating_system)
    }

    /// Whether field `f` is printed (upstream's per-field `opts.x || opts.all || none`
    /// expression; the `none` case only ever applies to `kernel_name`, as in GNU).
    pub fn wants(&self, f: &Field) -> bool {
        (f.opt)(self) || self.all || (self.none() && f.id == crate::schema::UNAME::KERNEL_NAME)
    }
}

/// What a `--help`/`--version` option asks for (glibc prints it inside the option loop and
/// exits, so it wins over an extra operand and over anything after it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct UnameArgs {
    pub opts: UnameOptions,
    pub display: Option<Display>,
}

// upstream: src/uu/uname/src/uname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`mod options`)
mod options {
    pub const ALL: &str = "all";
    pub const KERNEL_NAME: &str = "kernel-name";
    pub const NODENAME: &str = "nodename";
    pub const KERNEL_RELEASE: &str = "kernel-release";
    pub const KERNEL_VERSION: &str = "kernel-version";
    pub const MACHINE: &str = "machine";
    pub const PROCESSOR: &str = "processor";
    pub const HARDWARE_PLATFORM: &str = "hardware-platform";
    pub const OS: &str = "operating-system";
    pub const OPERAND: &str = "operand";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// A `SetTrue` flag in GNU's wording.
fn flag(id: &'static str, short: char, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help)
}

// upstream: src/uu/uname/src/uname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: GNU's `long_options` order instead of upstream's declaration order, GNU's English
// help text instead of `uucore::translate!`, `-A/--all-labeled` removed (not in GNU 9.4),
// `-p`/`-i` not `.hide(true)` (they are in scope and GNU lists them in `--help`), and
// clap's automatic `-h`/`-V` replaced by long-only `--help`/`--version` (GNU answers
// `invalid option -- 'h'`). Kept: `infer_long_args(true)`, the option names, the
// obsolescent `sysname`/`release` aliases, and the help text of every option.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("uname")
        .about("Print certain system information. With no OPTION, same as -s.")
        .override_usage("uname [OPTION]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(flag(
            ALL,
            'a',
            ALL,
            "print all information, in the following order, except omit -p and -i if unknown",
        ))
        .arg(
            flag(KERNEL_NAME, 's', KERNEL_NAME, "print the kernel name").alias("sysname"), // obsolescent, as in GNU and upstream
        )
        .arg(flag(
            NODENAME,
            'n',
            NODENAME,
            "print the network node hostname",
        ))
        .arg(
            flag(
                KERNEL_RELEASE,
                'r',
                KERNEL_RELEASE,
                "print the kernel release",
            )
            .alias("release"), // obsolescent, as in GNU and upstream
        )
        .arg(flag(
            KERNEL_VERSION,
            'v',
            KERNEL_VERSION,
            "print the kernel version",
        ))
        .arg(flag(
            MACHINE,
            'm',
            MACHINE,
            "print the machine hardware name",
        ))
        .arg(flag(
            PROCESSOR,
            'p',
            PROCESSOR,
            "print the processor type (non-portable)",
        ))
        .arg(flag(
            HARDWARE_PLATFORM,
            'i',
            HARDWARE_PLATFORM,
            "print the hardware platform (non-portable)",
        ))
        .arg(flag(OS, 'o', OS, "print the operating system"))
        .arg(
            Arg::new(OPERAND)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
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
}

/// The text of `uname --help` (stdout, exit 0). G11 asks for every in-scope option to be
/// listed; the wording follows GNU's option rows.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `uname --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `echo`, `sleep` and `dirname` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Uname as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/uname/src/uname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`'s
// `Options` mapping), adapted: the same flag ids and `get_flag` reads; plus GNU 9.4's own
// operand check, which upstream does not have (`extra operand ‘x’`, exit 1 — verified with
// `cargo xtask gnu-run uname -- x`).
pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<UnameArgs, UsageError> {
    use options::*;
    // glibc prints `--help`/`--version` from inside the option loop and exits, before it
    // looks at the operands (api-0.4 puts that order in the core).
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(UnameArgs {
            opts: UnameOptions::default(),
            display: Some(d),
        });
    }
    // Every option error was reported by the core before clap ran (04 §2). What is left is
    // GNU's operand check, `decode_switches`:
    //     if (argc != optind) { error (0,0,"extra operand %s", quote (argv[optind])); usage (EXIT_FAILURE); }
    // GNU names only the first extra operand and stops.
    if let Some(extra) = m.get_many::<OsString>(OPERAND).and_then(|mut v| v.next()) {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(extra, QuoteStyle::Locale)
        )));
    }
    let on = |id: &str| m.get_flag(id);
    Ok(UnameArgs {
        opts: UnameOptions {
            all: on(ALL),
            kernel_name: on(KERNEL_NAME),
            nodename: on(NODENAME),
            kernel_release: on(KERNEL_RELEASE),
            kernel_version: on(KERNEL_VERSION),
            machine: on(MACHINE),
            processor: on(PROCESSOR),
            hardware_platform: on(HARDWARE_PLATFORM),
            operating_system: on(OS),
        },
        display: None,
    })
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8). `parse()` does
/// not read them: every option in what it is given is already validated. The tests build a
/// `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "uname".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` for a vector it accepts — its own check, then
/// clap (04 §2). Vectors the core *rejects* are not reachable this way, so the usage errors
/// they produce are tested through `gvnix_applet_api::testing::run`, which runs the check.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("uname").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::ORDER;

    const ALL_NAMES: [&str; 8] = [
        "kernel_name",
        "nodename",
        "kernel_release",
        "kernel_version",
        "machine",
        "processor",
        "hardware_platform",
        "operating_system",
    ];

    fn o(args: &[&str]) -> UnameOptions {
        parse(&matches_for(args), &ctx_for(args))
            .expect("parse")
            .opts
    }

    fn p(args: &[&str]) -> UnameArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    /// The fields these arguments select, in GNU's print order.
    fn selected(args: &[&str]) -> Vec<&'static str> {
        crate::schema::selected(&o(args))
            .into_iter()
            .map(|f| f.name)
            .collect()
    }

    /// The default: upstream's `none` rule, which is GNU's "With no OPTION, same as -s".
    #[test]
    fn no_option_means_the_kernel_name() {
        for args in [&[][..], &["--"][..]] {
            let a = o(args);
            assert!(a.none(), "{args:?}");
            assert_eq!(selected(args), ["kernel_name"], "{args:?}");
            for f in &ORDER[1..] {
                assert!(!a.wants(f), "{} must not be printed", f.name);
            }
        }
    }

    /// G3 item 1: every in-scope flag of spec card §2, in its short and long spelling.
    #[test]
    fn every_in_scope_flag_selects_its_own_field() {
        for (arg, field) in [
            ("-s", "kernel_name"),
            ("--kernel-name", "kernel_name"),
            ("--sysname", "kernel_name"),
            ("-n", "nodename"),
            ("--nodename", "nodename"),
            ("-r", "kernel_release"),
            ("--kernel-release", "kernel_release"),
            ("--release", "kernel_release"),
            ("-v", "kernel_version"),
            ("--kernel-version", "kernel_version"),
            ("-m", "machine"),
            ("--machine", "machine"),
            ("-p", "processor"),
            ("--processor", "processor"),
            ("-i", "hardware_platform"),
            ("--hardware-platform", "hardware_platform"),
            ("-o", "operating_system"),
            ("--operating-system", "operating_system"),
        ] {
            assert!(!o(&[arg]).none(), "{arg} is an option");
            assert_eq!(selected(&[arg]), [field], "{arg}");
        }
    }

    /// Spec card §4.1: `-a` activates all fields, in the schema order.
    #[test]
    fn all_selects_every_field() {
        for arg in ["-a", "--all", "--a"] {
            assert_eq!(selected(&[arg]), ALL_NAMES, "{arg}");
        }
    }

    /// Flags combine in one cluster and add up; the order they were given in does not
    /// matter (spec card §7 pitfall 1).
    #[test]
    fn combined_and_repeated_flags_add_up() {
        for args in [
            &["-mrs"][..],
            &["-m", "-r", "-s"],
            &["-rsm"],
            &["-s", "-m", "-r"],
            &["-s", "--machine", "-r"],
        ] {
            assert_eq!(
                selected(args),
                ["kernel_name", "kernel_release", "machine"],
                "{args:?}"
            );
        }
        assert_eq!(
            selected(&["-s", "-s", "-n"]),
            ["kernel_name", "nodename"],
            "repeats are fine"
        );
        // GNU: `-a` sets every bit of the mask, so `-a -p` is still "all"
        assert_eq!(selected(&["-a", "-p"]), ALL_NAMES);
        assert_eq!(selected(&["-p", "-a"]), ALL_NAMES);
    }

    /// Long-option abbreviation is GNU's (clap `infer_long_args`), and the obsolescent
    /// aliases `--sysname`/`--release` take part in it exactly as in GNU's table.
    #[test]
    fn long_options_are_abbreviated_as_gnu_allows() {
        // (argument, the fields it selects) — every row was checked with
        // `cargo xtask gnu-run uname -- <argument>`.
        for (arg, want) in [
            ("--s", &["kernel_name"][..]),
            ("--sys", &["kernel_name"]),
            ("--sysname", &["kernel_name"]),
            ("--n", &["nodename"]),
            ("--nodename", &["nodename"]),
            ("--r", &["kernel_release"]),
            ("--re", &["kernel_release"]),
            ("--release", &["kernel_release"]),
            ("--m", &["machine"]),
            ("--ma", &["machine"]),
            ("--p", &["processor"]),
            ("--proc", &["processor"]),
            ("--ha", &["hardware_platform"]),
            ("--hardware", &["hardware_platform"]),
            ("--hardware-platform", &["hardware_platform"]),
            ("--o", &["operating_system"]),
            ("--operating", &["operating_system"]),
            ("--a", &ALL_NAMES),
            ("--all", &ALL_NAMES),
        ] {
            assert_eq!(selected(&[arg]), want, "{arg}");
        }
    }

    /// Prefixes that match several options are ambiguous in GNU, and the core's glibc model
    /// prints GNU's wording (04 §2) — the golden `uname-err-*` cases pin the text. Here we
    /// only assert that our declaration order makes those prefixes ambiguous at all, which
    /// is what a wrong order would silently change.
    #[test]
    fn ambiguous_prefixes_are_left_to_the_core() {
        for prefix in ["--k", "--h"] {
            assert!(
                command().try_get_matches_from(["uname", prefix]).is_err(),
                "{prefix} must be ambiguous, as in GNU"
            );
        }
        // `--v` is not ambiguous (only `version` starts with v), and `--i` matches nothing
        // (`hardware-platform` does not start with i) — both are GNU's answer.
        assert_eq!(p(&["--v"]).display, Some(Display::Version));
        assert!(
            command().try_get_matches_from(["uname", "--i"]).is_err(),
            "--i matches no long option of GNU's"
        );
    }

    /// GNU 9.4 answers `extra operand ‘x’` for any operand, quoting it in the locale style.
    #[test]
    fn operands_are_rejected_like_gnu() {
        for (args, want) in [
            (vec!["x"], "extra operand ‘x’"),
            (vec!["-a", "x"], "extra operand ‘x’"),
            (vec!["--", "-a"], "extra operand ‘-a’"),
            (vec!["x", "y"], "extra operand ‘x’"),
            (vec!["-"], "extra operand ‘-’"),
            (vec!["a b"], "extra operand ‘a b’"),
        ] {
            let e = parse(&matches_for(&args), &ctx_for(&args)).expect_err("usage error");
            assert_eq!(e.message, want, "{args:?}");
        }
    }

    /// Invalid flags never reach `parse()`: the core's glibc model reports them with GNU's
    /// wording. These vectors are asserted through a full run in `run.rs` and in the golden
    /// `uname-err-*` cases; here it is enough that clap itself refuses them.
    #[test]
    fn invalid_flags_are_rejected_before_parse() {
        for args in [
            "-x",
            "-A",
            "-h",
            "-V",
            "--definitely-invalid",
            "--i",
            "--kernel-name=x",
            "--all=",
        ] {
            assert!(
                command().try_get_matches_from(["uname", args]).is_err(),
                "{args} must be rejected"
            );
        }
    }

    /// `--help`/`--version` end option processing and are printed by `run()` (04 §2).
    #[test]
    fn help_and_version_are_reported_to_run() {
        for f in ["--help", "--he"] {
            assert_eq!(p(&[f]).display, Some(Display::Help), "{f}");
        }
        for f in ["--version", "--ver", "--v"] {
            assert_eq!(p(&[f]).display, Some(Display::Version), "{f}");
        }
        // glibc has printed and exited, so an operand after it does not matter
        assert_eq!(p(&["x", "--help"]).display, Some(Display::Help));
        // `-h` and `-V` are not options of GNU uname: they are the core's usage errors
        for f in ["-h", "-V"] {
            assert!(
                command().try_get_matches_from(["uname", f]).is_err(),
                "{f} is not an option"
            );
        }
    }

    /// `--help` must list every in-scope option (G11).
    #[test]
    fn help_text_lists_the_in_scope_options() {
        let h = help_text();
        for o in [
            "-a",
            "--all",
            "-s",
            "--kernel-name",
            "-n",
            "--nodename",
            "-r",
            "--kernel-release",
            "-v",
            "--kernel-version",
            "-m",
            "--machine",
            "-p",
            "--processor",
            "-i",
            "--hardware-platform",
            "-o",
            "--operating-system",
            "--help",
            "--version",
        ] {
            assert!(h.contains(o), "{o} missing from --help:\n{h}");
        }
        assert!(
            h.contains("system information"),
            "--help must say what the applet does:\n{h}"
        );
    }

    #[test]
    fn version_text_names_the_applet_and_version() {
        assert!(version_text().starts_with(&String::from(
            "uname (gvnix, GNU coreutils compatible) 9.4\n"
        )));
    }
}
