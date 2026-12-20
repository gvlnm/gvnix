use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2), as GNU 9.4 `src/id.c` reads them:
//   -u, --user     print only the user id            (`id.c:169-170`)
//   -g, --group    print only the group id           (`id.c:160-162`)
//   -G, --groups   print all group ids               (`id.c:175-177`)
//   -n, --name     a name instead of a number, with -ugG (`id.c:163-165`)
//   -r, --real     the real id instead of the effective one, with -ugG (`id.c:166-168`)
//   -z, --zero     NUL delimiters instead of whitespace (`id.c:172-174`)
//   [USER]…        whose ids to print (`id.c:224-261`)
// Card §3: `-a` is accepted and ignored, as GNU's `case 'a': break` does (`id.c:141-143`);
// `-Z`/`--context` are listed in `--help` and refused by `parse`.
//
// `command()` starts from upstream's `uu_app()` (`src/uu/id/src/id.rs:349-435`,
// 08 §1.1 approach 3): the same option ids (`ignore`, `user`, `group`, `groups`, `name`,
// `real`, `zero`, `context`, `ARG_USERS`), the same short and long spellings, the same
// help wording, `infer_long_args(true)` and `args_override_self(true)`. It differs where
// the reference does, each item in UPSTREAM.md:
//   * GNU's `long_options` order (`id.c:73-85`: context, group, groups, name, real, user,
//     zero, help, version), because the core prints glibc's ambiguity list in declaration
//     order (04 §2). Measured: `cargo xtask gnu-run id -- --g` → `possibilities:
//     '--group' '--groups'`.
//   * upstream's `-A` (audit), `-p` and `-P` (BSD's `id`) are **not** declared: GNU has
//     no such option (its optstring is `"agnruzGZ"`, `id.c:137`), so `id -p` is
//     `invalid option -- 'p'` (measured).
//   * no clap `conflicts_with`: GNU answers its own message, `cannot print "only" of
//     more than one choice`, from the flags after parsing (`id.c:191-192`), without the
//     `Try` line and with status 1.
//   * clap's automatic `-h`/`-V` are off: GNU's optstring has no `h` or `V` (measured:
//     `id -h` → `invalid option -- 'h'`), and `--help`/`--version` are its long-only
//     `GETOPT_HELP_OPTION_DECL`/`GETOPT_VERSION_OPTION_DECL` (`id.c:82-83`).
//   * the USER operands are one positional without `allow_hyphen_values`, so the core's
//     glibc model still checks the options after an operand — GNU permutes (`id.c:137`),
//     and `id root -x` is `invalid option -- 'x'` (measured).

/// The option ids, as in upstream `src/uu/id/src/id.rs` (`mod options`).
mod options {
    pub const IGNORE: &str = "ignore"; // -a, for compatibility with other versions
    pub const CONTEXT: &str = "context";
    pub const GROUP: &str = "group";
    pub const GROUPS: &str = "groups";
    pub const NAME: &str = "name";
    pub const REAL: &str = "real";
    pub const USER: &str = "user";
    pub const ZERO: &str = "zero";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const USERS: &str = "users"; // upstream's ARG_USERS
}

