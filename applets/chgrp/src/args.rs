use gvnix_applet_api::prelude::*;

// In-scope operands and flags (spec card §2): `GROUP FILE…` (a group name or a numeric
// id, then at least one FILE), `--reference=RFILE`, `-R`, `-h/--no-dereference`,
// `--dereference`, `-H`, `-L`, `-P`, `-c`, `-v`, `-f/--silent/--quiet`,
// `--preserve-root`, `--no-preserve-root`, `--help`, `--version`. Card §3: every GNU
// option for this command is in scope, so there is nothing to refuse with
// `UsageError::unsupported` — and `--from` is not one of GNU's: measured,
// `cargo xtask gnu-run chgrp -- --from=x f` answers
// `chgrp: unrecognized option '--from=x'` (golden `chgrp-from`).
//
// `command()` starts from upstream's `uu_app()` (08 §1.1 approach 3): the same option
// ids, the same short and long spellings, the same help wording, `infer_long_args(true)`.
// It differs where GNU differs, each item recorded in UPSTREAM.md:
//   * GNU's `long_options` order, because the core prints glibc's ambiguity list in
//     declaration order (04 §2). Measured: `chgrp --r f` →
//     `option '--r' is ambiguous; possibilities: '--recursive' '--reference'`, and
//     `chgrp --v f` → `'--verbose' '--version'`, `chgrp --n f` →
//     `'--no-dereference' '--no-preserve-root'`. There is no `--from` in the table, so
//     every prefix that reached it in `chown` is one option fewer here.
//   * `--quiet` and `--silent` are two entries of GNU's table (both `'f'`), so they are
//     two clap ids, not one with an alias: the ambiguity list has to name both.
//   * clap's automatic `-h`/`-V` are off: GNU's optstring has `-h` as
//     `--no-dereference`, and `-q`/`-s`/`-V` are `invalid option` (measured).
//   * the GROUP and FILE positionals are ONE positional: glibc permutes, so which
//     operand is the group depends on whether `--reference` was given (then every
//     operand is a FILE). `parse()` splits them as GNU does.

/// The option ids, as in upstream `src/uucore/src/lib/features/perms.rs` (`mod options`).
mod options {
    pub const HELP: &str = "help";
    pub const CHANGES: &str = "changes";
    pub const DEREFERENCE: &str = "dereference";
    pub const NO_DEREFERENCE: &str = "no-dereference";
    pub const NO_PRESERVE_ROOT: &str = "no-preserve-root";
    pub const PRESERVE_ROOT: &str = "preserve-root";
    pub const QUIET: &str = "quiet";
    pub const SILENT: &str = "silent";
    pub const RECURSIVE: &str = "recursive";
    pub const REFERENCE: &str = "reference";
    pub const VERBOSE: &str = "verbose";
    pub const VERSION: &str = "version";
    pub const H: &str = "H";
    pub const L: &str = "L";
    pub const P: &str = "P";
    pub const OPERANDS: &str = "operands";
}

/// GNU's `long_options` names in table order, with whether each takes an argument
/// (`required_argument` for `--reference`). [`scan`] uses it to know which argument a
/// `--…` consumed; the core uses the declaration order for glibc's ambiguity list. The
/// order is the one the three measured ambiguity lists pin (see the module comment).
const LONG_OPTIONS: &[(&str, bool)] = &[
    ("recursive", false),
    ("changes", false),
    ("dereference", false),
    ("no-dereference", false),
    ("no-preserve-root", false),
    ("preserve-root", false),
    ("quiet", false),
    ("silent", false),
    ("reference", true),
    ("verbose", false),
    ("help", false),
    ("version", false),
];

/// How `-R` walks symbolic links, from the last of `-H`, `-L`, `-P`. GNU keeps one
/// `bit_flags` variable: `FTS_COMFOLLOW | FTS_PHYSICAL`, `FTS_LOGICAL`, `FTS_PHYSICAL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Traverse {
    /// `-H`: traverse a symbolic link named on the command line.
    Comfollow,
    /// `-L`: traverse every symbolic link to a directory.
    Logical,
    /// `-P`: traverse none (the default with `-R`).
    Physical,
}

