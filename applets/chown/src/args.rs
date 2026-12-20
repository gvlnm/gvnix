use gvnix_applet_api::prelude::*;

// In-scope operands and flags (spec card §2): `OWNER[:[GROUP]] / :GROUP`,
// `--reference=RFILE`, `--from=CURRENT_OWNER:CURRENT_GROUP`, `-R`, `-h/--no-dereference`,
// `-H`, `-L`, `-P`, `-c`, `-v`, `-f`, `--preserve-root`, `--no-preserve-root`, and
// GNU's `--dereference`, which the card's `-h, --no-dereference` row implies (its
// `long_options` table has both; `src/chown.c:53-67`). Card §3: every GNU option is in
// scope, so there is nothing to refuse with `UsageError::unsupported`.
//
// `command()` starts from upstream's `uu_app()` (08 §1.1 approach 3): the same option
// ids, the same short and long spellings, the same help wording, `infer_long_args(true)`.
// It differs where GNU differs, each item recorded in UPSTREAM.md:
//   * GNU's `long_options` order (`chown.c:53-67`), because the core prints glibc's
//     ambiguity list in declaration order (04 §2). Measured: `chown --r f` →
//     `option '--r' is ambiguous; possibilities: '--recursive' '--reference'`, and
//     `chown --v f` → `'--verbose' '--version'`.
//   * `--quiet` and `--silent` are two entries of GNU's table (both `'f'`), so they are
//     two clap ids, not one with an alias: the ambiguity list has to name both.
//   * clap's automatic `-h`/`-V` are off: GNU's optstring is `"HLPRcfhv"`
//     (`chown.c:196`), so `-h` is `--no-dereference` and `-q`/`-s`/`-V` are
//     `invalid option` (measured).
//   * the OWNER and FILE positionals are ONE positional: glibc permutes, so which
//     operand is the owner spec depends on whether `--reference` was given
//     (`chown.c:267-274`, `main`'s `argc - optind < (reference_file ? 1 : 2)`).
//     `parse()` splits them as GNU does.

