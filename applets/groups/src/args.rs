use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2), as GNU 9.4 `src/groups.c` reads them:
//   USERNAME…        whose groups to print; none is the current process
//                    (`groups.c:99-131`)
//   --help           GNU's text (`GETOPT_HELP_OPTION_DECL`, `groups.c:41`)
//   --version        GNU's text (`GETOPT_VERSION_OPTION_DECL`, `groups.c:42`)
// Card §3: none — every GNU option for this command is in scope, and GNU has no other
// ones: its optstring is `""` (`groups.c:87`) and its `long_options` are help and version
// only, so any other option is glibc's `invalid option` and then `usage(EXIT_FAILURE)`.
//
// `command()` starts from upstream's `uu_app()` (`src/uu/groups/src/groups.rs:71-84`,
// 08 §1.1 approach 3): the same one positional (`USERNAME`, `Append`), `infer_long_args(true)`.
// It differs where the reference does, each item in UPSTREAM.md:
//   * upstream's clap-generated `-h`/`-V` are off: GNU's optstring has no `h` or `V`
//     (measured: `groups -h` → `invalid option -- 'h'`), and `--help`/`--version` are its
//     long-only `GETOPT_HELP_OPTION_DECL`/`GETOPT_VERSION_OPTION_DECL` (`groups.c:82-83`).
//   * the description is GNU's `usage()` text (`groups.c:52-57`), not upstream's translation.
//   * upstream's `value_hint(ValueHint::Username)` is dropped: it is a shell-completion
//     hint, not a parse rule.
//   * the operand is `.hide(true)`: GNU's `--help` has no `Arguments:` section (measured
//     in the reference image), and the usage line still names `[USERNAME]…` — as `hostid`,
//     `nproc` and `uname` do the same.
//
// The operands are one positional without `allow_hyphen_values`, so the core's glibc model
// still checks the options after an operand — GNU permutes (`groups.c:87`, glibc
// `getopt_long`), and `groups root -x` is `invalid option -- 'x'` (measured).
//
// There is **no** numeric or `+`-prefixed operand parsing here, which `id` has: GNU's
// `groups` calls `getpwnam (argv[optind])` directly (`groups.c:113`), so `groups 1000`
// looks for a user *named* `1000` and finds none. Measured, and pinned by the gnu-diff
// rows `["1000"]`, `["+0"]`, `[" 1000"]`.

/// The operand id, as in upstream `src/uu/groups/src/groups.rs` (`mod options`).
mod options {
    pub const USERS: &str = "USERNAME";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

#[derive(Clone, Debug)]
pub struct GroupsArgs {
    /// The USERNAME operands, in the order given (`groups.c:110-130`).
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("groups")
        .version(<crate::Groups as AppletImpl>::META.version)
        .about(
            "Print group memberships for each USERNAME or, if no USERNAME is specified, for\n\
             the current process (which may differ if the groups database has changed).",
        )
        .override_usage("groups [OPTION]... [USERNAME]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // a repeated flag is one flag; there are no flags but these two, and both end the
        // run where glibc's caller exits at the first one
        .args_override_self(true)
        .infer_long_args(true)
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
            Arg::new(USERS)
                .hide(true)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_name(USERS)
                .value_parser(value_parser!(OsString)),
        )
}

pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<GroupsArgs, UsageError> {
    use options::USERS;
    Ok(GroupsArgs {
        operands: m
            .get_many::<OsString>(USERS)
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
    })
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "groups".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("groups").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

/// Arguments → [`GroupsArgs`], for the tests of the other modules.
#[cfg(test)]
pub(crate) fn parse_args(args: &[&str]) -> GroupsArgs {
    parse(&matches_for(args), &ctx_for(args)).expect("parse")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> GroupsArgs {
        parse_args(args)
    }

    /// G3 item 1: the in-scope surface is the operands; `--help`/`--version` end the run
    /// in the core (G0), so `parse` only ever sees the operands.
    #[test]
    fn the_in_scope_surface() {
        let a = p(&[]);
        assert!(a.operands.is_empty());
        assert!(p(&["--"]).operands.is_empty(), "`--` ends the options");
        let a = p(&["--", "root"]);
        assert_eq!(a.operands, [OsString::from("root")]);
    }

    #[test]
    fn operands_in_order() {
        let a = p(&["root", "1000", "no such user", "-"]);
        assert_eq!(
            a.operands,
            [
                OsString::from("root"),
                OsString::from("1000"),
                OsString::from("no such user"),
                OsString::from("-"),
            ],
            "`-` is a user named `-`, not the stage input"
        );
        // `--` ends the options; what follows is operands
        let a = p(&["--", "-u", "root"]);
        assert_eq!(a.operands, [OsString::from("-u"), OsString::from("root")]);
        // a repeated operand is two operands: they are users, not flags
        let a = p(&["root", "root"]);
        assert_eq!(a.operands.len(), 2);
    }

    /// Every number form is an operand like any other — `groups` has no numeric parsing
    /// (`groups.c:113` is `getpwnam`), so nothing is validated here.
    #[test]
    fn numeric_operands_are_plain_names() {
        assert_eq!(p(&["1000"]).operands, [OsString::from("1000")]);
        assert_eq!(p(&["+0"]).operands, [OsString::from("+0")]);
        assert_eq!(p(&["0x10"]).operands, [OsString::from("0x10")]);
        assert_eq!(p(&["18446744073709551616"]).operands.len(), 1);
    }

    #[test]
    fn an_operand_with_bytes_that_are_not_utf8() {
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        let os = b"us\xffer".to_os_str().expect("os bytes").to_os_string();
        let m = command()
            .try_get_matches_from(["groups".as_ref(), os.as_os_str()])
            .expect("clap takes any bytes as an operand");
        let a = parse(&m, &ctx_for(&[])).expect("parse");
        assert_eq!(a.operands, [os]);
    }

    /// The options `--help` lists (G11): the two GNU long options, the operands in the
    /// usage line, and no `Arguments:` section — GNU's help has none (measured).
    #[test]
    fn help_lists_every_option() {
        let h = command().render_help().to_string();
        for want in ["--help", "--version", "[USERNAME]..."] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
        assert!(!h.contains("Arguments:"), "--help lists an operand:\n{h}");
        // GNU has no short options at all (`groups.c:87`, optstring `""`), so the help
        // shows no short flag either — clap would render one as `  -x, --…`, checked
        // here past the `-h` that `--help` contains itself
        for absent in [" -h", " -V", " -n", " -z"] {
            assert!(!h.contains(absent), "help must not show {absent:?}:\n{h}");
        }
    }
}