#[derive(Clone, Debug)]
pub struct ChgrpArgs {
    /// The `GROUP` operand, as the user wrote it. `None` with `--reference`.
    pub group: Option<OsString>,
    /// The FILE operands, in GNU's order.
    pub files: Vec<OsString>,
    pub reference: Option<OsString>,
    pub recursive: bool,
    /// `--preserve-root`, last of the pair (both write one variable).
    pub preserve_root: bool,
    /// Whether `--no-preserve-root` was the last of the pair given, as opposed to the
    /// default being untouched.
    pub no_preserve_root: bool,
    /// `-c`: report only the files whose group changed. With `-v` the last of the two
    /// wins, as in GNU (one `verbosity` variable).
    pub changes: bool,
    /// `-v`: report every file processed.
    pub verbose: bool,
    /// `-f`/`--silent`/`--quiet`: suppress the error messages. Not the `-v` lines, and
    /// not the exit status.
    pub silent: bool,
    /// The last of `-h` / `--dereference`: `Some(true)` affects the referent of a link,
    /// `Some(false)` the link, and `None` takes the default, which `-R` changes.
    pub dereference: Option<bool>,
    /// The last of `-H`, `-L`, `-P`, if any.
    pub traverse: Option<Traverse>,
    /// The `GROUP` operand's spelling as a number, when it is one (`chgrp 1000 f`).
    /// Not the gid the run sets: the resolver looks a name up first, digits included
    /// (card §7 pitfall 4, `chgrp.c:83-93`). Only the actions report it
    /// (`src/actions.rs`).
    pub numeric_gid: Option<u32>,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("chgrp")
        .version(<crate::Chgrp as AppletImpl>::META.version)
        .about(
            "Change the group of each FILE to GROUP.\n\
             With --reference, change the group of each FILE to that of RFILE.",
        )
        .override_usage(
            "chgrp [OPTION]... GROUP FILE...\n  \
             or:  chgrp [OPTION]... --reference=RFILE FILE...",
        )
        .after_help(
            "Examples:\n  \
             chgrp staff /u      Change the group of /u to \"staff\".\n  \
             chgrp -hR staff /u  Change the group of /u and subfiles to \"staff\".",
        )
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated option (`chgrp -f -f 1000 f`); upstream does the same.
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's `long_options` order (see the module comment).
        .arg(
            Arg::new(RECURSIVE)
                .short('R')
                .long(RECURSIVE)
                .action(ArgAction::SetTrue)
                .help("operate on files and directories recursively"),
        )
        .arg(
            Arg::new(CHANGES)
                .short('c')
                .long(CHANGES)
                .action(ArgAction::SetTrue)
                .help("like verbose but report only when a change is made"),
        )
        .arg(
            Arg::new(DEREFERENCE)
                .long(DEREFERENCE)
                .action(ArgAction::SetTrue)
                .help("affect the referent of each symbolic link (this is the default), rather than the symbolic link itself"),
        )
        .arg(
            Arg::new(NO_DEREFERENCE)
                .short('h')
                .long(NO_DEREFERENCE)
                .action(ArgAction::SetTrue)
                .help("affect symbolic links instead of any referenced file (useful only on systems that can change the ownership of a symlink)"),
        )
        .arg(
            Arg::new(NO_PRESERVE_ROOT)
                .long(NO_PRESERVE_ROOT)
                .action(ArgAction::SetTrue)
                .help("do not treat '/' specially (the default)"),
        )
        .arg(
            Arg::new(PRESERVE_ROOT)
                .long(PRESERVE_ROOT)
                .action(ArgAction::SetTrue)
                .help("fail to operate recursively on '/'"),
        )
        .arg(
            Arg::new(QUIET)
                .long(QUIET)
                .action(ArgAction::SetTrue)
                .help("suppress most error messages"),
        )
        .arg(
            Arg::new(SILENT)
                .short('f')
                .long(SILENT)
                .action(ArgAction::SetTrue)
                .help("suppress most error messages"),
        )
        .arg(
            Arg::new(REFERENCE)
                .long(REFERENCE)
                .value_name("RFILE")
                .value_hint(clap::ValueHint::FilePath)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("use RFILE's group rather than specifying a GROUP.  RFILE is always dereferenced if a symbolic link."),
        )
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .action(ArgAction::SetTrue)
                .help("output a diagnostic for every file processed"),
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
        // `-H`, `-L`, `-P`: GNU's own spellings and help text; they take no value and
        // have no long name.
        .arg(
            Arg::new(H)
                .short('H')
                .action(ArgAction::SetTrue)
                .help("if a command line argument is a symbolic link to a directory, traverse it"),
        )
        .arg(
            Arg::new(L)
                .short('L')
                .action(ArgAction::SetTrue)
                .help("traverse every symbolic link to a directory encountered"),
        )
        .arg(
            Arg::new(P)
                .short('P')
                .action(ArgAction::SetTrue)
                .help("do not traverse any symbolic links (default)"),
        )
        .arg(
            Arg::new(OPERANDS)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// What the raw arguments say, read the way glibc's `getopt_long` does with GNU's
/// optstring (every option is a flag, the long ones permute among the operands, and
/// `-H`, `-L`, `-P`, `-h`, `--dereference`, `-c`, `-v`, `--preserve-root` and
/// `--no-preserve-root` each write one variable, so the **last** occurrence of each
/// group decides).
///
/// Fresh, not upstream: `ArgMatches` keeps values, not the order the options came in, so
/// it cannot answer "which of `-v` and `-c` was last". Upstream has the same problem and
/// solves it the same way, by walking `args` before clap (`perms.rs` scans for
/// `--reference` and `--help`). GNU's own rule is the assignments in its option loop.
/// GNU's `enum { V_off, V_changes_only, V_high }`, the one variable `-c` and `-v` write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verbosity {
    Changes,
    High,
}

struct Scan {
    operands: Vec<OsString>,
    verbosity: Option<Verbosity>,
    preserve_root: Option<bool>,
    dereference: Option<bool>,
    traverse: Option<Traverse>,
}

fn scan(args: &[OsString]) -> Scan {
    let mut s = Scan {
        operands: Vec::new(),
        verbosity: None,
        preserve_root: None,
        dereference: None,
        traverse: None,
    };
    let mut i = 0;
    let mut only_operands = false;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
        if only_operands {
            s.operands.push(a.clone());
            continue;
        }
        if b == b"--" {
            // glibc: a lone `--` ends option processing.
            only_operands = true;
            continue;
        }
        if b.starts_with(b"--") {
            // glibc: an abbreviation counts when it names exactly one long option; the
            // core has already refused the other cases.
            let name = &b[2..];
            let (name, inline) = match name.iter().position(|c| *c == b'=') {
                Some(p) => (name[..p].to_vec(), true),
                None => (name.to_vec(), false),
            };
            let name = String::from_utf8_lossy(&name).into_owned(); // lint: allow(lossy) only to match option names
            let hits: Vec<(&str, bool)> = LONG_OPTIONS
                .iter()
                .filter(|(o, _)| o.starts_with(name.as_str()))
                .map(|(o, v)| (*o, *v))
                .collect();
            if let [(one, takes)] = hits.as_slice() {
                if *takes && !inline {
                    // the value is the next word, whatever it looks like
                    i += 1;
                }
                s.set_long(one);
            }
            continue;
        }
        if b.first() != Some(&b'-') || b.len() < 2 {
            // an operand, and a lone `-` is one too
            s.operands.push(a.clone());
            continue;
        }
        let Ok(cluster) = std::str::from_utf8(&b[1..]) else {
            continue; // bytes we cannot read hold no option letters
        };
        for c in cluster.chars() {
            s.set_short(c);
        }
    }
    s
}

