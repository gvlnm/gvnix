use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). Start `command()` from upstream `uu_app()`
// (vendor/uutils-coreutils/src/uu/rmdir/src/rmdir.rs) and GNU's `--help` (08 §1.1):
//   DIRECTORY… — operands, in order; at least one
//   --ignore-fail-on-non-empty — a non-empty directory is not an error (exit 0, no message)
//   -p, --parents — then remove each parent named in the operand (`a/b/c` → `a/b/c`, `a/b`, `a`)
//   -v, --verbose — `rmdir: removing directory, 'NAME'` for each, on stdout
//   --help, --version — GNU's texts
//
// Spec card §3: every GNU option for `rmdir` is in scope, so there is nothing refused here.
// The option table below is upstream's `uu_app()` with the changes each marked:
//   * GNU's option order and wording instead of `uucore::translate!`. GNU's long options
//     are `ignore-fail-on-non-empty, parents, verbose, help, version`, and the core prints
//     glibc's ambiguity list in declaration order (04 §2): `--v` is ambiguous between
//     `--verbose` and `--version`, in that order (measured: `cargo xtask gnu-run rmdir --
//     --v d`).
//   * clap's automatic `-h`/`-V` are off: GNU's optstring is `"pv"`, so `rmdir -h` and
//     `rmdir -V` are `invalid option` (measured), while `--help`/`--version` work.
//   * the operands are not `.required(true)`: GNU's own message is `rmdir: missing operand`
//     (spec card §7 pitfall 6), which `parse()` produces. Upstream's requirement is listed
//     in UPSTREAM.md.
//
// GNU's optstring has no leading `+`, so options are recognised after operands
// (`rmdir a -v` is verbose) — no `trailing_var_arg`, and the positional is a plain value.