#[derive(Clone, Debug)]
pub struct IdArgs {
    /// `-u`: print the user id only.
    pub user: bool,
    /// `-g`: print the group id only.
    pub group: bool,
    /// `-G`: print all the group ids.
    pub groups: bool,
    /// `-n`: a name instead of a number, with `-u`/`-g`/`-G`.
    pub name: bool,
    /// `-r`: the real id instead of the effective one, with `-u`/`-g`/`-G`.
    pub real: bool,
    /// `-z`: NUL delimiters and line ends instead of whitespace and newlines.
    pub zero: bool,
    /// The USER operands, in the order given (`id.c:233-260`).
    pub users: Vec<OsString>,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("id")
        .version(<crate::Id as AppletImpl>::META.version)
        .about(
            "Print user and group information for each specified USER,\n\
             or (when USER omitted) for the current process.",
        )
        .override_usage("id [OPTION]... [USER]...")
        .after_help("Without any OPTION, print some useful set of identified information.")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // a repeated flag is one flag (`id -a -a -u`, `-u --user`; measured)
        .args_override_self(true)
        .infer_long_args(true)
        // `-a`: ignored by GNU (`id.c:141-143`), and it has no long name.
        .arg(
            Arg::new(IGNORE)
                .short('a')
                .action(ArgAction::SetTrue)
                .help("ignore, for compatibility with other versions"),
        )
        // GNU's `long_options` order (`id.c:73-85`), so glibc's ambiguity list matches.
        .arg(
            Arg::new(CONTEXT)
                .short('Z')
                .long(CONTEXT)
                .action(ArgAction::SetTrue)
                .help("print only the security context of the process"),
        )
        .arg(
            Arg::new(GROUP)
                .short('g')
                .long(GROUP)
                .action(ArgAction::SetTrue)
                .help("print only the effective group ID"),
        )
        .arg(
            Arg::new(GROUPS)
                .short('G')
                .long(GROUPS)
                .action(ArgAction::SetTrue)
                .help("print all group IDs"),
        )
        .arg(
            Arg::new(NAME)
                .short('n')
                .long(NAME)
                .action(ArgAction::SetTrue)
                .help("print a name instead of a number, for -ugG"),
        )
        .arg(
            Arg::new(REAL)
                .short('r')
                .long(REAL)
                .action(ArgAction::SetTrue)
                .help("print the real ID instead of the effective ID, with -ugG"),
        )
        .arg(
            Arg::new(USER)
                .short('u')
                .long(USER)
                .action(ArgAction::SetTrue)
                .help("print only the effective user ID"),
        )
        .arg(
            Arg::new(ZERO)
                .short('z')
                .long(ZERO)
                .action(ArgAction::SetTrue)
                .help(
                    "delimit entries with NUL characters, not whitespace;\n\
                       not permitted in default format",
                ),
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
            Arg::new(USERS)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_name("USER")
                .value_parser(value_parser!(OsString)),
        )
}

/// GNU's four post-parse checks (`id.c:187-205`), in its order, each with `error
/// (EXIT_FAILURE, 0, …)`: the program's message, no `Try 'id --help'` line, status 1 —
/// which is [`UsageError::fatal`], not the usage errors the option table produces.
fn check(a: &IdArgs) -> Result<(), UsageError> {
    let just = [a.user, a.group, a.groups]
        .into_iter()
        .filter(|x| *x)
        .count();
    // `id.c:187-189` needs `-Z`, which `parse` has already refused.
    if just > 1 {
        // `id.c:191-192`, with the double quotes GNU puts around `only`.
        return Err(UsageError::fatal(
            "cannot print \"only\" of more than one choice",
            1,
        ));
    }
    let default_format = just == 0;
    if default_format && (a.real || a.name) {
        return Err(UsageError::fatal(
            "cannot print only names or real IDs in default format",
            1,
        ));
    }
    if default_format && a.zero {
        return Err(UsageError::fatal(
            "option --zero not permitted in default format",
            1,
        ));
    }
    Ok(())
}