impl Scan {
    fn set_long(&mut self, name: &str) {
        match name {
            "changes" => self.verbosity = Some(Verbosity::Changes),
            "verbose" => self.verbosity = Some(Verbosity::High),
            "quiet" | "silent" => {}
            "dereference" => self.dereference = Some(true),
            "no-dereference" => self.dereference = Some(false),
            "preserve-root" => self.preserve_root = Some(true),
            "no-preserve-root" => self.preserve_root = Some(false),
            _ => {}
        }
    }

    fn set_short(&mut self, c: char) {
        match c {
            'c' => self.verbosity = Some(Verbosity::Changes),
            'v' => self.verbosity = Some(Verbosity::High),
            'h' => self.dereference = Some(false),
            'H' => self.traverse = Some(Traverse::Comfollow),
            'L' => self.traverse = Some(Traverse::Logical),
            'P' => self.traverse = Some(Traverse::Physical),
            _ => {}
        }
    }
}

/// The number a `GROUP` operand spells, by `strtoumax`'s rules and the gid's range
/// (measured: `chgrp 99999 f` reaches the system call, and `chgrp 4294967296 f`
/// answers `invalid group: ‘4294967296’` because it does not fit). Leading blanks and
/// a `+` are accepted the way `strtoumax` accepts them (measured: `chgrp " 1000" f`
/// and `chgrp +0 f` both reach the system call). A `:` is **not** a separator here —
/// `chgrp :x f` answers `invalid group: ‘:x’` (card §7 pitfall 7). This is **not** the
/// gid the run sets: the resolver looks a name up first, digits included
/// (card §7 pitfall 4, `chgrp.c:83-93`) — `run()`'s full resolution consults a
/// database; this is only the arguments' own spelling, for the action attributes.
pub fn numeric_gid(spec: &[u8]) -> Option<u32> {
    let mut s = spec;
    while matches!(
        s.first(),
        Some(b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
    ) {
        s = &s[1..];
    }
    if s.first() == Some(&b'+') {
        s = &s[1..];
    }
    if s.is_empty() || !s.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    // A run of leading zeros is still the number (`00` is 0, measured).
    std::str::from_utf8(s).ok()?.parse().ok()
}

/// `main`'s order after the option loop: the `-R --dereference` contradiction, then the
/// missing operand. `run()` continues it with `--reference` and the group (see
/// `src/run.rs`).
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<ChgrpArgs, UsageError> {
    use options::*;
    let s = scan(&c.args);

    let reference = m.get_one::<OsString>(REFERENCE).cloned();
    let recursive = m.get_flag(RECURSIVE);

    // chown.c's twin in chgrp.c: with `-R` and no `-H`/`-L`, `--dereference` has
    // nothing to traverse; the message has no "Try" line and the status is 1. Measured:
    // `chgrp -R --dereference ubuntu f` (also under `-f`: it is a usage error, printed
    // whatever `-f` says).
    if recursive
        && !matches!(
            s.traverse,
            Some(Traverse::Logical) | Some(Traverse::Comfollow)
        )
        && s.dereference == Some(true)
    {
        return Err(UsageError::fatal(
            "-R --dereference requires either -H or -L",
            1,
        ));
    }

    // Two operands without `--reference` (the group and a file), one with it.
    let need = if reference.is_some() { 1 } else { 2 };
    if s.operands.len() < need {
        // `argc <= optind` is the plain form; the other names the last operand, which
        // glibc's permutation has moved to the end.
        return Err(match s.operands.last() {
            None => UsageError::new("missing operand"),
            Some(last) => UsageError::new(format!(
                "missing operand after {}",
                quote_name(last, QuoteStyle::Locale)
            )),
        });
    }

    let (group, files) = match &reference {
        Some(_) => (None, s.operands.clone()),
        None => (Some(s.operands[0].clone()), s.operands[1..].to_vec()),
    };

    let numeric_gid = group
        .as_ref()
        .and_then(|o| numeric_gid(o.as_encoded_bytes()));
    Ok(ChgrpArgs {
        group,
        files,
        reference,
        recursive,
        preserve_root: s.preserve_root.unwrap_or(false),
        no_preserve_root: s.preserve_root == Some(false),
        changes: s.verbosity == Some(Verbosity::Changes),
        verbose: s.verbosity == Some(Verbosity::High),
        silent: m.get_flag(SILENT) || m.get_flag(QUIET),
        dereference: s.dereference,
        traverse: s.traverse,
        numeric_gid,
    })
}

/// The operands of a parsed argument vector, for the unit tests.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> clap::ArgMatches {
    let mut argv: Vec<std::ffi::OsString> = vec!["chgrp".into()];
    argv.extend(args.iter().map(std::ffi::OsString::from));
    command()
        .try_get_matches_from(argv)
        .expect("valid arguments")
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "chgrp".into(),
        args: args.iter().map(std::ffi::OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<ChgrpArgs, UsageError> {
        let m = matches_for(args);
        parse(&m, &ctx_for(args))
    }

    fn ok(args: &[&str]) -> ChgrpArgs {
        p(args).unwrap_or_else(|e| panic!("{args:?}: {}", e.message))
    }

    /// The card's §2 first row: the group is the first operand, the files the rest.
    #[test]
    fn the_group_is_the_first_operand() {
        let a = ok(&["staff", "f"]);
        assert_eq!(a.group.as_deref(), Some(std::ffi::OsStr::new("staff")));
        assert_eq!(a.files, vec![std::ffi::OsString::from("f")]);
        let a = ok(&["ubuntu", "f", "g"]);
        assert_eq!(a.group.as_deref(), Some(std::ffi::OsStr::new("ubuntu")));
        assert_eq!(
            a.files,
            vec![std::ffi::OsString::from("f"), std::ffi::OsString::from("g")]
        );
        // glibc permutes: an option after an operand is still an option.
        let a = ok(&["staff", "f", "-R"]);
        assert_eq!(a.files, vec![std::ffi::OsString::from("f")]);
        assert!(a.recursive);
        // `-` is an operand, and so is anything after `--`.
        let a = ok(&["--", "-R", "f"]);
        assert_eq!(a.group.as_deref(), Some(std::ffi::OsStr::new("-R")));
        assert_eq!(a.files, vec![std::ffi::OsString::from("f")]);
        let a = ok(&["staff", "-"]);
        assert_eq!(a.files, vec![std::ffi::OsString::from("-")]);
    }

    /// Every in-scope flag, alone.
    #[test]
    fn each_flag_alone() {
        let a = ok(&["-R", "staff", "f"]);
        assert!(a.recursive);
        let a = ok(&["--recursive", "staff", "f"]);
        assert!(a.recursive);
        let a = ok(&["-c", "staff", "f"]);
        assert!(a.changes && !a.verbose);
        let a = ok(&["-v", "staff", "f"]);
        assert!(a.verbose && !a.changes);
        let a = ok(&["-f", "staff", "f"]);
        assert!(a.silent);
        let a = ok(&["--silent", "staff", "f"]);
        assert!(a.silent);
        let a = ok(&["--quiet", "staff", "f"]);
        assert!(a.silent);
        let a = ok(&["-h", "staff", "f"]);
        assert_eq!(a.dereference, Some(false));
        let a = ok(&["--no-dereference", "staff", "f"]);
        assert_eq!(a.dereference, Some(false));
        let a = ok(&["--dereference", "staff", "f"]);
        assert_eq!(a.dereference, Some(true));
        for (flag, want) in [
            ("-H", Traverse::Comfollow),
            ("-L", Traverse::Logical),
            ("-P", Traverse::Physical),
        ] {
            assert_eq!(ok(&[flag, "-R", "staff", "f"]).traverse, Some(want));
        }
        let a = ok(&["--preserve-root", "-R", "staff", "/"]);
        assert!(a.preserve_root && !a.no_preserve_root);
        let a = ok(&["--no-preserve-root", "-R", "staff", "/"]);
        assert!(!a.preserve_root && a.no_preserve_root);
        let a = ok(&["--reference=r", "f"]);
        assert_eq!(a.reference.as_deref(), Some(std::ffi::OsStr::new("r")));
        assert_eq!(a.group, None, "--reference takes the place of the group");
        assert_eq!(a.files, vec![std::ffi::OsString::from("f")]);
        let a = ok(&["--reference", "r", "f", "g"]);
        assert_eq!(a.reference.as_deref(), Some(std::ffi::OsStr::new("r")));
        assert_eq!(
            a.files,
            vec![std::ffi::OsString::from("f"), std::ffi::OsString::from("g")]
        );
    }

    /// Combined short options, long options with `=` and with a separate value,
    /// abbreviations, and `--`.
    #[test]
    fn clusters_equals_and_abbreviations() {
        let a = ok(&["-Rvh", "staff", "f"]);
        assert!(a.recursive && a.verbose);
        assert_eq!(a.dereference, Some(false));
        let a = ok(&["-Rf", "staff", "f"]);
        assert!(a.recursive && a.silent);
        // an unambiguous abbreviation, as glibc allows (`--si f` reads `--silent`)
        let a = ok(&["--si", "staff", "f"]);
        assert!(a.silent);
        let a = ok(&["--verb", "staff", "f"]);
        assert!(a.verbose);
    }

    /// Last one wins, for the option pairs that write one variable.
    #[test]
    fn the_last_of_a_repeated_setting_wins() {
        for (args, want) in [
            (&["-v", "-c", "staff", "f"][..], ('c', true, false)),
            (&["-c", "-v", "staff", "f"][..], ('v', false, true)),
            (&["-cv", "staff", "f"][..], ('v', false, true)),
            (&["-vc", "staff", "f"][..], ('c', true, false)),
        ] {
            let a = ok(args);
            assert_eq!((a.changes, a.verbose), (want.1, want.2), "{args:?}");
        }
        assert!(!ok(&["--preserve-root", "--no-preserve-root", "-R", "r", "/"]).preserve_root);
        assert!(ok(&["--no-preserve-root", "--preserve-root", "-R", "r", "/"]).preserve_root);
        assert_eq!(
            ok(&["-h", "--dereference", "r", "f"]).dereference,
            Some(true)
        );
        assert_eq!(
            ok(&["--dereference", "-h", "r", "f"]).dereference,
            Some(false)
        );
        assert_eq!(
            ok(&["-H", "-L", "-P", "-R", "r", "d"]).traverse,
            Some(Traverse::Physical)
        );
        assert_eq!(
            ok(&["-L", "-H", "-R", "r", "d"]).traverse,
            Some(Traverse::Comfollow)
        );
    }

    /// `missing operand` and `missing operand after ‘x’`, with the Try line and status 1
    /// (pitfall 11); measured against the reference.
    #[test]
    fn missing_operands_are_gnus() {
        let e = p(&[]).expect_err("no operand");
        assert_eq!(e.message, "missing operand");
        assert_eq!(e.code, None, "chgrp's USAGE_EXIT is 1");
        assert!(e.hint);
        let e = p(&["staff"]).expect_err("one operand");
        assert_eq!(e.message, "missing operand after ‘staff’");
        let e = p(&["ubuntu", "-R"]).expect_err("an option is not an operand");
        assert_eq!(e.message, "missing operand after ‘ubuntu’");
        // `--reference` needs one operand, not two
        assert!(p(&["--reference=r", "f"]).is_ok());
        let e = p(&["--reference", "r"]).expect_err("its value is not a file");
        assert_eq!(e.message, "missing operand");
        // a group that is not a name still needs a file
        let e = p(&["nosuchgrp"]).expect_err("one operand");
        assert_eq!(e.message, "missing operand after ‘nosuchgrp’");
    }

    /// `-R --dereference` without `-H` or `-L`: GNU's line, no Try, status 1.
    #[test]
    fn dereference_with_recursive_is_fatal() {
        for args in [
            &["-R", "--dereference", "staff", "f"][..],
            &["-R", "-h", "--dereference", "staff", "f"][..],
            &["-R", "-P", "--dereference", "staff", "f"][..],
            &["--recursive", "--dereference", "staff", "f"][..],
            &["-f", "-R", "--dereference", "staff", "f"][..],
        ] {
            let e = p(args).expect_err("{args:?}");
            assert_eq!(e.message, "-R --dereference requires either -H or -L");
            assert_eq!(e.code, Some(1));
            assert!(!e.hint, "GNU prints no Try line here");
        }
        // `-H` and `-L` answer it, and without `-R` it is simply the default.
        assert!(p(&["-R", "-H", "--dereference", "staff", "f"]).is_ok());
        assert!(p(&["-R", "-L", "--dereference", "staff", "f"]).is_ok());
        assert!(p(&["--dereference", "staff", "f"]).is_ok());
    }

    /// The arguments' own number for a GROUP that spells one: `strtoumax`'s spellings
    /// and a u32 range (measured, see `numeric_gid`). Which gid the run sets is the
    /// resolver's (name first, card §7 pitfall 4), not this.
    #[test]
    fn numeric_groups_are_known_without_the_databases() {
        assert_eq!(ok(&["1000", "f"]).numeric_gid, Some(1000));
        assert_eq!(ok(&["0", "f"]).numeric_gid, Some(0));
        assert_eq!(ok(&["00", "f"]).numeric_gid, Some(0));
        assert_eq!(ok(&["00001000", "f"]).numeric_gid, Some(1000));
        assert_eq!(ok(&["+1000", "f"]).numeric_gid, Some(1000));
        assert_eq!(ok(&[" 1000", "f"]).numeric_gid, Some(1000));
        assert_eq!(ok(&["4294967295", "f"]).numeric_gid, Some(u32::MAX));
        // not numbers: no `:` stripping, no trailing junk, nothing past u32
        assert_eq!(ok(&[":x", "f"]).numeric_gid, None);
        assert_eq!(ok(&[":1000", "f"]).numeric_gid, None);
        assert_eq!(ok(&["staff", "f"]).numeric_gid, None);
        assert_eq!(ok(&["1000 ", "f"]).numeric_gid, None);
        assert_eq!(ok(&["1e3", "f"]).numeric_gid, None);
        assert_eq!(ok(&["0x10", "f"]).numeric_gid, None);
        assert_eq!(ok(&["4294967296", "f"]).numeric_gid, None);
        assert_eq!(ok(&["18446744073709551615", "f"]).numeric_gid, None);
        // an empty GROUP asks for nothing (pitfall 6)
        assert_eq!(ok(&["", "f"]).numeric_gid, None);
    }

    #[test]
    fn every_in_scope_option_is_listed_in_help() {
        let out = command().render_help().to_string();
        for want in [
            "-c, --changes",
            "-f, --silent",
            "--quiet",
            "-v, --verbose",
            "--dereference",
            "-h, --no-dereference",
            "--no-preserve-root",
            "--preserve-root",
            "--reference",
            "-R, --recursive",
            "-H",
            "-L",
            "-P",
            "--help",
            "--version",
        ] {
            assert!(out.contains(want), "help lacks {want}");
        }
        // and nothing out of scope is offered: `--from` is not GNU's (card §3)
        assert!(!out.contains("--from"));
    }
}