/// The option ids, as in upstream `src/uu/rmdir/src/rmdir.rs` (`OPT_*`, `ARG_DIRS`); `HELP`
/// and `VERSION` are ours (upstream takes them from clap).
mod options {
    pub const IGNORE_FAIL_ON_NON_EMPTY: &str = "ignore-fail-on-non-empty";
    pub const PARENTS: &str = "parents";
    pub const VERBOSE: &str = "verbose";
    pub const DIRS: &str = "dirs";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

#[derive(Clone, Debug)]
pub struct RmdirArgs {
    /// `--ignore-fail-on-non-empty`: a non-empty directory is not an error.
    pub ignore_fail_on_non_empty: bool,
    /// `-p`: remove each parent named in the operand too.
    pub parents: bool,
    /// `-v`: report every directory processed (the only thing that makes a field present).
    pub verbose: bool,
    /// The DIRECTORY operands, in order.
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("rmdir")
        // the version clap prints for `--version`; the core sets the same on its copy of
        // the command (crates/gvnix-applet-api/src/registry.rs), and clap's
        // `ArgAction::Version` debug-asserts that it is present.
        .version(<crate::Rmdir as AppletImpl>::META.version)
        .about("Remove the DIRECTORY(ies), if they are empty.")
        .override_usage("rmdir [OPTION]... DIRECTORY...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated flag (`rmdir -p -p d` is `-p`), as upstream's
        // `ArgAction::SetTrue` does; `args_override_self` does it for all of them.
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's long options, in its `long_options` order, so the core's ambiguity list
        // (`--v` → `--verbose` `--version`) matches (04 §2).
        .arg(
            Arg::new(IGNORE_FAIL_ON_NON_EMPTY)
                .long(IGNORE_FAIL_ON_NON_EMPTY)
                .action(ArgAction::SetTrue)
                .help("ignore each failure to remove a non-empty directory"),
        )
        .arg(
            Arg::new(PARENTS)
                .short('p')
                .long(PARENTS)
                .action(ArgAction::SetTrue)
                .help(
                    "remove DIRECTORY and its ancestors; e.g., 'rmdir -p a/b' is similar \
                       to 'rmdir a/b a'",
                ),
        )
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .action(ArgAction::SetTrue)
                .help("output a diagnostic for every directory processed"),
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
            Arg::new(DIRS)
                .action(ArgAction::Append)
                .num_args(1..)
                .value_parser(value_parser!(OsString))
                .value_hint(clap::ValueHint::DirPath),
        )
}

pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<RmdirArgs, UsageError> {
    use options::*;
    let operands: Vec<OsString> = m
        .get_many::<OsString>(DIRS)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if operands.is_empty() {
        // GNU: `rmdir: missing operand` then `Try 'rmdir --help' for more information.`
        // (spec card §7 pitfall 6); the core adds the Try line (04 §2).
        return Err(UsageError::new("missing operand"));
    }
    Ok(RmdirArgs {
        ignore_fail_on_non_empty: m.get_flag(IGNORE_FAIL_ON_NON_EMPTY),
        parents: m.get_flag(PARENTS),
        verbose: m.get_flag(VERBOSE),
        operands,
    })
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "rmdir".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("rmdir").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> RmdirArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// G3 item 1: every in-scope flag, alone, long, abbreviated, repeated.
    #[test]
    fn the_in_scope_flags() {
        let a = p(&["d"]);
        assert!(!a.parents && !a.verbose && !a.ignore_fail_on_non_empty);
        assert_eq!(a.operands, [OsString::from("d")]);
        assert!(p(&["-p", "d"]).parents);
        assert!(p(&["--parents", "d"]).parents);
        assert!(p(&["--parent", "d"]).parents, "long option abbreviation");
        assert!(p(&["-v", "d"]).verbose);
        assert!(p(&["--verbose", "d"]).verbose);
        assert!(p(&["--ignore-fail-on-non-empty", "d"]).ignore_fail_on_non_empty);
        assert!(
            p(&["--ignore-fail-on-non", "d"]).ignore_fail_on_non_empty,
            "long option abbreviation"
        );
    }

    #[test]
    fn combined_short_flags_and_repetition() {
        let a = p(&["-pv", "a/b"]);
        assert!(a.parents && a.verbose);
        let a = p(&["-vp", "a/b"]);
        assert!(a.parents && a.verbose);
        let a = p(&["-p", "-p", "d"]);
        assert!(a.parents, "repeated -p is one flag (upstream's SetTrue)");
        let a = p(&["-v", "-v", "d"]);
        assert!(a.verbose, "repeated -v is one flag");
    }

    #[test]
    fn options_after_operands_are_still_options() {
        // GNU's optstring has no `+`, so `rmdir a -v` is verbose.
        let a = p(&["a", "-v"]);
        assert!(a.verbose);
        assert_eq!(a.operands, [OsString::from("a")]);
        // `--` ends the options; what follows is an operand
        let a = p(&["--", "-p"]);
        assert!(!a.parents);
        assert_eq!(a.operands, [OsString::from("-p")]);
    }

    #[test]
    fn several_operands_in_order() {
        let a = p(&["one", "two three", "./-x", "f/g"]);
        assert_eq!(
            a.operands,
            [
                OsString::from("one"),
                OsString::from("two three"),
                OsString::from("./-x"),
                OsString::from("f/g"),
            ]
        );
        // an operand after `--` is an operand, even one that looks like an option
        let a = p(&["a", "--", "-x"]);
        assert_eq!(a.operands, [OsString::from("a"), OsString::from("-x")]);
    }

    #[test]
    fn no_operand_is_gnus_missing_operand() {
        for args in [&[][..], &["-p"][..], &["-v"][..], &["--"][..]] {
            assert_eq!(err(args).message, "missing operand", "{args:?}");
            assert!(err(args).hint, "GNU adds the Try line");
            assert_eq!(err(args).code, None, "rmdir's usage exit is its USAGE_EXIT");
        }
    }

    /// The options `--help` lists (G11): every in-scope one.
    #[test]
    fn help_lists_every_option() {
        let h = command().render_help().to_string();
        for want in [
            "-p, --parents",
            "-v, --verbose",
            "--ignore-fail-on-non-empty",
            "--help",
            "--version",
        ] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
    }
}