/// Which spelling of the refused `-Z`/`--context` the user typed, as `mkdir` names the one
/// it was given. `ArgMatches` cannot answer it (both spellings are one id), so the
/// arguments are asked, with clap's own long-option inference (`--cont` is `--context`).
fn context_flag(c: &ParseCtx) -> &'static str {
    let typed_long = c.args.iter().any(|a| {
        let a = a.as_encoded_bytes();
        let name = match a.iter().position(|&b| b == b'=') {
            Some(i) => &a[..i],
            None => a,
        };
        name.starts_with(b"--") && b"context".starts_with(&name[2..]) && name.len() > 2
    });
    if typed_long { "--context" } else { "-Z" }
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<IdArgs, UsageError> {
    use options::*;
    // Spec card §3: out of scope, refused rather than half-implemented.
    if m.get_flag(CONTEXT) {
        return Err(UsageError::unsupported(context_flag(c)));
    }
    let a = IdArgs {
        user: m.get_flag(USER),
        group: m.get_flag(GROUP),
        groups: m.get_flag(GROUPS),
        name: m.get_flag(NAME),
        real: m.get_flag(REAL),
        zero: m.get_flag(ZERO),
        users: m
            .get_many::<OsString>(USERS)
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
    };
    check(&a)?;
    Ok(a)
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "id".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("id").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

/// Arguments → [`IdArgs`], for the tests of the other modules.
#[cfg(test)]
pub(crate) fn parse_args(args: &[&str]) -> IdArgs {
    parse(&matches_for(args), &ctx_for(args)).expect("parse")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> IdArgs {
        parse_args(args)
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// G3 item 1: every in-scope flag alone, in a cluster, long, abbreviated.
    #[test]
    fn the_in_scope_flags() {
        let a = p(&[]);
        assert!(
            !(a.user || a.group || a.groups || a.name || a.real || a.zero || !a.users.is_empty())
        );
        assert!(p(&["-u"]).user && p(&["--user"]).user && p(&["--use"]).user);
        assert!(p(&["-g"]).group && p(&["--group"]).group && p(&["--group"]).group);
        assert!(p(&["-G"]).groups && p(&["--groups"]).groups);
        // `--g`, `--gr`, `--gro` and `--grou` all match both `--group` and
        // `--groups`: the core answers those with glibc's ambiguity message
        // (04 §2), which the golden case `id-err-usage-ambiguous` records.
        for amb in ["--g", "--gr", "--gro", "--grou"] {
            assert!(
                command().try_get_matches_from(["id", amb]).is_err(),
                "{amb}: clap agrees it is not one option"
            );
        }
        // `-n`, `-r` and `-z` are only allowed with `-u`/`-g`/`-G`; each is read here with
        // the flag it needs, and refused alone in `the_three_combination_errors_are_gnus`.
        for (args, f) in [
            (vec!["-G", "-n"], "name"),
            (vec!["-G", "--name"], "name"),
            (vec!["-u", "-r"], "real"),
            (vec!["-u", "--real"], "real"),
            (vec!["-u", "-z"], "zero"),
            (vec!["-g", "--zero"], "zero"),
        ] {
            let a = p(&args);
            assert!(matches!(f, "name" | "real" | "zero"), "{args:?}");
            assert!(
                match f {
                    "name" => a.name,
                    "real" => a.real,
                    _ => a.zero,
                },
                "{args:?} {f}"
            );
        }
        assert!(!p(&["-a"]).user, "-a is accepted and ignored");
        assert!(p(&["-a"]).users.is_empty());
        assert!(p(&["-a", "-u"]).user, "-a with a real flag");
    }

    /// Combined shorts, and a flag repeated (GNU sets the same variable twice).
    #[test]
    fn clusters_and_repetition() {
        let a = p(&["-un"]);
        assert!(a.user && a.name);
        let a = p(&["-Gn"]);
        assert!(a.groups && a.name);
        let a = p(&["-ur"]);
        assert!(a.user && a.real);
        let a = p(&["-zGn"]);
        assert!(a.zero && a.groups && a.name);
        let a = p(&["-u", "-u"]);
        assert!(a.user, "a repeated flag is one flag");
        let a = p(&["-u", "--user"]);
        assert!(a.user);
        let a = p(&["-a", "-a"]);
        assert!(a.users.is_empty());
    }

    #[test]
    fn user_operands_in_order() {
        let a = p(&["root"]);
        assert_eq!(a.users, [OsString::from("root")]);
        let a = p(&["root", "1000", "no such user", "-"]);
        assert_eq!(
            a.users,
            [
                OsString::from("root"),
                OsString::from("1000"),
                OsString::from("no such user"),
                OsString::from("-")
            ],
            "`-` is a user named `-`, not the stage input"
        );
        // `--` ends the options; what follows is operands
        let a = p(&["--", "-x", "root"]);
        assert_eq!(a.users, [OsString::from("-x"), OsString::from("root")]);
        assert!(!(a.user || a.name));
        let a = p(&["-u", "--", "root"]);
        assert!(a.user);
        assert_eq!(a.users, [OsString::from("root")]);
        // a numeric operand is an operand like any other
        assert_eq!(p(&["4294967295"]).users, [OsString::from("4294967295")]);
    }

    #[test]
    fn an_operand_with_bytes_that_are_not_utf8() {
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        let os = b"us\xffer".to_os_str().expect("os bytes").to_os_string();
        let m = command()
            .try_get_matches_from(["id".as_ref(), os.as_os_str()])
            .expect("clap takes any bytes as an operand");
        let a = parse(&m, &ctx_for(&[])).expect("parse");
        assert_eq!(a.users, [os]);
    }

    /// GNU's post-parse checks (`id.c:191-205`): its words, no `Try` line, status 1.
    #[test]
    fn the_three_combination_errors_are_gnus() {
        for args in [
            vec!["-u", "-g"],
            vec!["-ug"],
            vec!["-u", "-G"],
            vec!["-g", "-G"],
            vec!["-ugG"],
            vec!["-u", "--group"],
            vec!["-a", "-u", "-g"],
            vec!["-u", "-g", "root"],
        ] {
            let e = err(&args);
            assert_eq!(e.message, "cannot print \"only\" of more than one choice");
            assert_eq!(e.code, Some(1), "GNU's error (EXIT_FAILURE, 0, …)");
            assert!(!e.hint, "no `Try` line after it");
        }
        for args in [
            vec!["-n"],
            vec!["-r"],
            vec!["-nr"],
            vec!["-z", "-n"],
            vec!["-a", "-n"],
            vec!["--name"],
            vec!["--real"],
            vec!["-n", "root"],
        ] {
            let e = err(&args);
            assert_eq!(
                e.message,
                "cannot print only names or real IDs in default format"
            );
            assert_eq!(e.code, Some(1));
            assert!(!e.hint);
        }
        for args in [vec!["-z"], vec!["--zero"], vec!["-z", "root"]] {
            let e = err(&args);
            assert_eq!(e.message, "option --zero not permitted in default format");
            assert_eq!(e.code, Some(1));
            assert!(!e.hint);
        }
        // GNU's order: the "more than one choice" check first, then names/real, then
        // --zero (`id.c:191`, 199, 203) — `-z -n` names the second, `-ugz` the first.
        assert_eq!(
            err(&["-z", "-n"]).message,
            "cannot print only names or real IDs in default format"
        );
        assert_eq!(
            err(&["-ugz"]).message,
            "cannot print \"only\" of more than one choice"
        );
        // with `-u`/`-g`/`-G` there is no default format, so `-z`, `-n` and `-r` are fine
        for args in [
            vec!["-uz"],
            vec!["-gz"],
            vec!["-Gz"],
            vec!["-un"],
            vec!["-gn"],
            vec!["-Gn"],
            vec!["-ur"],
            vec!["-gr"],
            vec!["-Gr"],
            vec!["-Gnzr", "root"],
        ] {
            assert!(
                parse(&matches_for(&args), &ctx_for(&args)).is_ok(),
                "{args:?}"
            );
        }
    }

    /// Card §3: `-Z`/`--context` stay in `--help` and are refused here.
    #[test]
    fn context_is_refused() {
        for (args, flag) in [
            (vec!["-Z"], "-Z"),
            (vec!["-uZ"], "-Z"),
            (vec!["--context"], "--context"),
            (vec!["--cont"], "--context"),
            (vec!["--c"], "--context"),
        ] {
            let e = err(&args);
            assert_eq!(
                e.message,
                format!("option '{flag}' is not supported by gvnix yet"),
                "{args:?}"
            );
            assert!(e.hint, "a refused flag gets the core's Try line");
        }
        // refused before the combination checks, as `-Z` is decided during option parsing
        assert_eq!(
            err(&["-u", "-g", "-Z"]).message,
            "option '-Z' is not supported by gvnix yet"
        );
        assert_eq!(
            err(&["-Z", "root"]).message,
            "option '-Z' is not supported by gvnix yet",
            "GNU's `cannot print security context when user specified` needs a kernel that \
             has one; `-Z` is refused here before that question"
        );
    }

    /// The options `--help` lists (G11): every in-scope one, with GNU's spellings.
    #[test]
    fn help_lists_every_option() {
        let h = command().render_help().to_string();
        for want in [
            "-a",
            "-Z, --context",
            "-g, --group",
            "-G, --groups",
            "-n, --name",
            "-r, --real",
            "-u, --user",
            "-z, --zero",
            "--help",
            "--version",
            "[USER]...",
        ] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
        // `-A`, `-p` and `-P` are upstream's and BSD's, not GNU's: not offered
        for absent in ["-A", "-p, ", "-P, ", "--audit", "--password"] {
            assert!(!h.contains(absent), "help must not show {absent:?}:\n{h}");
        }
    }
}
