use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `[FILE]…` (no FILE: every file system; else each FILE, in
// order), `-d, --data` (only the data, `fdatasync`; needs a FILE) and `-f, --file-system`
// (the file systems holding the FILEs, `syncfs`; with no FILE: every file system).
// Nothing is out of scope (card §3): every GNU option is in scope.
//
// The option table below is upstream's `uu_app()` (08 §1.1 approach 3) with changes, each
// marked where it is used:
//   * GNU's option order and wording instead of `uucore::translate!`. GNU's `--help`
//     lists `-d, --data`, `-f, --file-system`, `--help`, `--version` (measured:
//     `cargo xtask gnu-run sync -- --help`); that is the order `command()` uses.
//   * clap's automatic `-h`/`-V` are off: GNU's optstring is `"df"` (src/sync.c), so
//     `sync -h` is `invalid option -- 'h'` (measured: `cargo xtask gnu-run sync -- -h`).
//   * `-d`/`-f` do not use clap's `conflicts_with`: GNU's own message is
//     `sync: cannot specify both --data and --file-system` (measured), which `parse()`
//     produces as a `die()`; clap's conflict text and exit code are its own.
//
// GNU's optstring has no leading `+`, so options are recognised after operands
// (`sync f d -d` flushes `f` and `d`'s data, measured: `cargo xtask gnu-run sync -- a b -d`
// flushes both) — no `trailing_var_arg`.

/// The option ids, as in upstream `src/uu/sync/src/sync.rs` (`pub mod options`); `HELP`
/// and `VERSION` are ours (upstream takes them from clap).
mod options {
    pub const FILE_SYSTEM: &str = "file-system";
    pub const DATA: &str = "data";
    pub const FILES: &str = "files";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

#[derive(Clone, Debug)]
pub struct SyncArgs {
    /// `-d, --data`: only the data (`fdatasync`), never with `-f`.
    pub data: bool,
    /// `-f, --file-system`: the file systems holding the FILEs (`syncfs`), never with `-d`.
    pub file_system: bool,
    /// The FILE operands, in order. Empty: every file system (`sync(2)`).
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("sync")
        // the version clap prints for `--version`; the core sets the same on its copy of
        // the command (crates/gvnix-applet-api/src/registry.rs), and clap's
        // `ArgAction::Version` debug-asserts that it is present.
        .version(<crate::Sync as AppletImpl>::META.version)
        .about("Synchronize cached writes to persistent storage")
        // GNU's usage line, word for word — including its singular `[OPTION]`
        // (measured: `cargo xtask gnu-run sync -- --help`).
        .override_usage("sync [OPTION] [FILE]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated flag (`sync -d -d f` is `-d f`, glibc's getopt does not
        // complain); `args_override_self` does it for both flags.
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's `--help` order: -d, -f, --help, --version (measured).
        .arg(
            Arg::new(DATA)
                .short('d')
                .long(DATA)
                .action(ArgAction::SetTrue)
                .help("sync only file data, no unneeded metadata"),
        )
        .arg(
            Arg::new(FILE_SYSTEM)
                .short('f')
                .long(FILE_SYSTEM)
                .action(ArgAction::SetTrue)
                .help("sync the file systems that contain the files"),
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
                .value_parser(value_parser!(OsString))
                .value_hint(clap::ValueHint::AnyPath),
        )
}

pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<SyncArgs, UsageError> {
    use options::*;
    let data = m.get_flag(DATA);
    let file_system = m.get_flag(FILE_SYSTEM);
    let operands: Vec<OsString> = m
        .get_many::<OsString>(FILES)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    // GNU checks the two flags against each other while it parses the options, so the
    // refusal comes before anything else — the operands included (spec card §7 pitfall 3:
    // "checked before the operands"; measured: `sync -d -f nosuch` is the both-message).
    // `die (EXIT_FAILURE, 0, ...)`: one line, exit 1, no "Try" line.
    if data && file_system {
        return Err(UsageError::fatal(
            "cannot specify both --data and --file-system",
            1,
        ));
    }
    // GNU's check after the options: `--data` without a FILE (spec card §7 pitfall 2).
    // `-f` with no FILE is fine — it flushes every file system (pitfall 1).
    if data && operands.is_empty() {
        return Err(UsageError::fatal("--data needs at least one argument", 1));
    }
    Ok(SyncArgs {
        data,
        file_system,
        operands,
    })
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "sync".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("sync").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> SyncArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// G3 item 1: every in-scope flag, alone, long, abbreviated.
    #[test]
    fn the_in_scope_flags() {
        let a = p(&["-d", "f"]);
        assert!(a.data && !a.file_system);
        assert!(p(&["--data", "f"]).data);
        assert!(
            p(&["--dat", "f"]).data,
            "long options are recognised by prefix"
        );
        let a = p(&["-f", "f"]);
        assert!(a.file_system && !a.data);
        assert!(p(&["--file-system", "f"]).file_system);
        assert!(p(&["--fil", "f"]).file_system);
        // both flags together are refused (pitfall 3), so there is no last-one-wins
        let e = err(&["-d", "-f"]);
        assert_eq!(e.message, "cannot specify both --data and --file-system");
        assert_eq!(e.code, Some(1));
        assert!(!e.hint, "a die() has no Try line");
        // and in either order
        assert_eq!(
            err(&["-f", "-d"]).message,
            "cannot specify both --data and --file-system"
        );
    }

    /// A repeated flag is the same flag (`sync -d -d f` is `-d f`).
    #[test]
    fn repeated_flags() {
        assert!(p(&["-d", "-d", "f"]).data);
        assert!(p(&["-f", "-f", "f"]).file_system);
        // `-df` is one argv word: clap's short-flag group carries both, so it is refused
        assert_eq!(
            err(&["-df"]).message,
            "cannot specify both --data and --file-system"
        );
    }

    #[test]
    fn options_after_operands_are_still_options() {
        // GNU's optstring has no `+`, so `sync a -d` still parses `-d` as the flag
        let a = p(&["a", "-d"]);
        assert!(a.data);
        assert_eq!(a.operands, [OsString::from("a")]);
        // `--` ends the options; what follows is an operand, even `-d`
        let a = p(&["--", "-d"]);
        assert!(!a.data);
        assert_eq!(a.operands, [OsString::from("-d")]);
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
    }

    /// `-` names a FILE called `-`, not the stage input (spec card: Input = none): it is
    /// an operand like any other, and `sync -` opens the file `-` (ENOENT, measured:
    /// `cargo xtask gnu-run sync -- -`).
    #[test]
    fn dash_is_an_operand() {
        let a = p(&["-"]);
        assert_eq!(a.operands, [OsString::from("-")]);
    }

    /// Spec card §7 pitfall 2: `--data` with no FILE. Measured:
    /// `sync: --data needs at least one argument`, exit 1, no Try line. Without `-d`
    /// there is no such error: `sync` and `sync -f` with no FILE flush every file system
    /// (pitfall 1).
    #[test]
    fn data_needs_a_file() {
        for args in [
            &["-d"][..],
            &["-d", "--"][..],
            &["--data"][..],
            &["--dat"][..],
            &["-dd"][..],
        ] {
            let e = err(args);
            assert_eq!(e.message, "--data needs at least one argument", "{args:?}");
            assert!(!e.hint, "a die() has no Try line: {args:?}");
            assert_eq!(e.code, Some(1), "{args:?}");
        }
        // no `-d`: no error, no operands
        for args in [&[][..], &["-f"][..], &["--"][..]] {
            let a = p(args);
            assert!(a.operands.is_empty(), "{args:?}");
        }
    }

    /// Spec card §7 pitfall 3 is `the_in_scope_flags`; here the orderings that show the
    /// check comes before the operands.
    #[test]
    fn both_is_checked_before_operands() {
        for args in [
            &["-d", "-f"][..],
            &["-d", "-f", "f"][..],
            &["f", "-d", "-f"][..],
            &["-d", "f", "-f"][..],
        ] {
            assert_eq!(
                err(args).message,
                "cannot specify both --data and --file-system",
                "{args:?}"
            );
        }
    }

    /// The options `--help` lists (G11): both flags, plus `--help` and `--version`.
    #[test]
    fn help_lists_every_option() {
        let h = command().render_help().to_string();
        for want in ["-d, --data", "-f, --file-system", "--help", "--version"] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
    }
}