/// The option ids, as in upstream `src/uucore/src/lib/features/perms.rs` (`mod options`,
/// lines 816-843).
mod options {
    pub const HELP: &str = "help";
    pub const CHANGES: &str = "changes";
    pub const DEREFERENCE: &str = "dereference";
    pub const FROM: &str = "from";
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

/// GNU's `long_options` names in table order (`chown.c:53-67`), with whether each takes
/// an argument (`required_argument` for `--from` and `--reference`). [`scan`] uses it to
/// know which argument a `--…` consumed; the core uses the declaration order for
/// glibc's ambiguity list.
const LONG_OPTIONS: &[(&str, bool)] = &[
    ("recursive", false),
    ("changes", false),
    ("dereference", false),
    ("from", true),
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
/// `bit_flags` variable (`chown.c:169-181`): `FTS_COMFOLLOW | FTS_PHYSICAL`,
/// `FTS_LOGICAL`, `FTS_PHYSICAL`.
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
pub struct ChownArgs {
    /// The `OWNER[:[GROUP]]` / `:GROUP` operand, as the user wrote it. `None` with
    /// `--reference`.
    pub spec: Option<OsString>,
    /// The FILE operands, in GNU's order.
    pub files: Vec<OsString>,
    pub reference: Option<OsString>,
    /// `--from=CURRENT_OWNER:CURRENT_GROUP`, as the user wrote it.
    pub from: Option<OsString>,
    pub recursive: bool,
    /// `--preserve-root`, last of the pair (`chown.c:183-187`: both write one variable).
    pub preserve_root: bool,
    /// Whether `--no-preserve-root` was the last of the pair given, as opposed to the
    /// default being untouched.
    pub no_preserve_root: bool,
    /// `-c`: report only the files whose ownership changed. With `-v` the last of the
    /// two wins, as in GNU (`chown.c:211-217` writes one `verbosity` variable).
    pub changes: bool,
    /// `-v`: report every file processed.
    pub verbose: bool,
    /// `-f`/`--silent`/`--quiet`: suppress the error messages. Not the `-v` lines, and
    /// not the exit status (`chown-core.c:378`, `chopt.force_silent`).
    pub silent: bool,
    /// The last of `-h` / `--dereference`: `Some(true)` affects the referent of a link,
    /// `Some(false)` the link, and `None` takes the default, which `-R` changes
    /// (`chown.c:190-208`).
    pub dereference: Option<bool>,
    /// The last of `-H`, `-L`, `-P`, if any.
    pub traverse: Option<Traverse>,
    /// A numeric `OWNER`/`GROUP` in the spec, which is known without the user database.
    /// Only the actions report it (`src/actions.rs`); `run()` resolves the spec itself.
    pub numeric_ids: (Option<u32>, Option<u32>),
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("chown")
        .version(<crate::Chown as AppletImpl>::META.version)
        .about(
            "Change the owner and/or group of each FILE to OWNER and/or GROUP.\n\
             With --reference, change the owner and group of each FILE to those of RFILE.",
        )
        .override_usage(
            "chown [OPTION]... [OWNER][:[GROUP]] FILE...\n  \
             or:  chown [OPTION]... --reference=RFILE FILE...",
        )
        .after_help(
            "Owner is unchanged if missing.  Group is unchanged if missing, but changed\n\
             to login group if implied by a ':' following a symbolic OWNER.\n\
             OWNER and GROUP may be numeric as well as symbolic.",
        )
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated option (`chown -f -f 1000 f`); upstream does the same.
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's `long_options` order (`chown.c:53-67`).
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
            Arg::new(FROM)
                .long(FROM)
                .value_name("CURRENT_OWNER:CURRENT_GROUP")
                // glibc takes the next word as the value of a `required_argument` long
                // option whatever it looks like.
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("change the owner and/or group of each file only if its current owner and/or group match those specified here.  Either may be omitted, in which case a match is not required for the omitted attribute"),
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
                .help("use RFILE's owner and group rather than specifying OWNER:GROUP values.  RFILE is always dereferenced."),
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
        // `-H`, `-L`, `-P`: GNU's own spellings and help text (`chown.c:97-107`); they
        // take no value and have no long name.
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
/// optstring `"HLPRcfhv"` (`chown.c:196`): every option is a flag, the long ones
/// permute among the operands, and `-H`, `-L`, `-P`, `-h`, `--dereference`, `-c`, `-v`,
/// `--preserve-root` and `--no-preserve-root` each write one variable, so the **last**
/// occurrence of each group decides.
///
/// Fresh, not upstream: `ArgMatches` keeps values, not the order the options came in, so
/// it cannot answer "which of `-v` and `-c` was last". Upstream has the same problem and
/// solves it the same way, by walking `args` before clap (`perms.rs:907-920` scans for
/// `--reference` and `--help`). GNU's own rule is the assignments in its option loop
/// (`chown.c:169-221`).
/// GNU's `enum { V_off, V_changes_only, V_high }` (`src/chown-core.h`), the one variable
/// `-c` and `-v` write.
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

/// `main`'s order after the option loop (`chown.c:231-276`): the `-R --dereference`
/// contradiction, then the missing operand. `run()` continues it with `--from`,
/// `--reference` and the owner spec (see `src/run.rs`).
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<ChownArgs, UsageError> {
    use options::*;
    let s = scan(&c.args);

    let reference = m.get_one::<OsString>(REFERENCE).cloned();
    let from = m.get_one::<OsString>(FROM).cloned();
    let recursive = m.get_flag(RECURSIVE);

    // chown.c:231-241: with `-R` and no `-H`/`-L`, `--dereference` has nothing to
    // traverse; the message has no "Try" line and the status is 1
    // (`error (EXIT_FAILURE, 0, …)`). Measured: `chown -R --dereference 1000 f`.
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

    // chown.c:267-274: two operands without `--reference` (the spec and a file), one
    // with it.
    let need = if reference.is_some() { 1 } else { 2 };
    if s.operands.len() < need {
        // `argc <= optind` is the plain form; the other names the last operand, which
        // glibc's permutation has moved to the end (`argv[argc - 1]`, `chown.c:271`).
        return Err(match s.operands.last() {
            None => UsageError::new("missing operand"),
            Some(last) => UsageError::new(format!(
                "missing operand after {}",
                quote_name(last, QuoteStyle::Locale)
            )),
        });
    }

    let (spec, files) = match &reference {
        Some(_) => (None, s.operands.clone()),
        None => (Some(s.operands[0].clone()), s.operands[1..].to_vec()),
    };

    let spec_text = spec.as_ref().and_then(|o| o.to_str().map(str::to_string));
    Ok(ChownArgs {
        numeric_ids: spec_text
            .as_deref()
            .map(numeric_ids_of_spec)
            .unwrap_or((None, None)),
        spec,
        files,
        reference,
        from,
        recursive,
        preserve_root: s.preserve_root.unwrap_or(false),
        no_preserve_root: s.preserve_root == Some(false),
        changes: s.verbosity == Some(Verbosity::Changes),
        verbose: s.verbosity == Some(Verbosity::High),
        silent: m.get_flag(SILENT) || m.get_flag(QUIET),
        dereference: s.dereference,
        traverse: s.traverse,
    })
}

/// The ids a spec asks for when it spells them as numbers, which needs no database.
/// Only the `:` form is looked at: `OWNER.GROUP` is a name until the databases say
/// otherwise (`userspec.c:266-281`), so its ids are not known from the arguments.
/// `run()` does the full resolution; this is only for the action attributes.
fn numeric_ids_of_spec(spec: &str) -> (Option<u32>, Option<u32>) {
    let parse = |t: &str| crate::upstream::userspec::parse_id(t.as_bytes());
    match spec.find(':') {
        Some(i) => (
            parse(&spec[..i]),
            if i + 1 < spec.len() {
                parse(&spec[i + 1..])
            } else {
                None
            },
        ),
        None => (parse(spec), None),
    }
}

/// The operands of a parsed argument vector, for the unit tests.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> clap::ArgMatches {
    let mut argv: Vec<std::ffi::OsString> = vec!["chown".into()];
    argv.extend(args.iter().map(std::ffi::OsString::from));
    command()
        .try_get_matches_from(argv)
        .expect("valid arguments")
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "chown".into(),
        args: args.iter().map(std::ffi::OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<ChownArgs, UsageError> {
        let m = matches_for(args);
        parse(&m, &ctx_for(args))
    }

    fn ok(args: &[&str]) -> ChownArgs {
        p(args).unwrap_or_else(|e| panic!("{args:?}: {}", e.message))
    }

    /// The card's §2 first row: the spec is the first operand, the files the rest.
    #[test]
    fn the_spec_is_the_first_operand() {
        let a = ok(&["root", "f"]);
        assert_eq!(a.spec.as_deref(), Some(std::ffi::OsStr::new("root")));
        assert_eq!(a.files, vec![std::ffi::OsString::from("f")]);
        let a = ok(&["root:staff", "f", "g"]);
        assert_eq!(a.spec.as_deref(), Some(std::ffi::OsStr::new("root:staff")));
        assert_eq!(a.files, vec![OsString::from("f"), OsString::from("g")]);
        let a = ok(&[":staff", "f"]);
        assert_eq!(a.spec.as_deref(), Some(std::ffi::OsStr::new(":staff")));
        // glibc permutes: an option after an operand is still an option.
        let a = ok(&["root", "f", "-R"]);
        assert_eq!(a.files, vec![OsString::from("f")]);
        assert!(a.recursive);
        // `-` is an operand, and so is anything after `--`.
        let a = ok(&["--", "-R", "f"]);
        assert_eq!(a.spec.as_deref(), Some(std::ffi::OsStr::new("-R")));
        assert_eq!(a.files, vec![OsString::from("f")]);
        let a = ok(&["root", "-"]);
        assert_eq!(a.files, vec![OsString::from("-")]);
    }

    /// Every in-scope flag, alone.
    #[test]
    fn each_flag_alone() {
        let a = ok(&["-R", "root", "f"]);
        assert!(a.recursive);
        let a = ok(&["--recursive", "root", "f"]);
        assert!(a.recursive);
        let a = ok(&["-c", "root", "f"]);
        assert!(a.changes && !a.verbose);
        let a = ok(&["-v", "root", "f"]);
        assert!(a.verbose && !a.changes);
        let a = ok(&["-f", "root", "f"]);
        assert!(a.silent);
        let a = ok(&["--silent", "root", "f"]);
        assert!(a.silent);
        let a = ok(&["--quiet", "root", "f"]);
        assert!(a.silent);
        let a = ok(&["-h", "root", "f"]);
        assert_eq!(a.dereference, Some(false));
        let a = ok(&["--no-dereference", "root", "f"]);
        assert_eq!(a.dereference, Some(false));
        let a = ok(&["--dereference", "root", "f"]);
        assert_eq!(a.dereference, Some(true));
        for (flag, want) in [
            ("-H", Traverse::Comfollow),
            ("-L", Traverse::Logical),
            ("-P", Traverse::Physical),
        ] {
            assert_eq!(ok(&[flag, "-R", "root", "f"]).traverse, Some(want));
        }
        let a = ok(&["--preserve-root", "-R", "root", "/"]);
        assert!(a.preserve_root && !a.no_preserve_root);
        let a = ok(&["--no-preserve-root", "-R", "root", "/"]);
        assert!(!a.preserve_root && a.no_preserve_root);
        let a = ok(&["--from=root", "root", "f"]);
        assert_eq!(a.from.as_deref(), Some(std::ffi::OsStr::new("root")));
        let a = ok(&["--reference=r", "f"]);
        assert_eq!(a.reference.as_deref(), Some(std::ffi::OsStr::new("r")));
        assert_eq!(a.spec, None, "--reference takes the place of the spec");
        assert_eq!(a.files, vec![OsString::from("f")]);
        let a = ok(&["--reference", "r", "f", "g"]);
        assert_eq!(a.reference.as_deref(), Some(std::ffi::OsStr::new("r")));
        assert_eq!(a.files, vec![OsString::from("f"), OsString::from("g")]);
    }

    /// Combined short options, long options with `=` and with a separate value,
    /// abbreviations, and `--`.
    #[test]
    fn clusters_equals_and_abbreviations() {
        let a = ok(&["-Rvh", "root", "f"]);
        assert!(a.recursive && a.verbose);
        assert_eq!(a.dereference, Some(false));
        let a = ok(&["-Rf", "root", "f"]);
        assert!(a.recursive && a.silent);
        let a = ok(&["--from=root:staff", "root", "f"]);
        assert_eq!(a.from.as_deref(), Some(std::ffi::OsStr::new("root:staff")));
        let a = ok(&["--from", "root:staff", "root", "f"]);
        assert_eq!(a.from.as_deref(), Some(std::ffi::OsStr::new("root:staff")));
        // an unambiguous abbreviation, as glibc allows (`--s f` in the reference reads
        // `--silent`)
        let a = ok(&["--si", "root", "f"]);
        assert!(a.silent);
        let a = ok(&["--fro=root", "root", "f"]);
        assert_eq!(a.from.as_deref(), Some(std::ffi::OsStr::new("root")));
    }

    /// Last one wins, for the option pairs that write one variable (`chown.c:169-221`).
    #[test]
    fn the_last_of_a_repeated_setting_wins() {
        for (args, want) in [
            (&["-v", "-c", "root", "f"][..], ('c', true, false)),
            (&["-c", "-v", "root", "f"][..], ('v', false, true)),
            (&["-cv", "root", "f"][..], ('v', false, true)),
            (&["-vc", "root", "f"][..], ('c', true, false)),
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
    /// (`chown.c:267-274`, `usage (EXIT_FAILURE)`); measured against the reference.
    #[test]
    fn missing_operands_are_gnus() {
        let e = p(&[]).expect_err("no operand");
        assert_eq!(e.message, "missing operand");
        assert_eq!(e.code, None, "chown's USAGE_EXIT is 1");
        assert!(e.hint);
        let e = p(&["f"]).expect_err("one operand");
        assert_eq!(e.message, "missing operand after ‘f’");
        let e = p(&["root", "-R"]).expect_err("an option is not an operand");
        assert_eq!(e.message, "missing operand after ‘root’");
        // `--reference` needs one operand, not two
        assert!(p(&["--reference=r", "f"]).is_ok());
        let e = p(&["--reference", "r"]).expect_err("its value is not a file");
        assert_eq!(e.message, "missing operand");
        // a spec that is not a name still needs a file
        let e = p(&["nouser"]).expect_err("one operand");
        assert_eq!(e.message, "missing operand after ‘nouser’");
    }

    /// `-R --dereference` without `-H` or `-L`: GNU's line, no Try, status 1
    /// (`chown.c:231-241`).
    #[test]
    fn dereference_with_recursive_is_fatal() {
        for args in [
            &["-R", "--dereference", "root", "f"][..],
            &["-R", "-h", "--dereference", "root", "f"][..],
            &["-R", "-P", "--dereference", "root", "f"][..],
            &["--recursive", "--dereference", "root", "f"][..],
        ] {
            let e = p(args).expect_err("{args:?}");
            assert_eq!(e.message, "-R --dereference requires either -H or -L");
            assert_eq!(e.code, Some(1));
            assert!(!e.hint, "GNU prints no Try line here");
        }
        // `-H` and `-L` answer it, and without `-R` it is simply the default.
        assert!(p(&["-R", "-H", "--dereference", "root", "f"]).is_ok());
        assert!(p(&["-R", "-L", "--dereference", "root", "f"]).is_ok());
        assert!(p(&["--dereference", "root", "f"]).is_ok());
    }

    /// The action attributes: a numeric id is known from the arguments alone.
    #[test]
    fn numeric_ids_are_known_without_the_databases() {
        assert_eq!(ok(&["1000", "f"]).numeric_ids, (Some(1000), None));
        assert_eq!(ok(&["1000:50", "f"]).numeric_ids, (Some(1000), Some(50)));
        assert_eq!(ok(&[":50", "f"]).numeric_ids, (None, Some(50)));
        assert_eq!(ok(&["root", "f"]).numeric_ids, (None, None));
        assert_eq!(ok(&["root:staff", "f"]).numeric_ids, (None, None));
        // `OWNER.` is the dot form, whose ids the arguments alone do not give.
        assert_eq!(ok(&["1000.", "f"]).numeric_ids, (None, None));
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
            "--from",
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
    }
}
