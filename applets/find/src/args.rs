//! The clap side of the command line. find's arguments are an expression, not options:
//! clap only accepts them (one positional that takes everything, so `--sql` and the other
//! reserved options are still taken out by the core), and `parse.rs` reads them from
//! `ParseCtx::args` exactly as given.

use gvnix_applet_api::prelude::*;

pub use crate::parse::FindArgs;

// upstream: src/find/mod.rs@2cb3adea013fbbe4c01750224183c95d8900416f (no `uu_app()`: upstream
// parses the expression by hand too, `parse_args`/`build_top_level_matcher`); the help text
// below lists GNU's synopsis and every in-scope primary (spec card §2).
const HELP: &str = "\
Default path is the current directory; default expression is -print.
Expression may consist of: operators, options, tests, and actions.

Operators (decreasing precedence; -and is implicit where no others are given):
      ( EXPR )   ! EXPR   -not EXPR   EXPR1 -a EXPR2   EXPR1 -and EXPR2
      EXPR1 -o EXPR2   EXPR1 -or EXPR2   EXPR1 , EXPR2

Positional options (always true):
      -daystart -follow -nowarn -regextype -warn

Normal options (always true, specified before other expressions):
      -depth -files0-from FILE -maxdepth LEVELS -mindepth LEVELS
       -mount -noleaf -xdev -ignore_readdir_race -noignore_readdir_race

Tests (N can be +N or -N or N):
      -amin N -anewer FILE -atime N -cmin N -cnewer FILE -context CONTEXT
      -ctime N -empty -false -fstype TYPE -gid N -group NAME -ilname PATTERN
      -iname PATTERN -inum N -iwholename PATTERN -iregex PATTERN
      -links N -lname PATTERN -mmin N -mtime N -name PATTERN -newer FILE
      -nouser -nogroup -path PATTERN -perm [-/]MODE -regex PATTERN
      -readable -writable -executable
      -wholename PATTERN -size N[bcwkMG] -true -type [bcdpflsD] -uid N
      -used N -user NAME -xtype [bcdpfls]
      -newerXY REFERENCE  (X, Y in a B c m; Y may be t: REFERENCE is a date)
      -samefile FILE -ipath PATTERN

Actions:
      -delete -print0 -printf FORMAT -fprintf FILE FORMAT -print
      -fprint0 FILE -fprint FILE -ls -fls FILE -prune -quit
      -exec COMMAND ; -exec COMMAND {} + -ok COMMAND ;
      -execdir COMMAND ; -execdir COMMAND {} + -okdir COMMAND ;

Leading options: -H (follow symbolic links on the command line), -L (follow all),
-P (never follow, the default), -Olevel (accepted, ignored).

Not in this build: -ok, -okdir (no terminal prompts), -fstype, -context, -D,
-printf %F and %Z, -files0-from.";

pub fn command() -> clap::Command {
    clap::Command::new("find")
        .infer_long_args(true)
        .version(<crate::Find as AppletImpl>::META.version)
        .about("Search for files in a directory hierarchy.")
        .override_usage("find [-H] [-L] [-P] [-Olevel] [-D debugopts] [path...] [expression]")
        .after_help(HELP)
        .disable_help_flag(true)
        .disable_version_flag(true)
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
            Arg::new("expression")
                .value_name("path... expression")
                .num_args(0..)
                .allow_hyphen_values(true)
                .trailing_var_arg(true)
                .value_parser(value_parser!(OsString)),
        )
}

pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<FindArgs, UsageError> {
    crate::parse::parse(&c.args, c)
}
