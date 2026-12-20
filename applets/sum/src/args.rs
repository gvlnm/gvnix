use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2), all of them this applet's `parse` implements. The option
// loop is small enough to live here (there is no family to delegate to: the core's
// `checksum` module has no `Family::Sum`, so `sum` reuses only its two hashers,
// `Algo::Bsd` and `Algo::Sysv`):
//
//   FILE…            the operands, in order; none, or `-`, is the stage input
//   -r               the BSD algorithm (the default)
//   -s, --sysv       the System V algorithm
//   --help, --version  GNU's `--help` text, gvnix's `--version` (NOTES.md, "Deliberate
//                     deviations")
//
// Out of scope (spec card §3): none. Every GNU option for this command is in scope.

/// This applet's arguments: the operands, the algorithm the last of `-r`/`-s` chose, and
/// what `--help`/`--version` short-circuit to.
#[derive(Clone, Debug)]
pub struct SumArgs {
    /// The operands as given. Empty means the stage input.
    pub operands: Vec<OsString>,
    /// `Some` for `--help`/`--version`, which write bytes rather than rows.
    pub display: Option<Display>,
    /// The System V algorithm (`-s`/`--sysv` won over `-r`); `false` is BSD, the default.
    pub sysv: bool,
}

/// What `--help`/`--version` short-circuit the run to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

fn flag(
    id: &'static str,
    short: Option<char>,
    long: Option<&'static str>,
    help: &'static str,
) -> Arg {
    let mut a = Arg::new(id).action(ArgAction::SetTrue).help(help);
    if let Some(c) = short {
        a = a.short(c);
    }
    if let Some(l) = long {
        a = a.long(l);
    }
    a
}

/// The program's clap command. GNU has no `-h`/`-V`, and `--help` prints GNU's text, not
/// clap's, so clap's own two are off; the core still treats a flag with the id `help` or
/// `version` as ending option processing (api-0.4). `infer_long_args` matches a unique
/// abbreviation of a long option, as GNU's `getopt_long` does, and `args_override_self`
/// lets GNU take any option again (`sum -r -r` is still BSD).
pub fn command() -> clap::Command {
    clap::Command::new("sum")
        .override_usage("Usage: sum [OPTION]... [FILE]...")
        .about("Print or check BSD (16-bit) checksums.")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        .args_override_self(true)
        .arg(flag(
            "r",
            Some('r'),
            None,
            "use BSD sum algorithm (the default), use 1K blocks",
        ))
        .arg(flag(
            "sysv",
            Some('s'),
            Some("sysv"),
            "use System V sum algorithm, use 512 bytes blocks",
        ))
        .arg(flag(
            "help",
            None,
            Some("help"),
            "display this help and exit",
        ))
        .arg(flag(
            "version",
            None,
            Some("version"),
            "output version information and exit",
        ))
        .arg(
            Arg::new("operands")
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// The algorithm of the last of `-r`/`-s`/`--sysv` in argv order, as GNU's option loop
/// reads it (spec card §7 pitfall 3: `-sr` is BSD, `-rs` is System V). clap has already
/// validated the arguments; this reads their *order* from the raw argv, the way `getopt`
/// does, because a short cluster (`-sr`) carries both flags at one argv position and
/// `ArgMatches::indices_of` cannot tell `-sr` from `-rs`.
fn sysv_of(c: &ParseCtx) -> bool {
    let mut sysv = false;
    for a in &c.args {
        let s = a.to_string_lossy(); // lint: allow(lossy) option names are ASCII
        if s == "--" {
            // Everything after `--` is an operand; the option loop has ended.
            break;
        }
        if let Some(long) = s.strip_prefix("--") {
            // `--sysv`, or a unique abbreviation of it (`infer_long_args`).
            if !long.is_empty() && "sysv".starts_with(long) {
                sysv = true;
            }
        } else if let Some(cluster) = s.strip_prefix('-').filter(|c| !c.is_empty()) {
            // A short cluster: each character is read left to right, the last one wins. A
            // lone `-` is the stage input, not a cluster (`filter` above).
            for ch in cluster.chars() {
                match ch {
                    'r' => sysv = false,
                    's' => sysv = true,
                    _ => {}
                }
            }
        }
    }
    sysv
}

/// `parse()`: `--help`/`--version` short-circuit whatever else is on the line, then the
/// operands and the algorithm the last of `-r`/`-s` chose.
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<SumArgs, UsageError> {
    if m.get_flag("help") {
        return Ok(SumArgs {
            operands: Vec::new(),
            display: Some(Display::Help),
            sysv: false,
        });
    }
    if m.get_flag("version") {
        return Ok(SumArgs {
            operands: Vec::new(),
            display: Some(Display::Version),
            sysv: false,
        });
    }
    Ok(SumArgs {
        operands: m
            .get_many::<OsString>("operands")
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
        display: None,
        sysv: sysv_of(c),
    })
}

/// The text of `sum --help` (stdout, exit 0): GNU 9.4's own, so the two agree byte for
/// byte. The golden case `sum-help` is recorded from the reference.
pub fn help_text() -> String {
    r#"Usage: sum [OPTION]... [FILE]...
Print or check BSD (16-bit) checksums.

With no FILE, or when FILE is -, read standard input.

  -r              use BSD sum algorithm (the default), use 1K blocks
  -s, --sysv      use System V sum algorithm, use 512 bytes blocks
      --help        display this help and exit
      --version     output version information and exit

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/sum>
or available locally via: info '(coreutils) sum invocation'
"#
    .to_string()
}

/// The text of `sum --version` (stdout, exit 0). GNU names its package; gvnix names
/// itself, as `cksum`, `sha256sum`, `date`, `uname` and `sleep` do (NOTES.md,
/// "Deliberate deviations").
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Sum as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    let cmd = command();
    let argv: Vec<OsString> = std::iter::once("sum")
        .chain(args.iter().copied())
        .map(OsString::from)
        .collect();
    cmd.try_get_matches_from(argv)
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "sum".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> SumArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    /// Spec card §2: the default is BSD, `-s`/`--sysv` choose System V.
    #[test]
    fn the_default_is_bsd_and_sysv_is_an_option() {
        assert!(!p(&["f"]).sysv);
        assert!(!p(&["-r", "f"]).sysv);
        assert!(p(&["-s", "f"]).sysv);
        assert!(p(&["--sysv", "f"]).sysv);
        // a unique abbreviation is `--sysv` (infer_long_args), as getopt_long matches it
        assert!(p(&["--sys", "f"]).sysv);
    }

    /// Spec card §7 pitfall 3: the last of `-r` and `-s` wins, in a cluster and across
    /// separate arguments alike.
    #[test]
    fn the_last_of_r_and_s_wins() {
        assert!(!p(&["-sr", "f"]).sysv, "-sr is BSD");
        assert!(p(&["-rs", "f"]).sysv, "-rs is System V");
        assert!(!p(&["-s", "-r", "f"]).sysv);
        assert!(p(&["-r", "-s", "f"]).sysv);
        assert!(
            !p(&["-rsr", "f"]).sysv,
            "the last character of -rsr is r: BSD"
        );
        assert!(p(&["-rss", "f"]).sysv, "the last character of -rss is s");
        assert!(!p(&["-srr", "f"]).sysv);
    }

    /// The operands are collected in order; `-` and `--` are operands, not options.
    #[test]
    fn operands_are_the_files() {
        let a = p(&["b", "a"]);
        assert_eq!(a.operands, vec![OsString::from("b"), OsString::from("a")]);
        let a = p(&["--", "-s"]);
        assert_eq!(
            a.operands,
            vec![OsString::from("-s")],
            "after --, -s is a file"
        );
        assert!(!a.sysv);
        let a = p(&["-"]);
        assert_eq!(a.operands, vec![OsString::from("-")]);
    }

    /// `--help`/`--version` short-circuit whatever else is on the line.
    #[test]
    fn display_wins() {
        assert_eq!(p(&["--help"]).display, Some(Display::Help));
        assert_eq!(p(&["--version", "-s", "f"]).display, Some(Display::Version));
        assert_eq!(p(&["f"]).display, None);
    }

    /// The help text lists every in-scope option and ends as GNU's does.
    #[test]
    fn help_lists_every_in_scope_option() {
        let h = help_text();
        for o in ["-r", "-s, --sysv", "--help", "--version"] {
            assert!(h.contains(o), "missing {o}");
        }
        assert!(h.starts_with("Usage: sum [OPTION]... [FILE]...\n"));
        assert!(h.ends_with("(coreutils) sum invocation'\n"));
        assert!(version_text().starts_with("sum (gvnix, GNU coreutils compatible) 9.4\n"));
    }

    /// The command is valid and GNU's option order is kept.
    #[test]
    fn command_is_valid() {
        command().debug_assert();
    }
}
