use crate::upstream::{NumberingMode, OutputOptions};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2); `command()` starts from upstream `uu_app()`, with the long
// options in GNU `cat.c` `long_options` order so ambiguity messages match GNU:
//   -A, --show-all — same as -vET
//   -b, --number-nonblank — number non-empty lines; overrides -n
//   -e — same as -vE
//   -E, --show-ends — `$` at end of each line
//   -n, --number — number all lines
//   -s, --squeeze-blank — squeeze repeated empty lines
//   -t — same as -vT
//   -T, --show-tabs — TAB as `^I`
//   -u — ignored (POSIX)
//   -v, --show-nonprinting — `^` and `M-` notation
//   FILE… / - — operands; `-` = stdin, may repeat

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatArgs {
    pub operands: Vec<OsString>,
    pub opts: OutputOptions,
}

mod options {
    pub const FILE: &str = "file";
    pub const SHOW_ALL: &str = "show-all";
    pub const NUMBER_NONBLANK: &str = "number-nonblank";
    pub const SHOW_NONPRINTING_ENDS: &str = "e";
    pub const SHOW_ENDS: &str = "show-ends";
    pub const NUMBER: &str = "number";
    pub const SQUEEZE_BLANK: &str = "squeeze-blank";
    pub const SHOW_NONPRINTING_TABS: &str = "t";
    pub const SHOW_TABS: &str = "show-tabs";
    pub const SHOW_NONPRINTING: &str = "show-nonprinting";
    pub const IGNORED_U: &str = "u";
}

fn flag(id: &'static str, short: char, long: Option<&'static str>, help: &'static str) -> Arg {
    let a = Arg::new(id)
        .short(short)
        .help(help)
        .action(ArgAction::SetTrue);
    match long {
        Some(l) => a.long(l),
        None => a,
    }
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`, adapted:
// GNU long-option order, English help text, no uucore localization)
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("cat")
        .version(<crate::Cat as gvnix_applet_api::AppletImpl>::META.version)
        .about("Concatenate FILE(s) to standard output.\n\nWith no FILE, or when FILE is -, read standard input.")
        .override_usage("cat [OPTION]... [FILE]...")
        .infer_long_args(true)
        .args_override_self(true)
        // GNU cat has `--version` only: clap's default flag would add `-V`
        .disable_version_flag(true)
        .arg(
            Arg::new("version")
                .long("version")
                .action(ArgAction::Version)
                .help("output version information and exit"),
        )
        .arg(flag(NUMBER_NONBLANK, 'b', Some(NUMBER_NONBLANK), "number nonempty output lines, overrides -n"))
        .arg(flag(NUMBER, 'n', Some(NUMBER), "number all output lines"))
        .arg(flag(SQUEEZE_BLANK, 's', Some(SQUEEZE_BLANK), "suppress repeated empty output lines"))
        .arg(flag(SHOW_NONPRINTING, 'v', Some(SHOW_NONPRINTING), "use ^ and M- notation, except for LFD and TAB"))
        .arg(flag(SHOW_ENDS, 'E', Some(SHOW_ENDS), "display $ at end of each line"))
        .arg(flag(SHOW_TABS, 'T', Some(SHOW_TABS), "display TAB characters as ^I"))
        .arg(flag(SHOW_ALL, 'A', Some(SHOW_ALL), "equivalent to -vET"))
        .arg(flag(SHOW_NONPRINTING_ENDS, 'e', None, "equivalent to -vE"))
        .arg(flag(SHOW_NONPRINTING_TABS, 't', None, "equivalent to -vT"))
        .arg(flag(IGNORED_U, 'u', None, "(ignored)"))
        .arg(
            Arg::new(FILE)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain` option
// mapping, adapted)
pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<CatArgs, UsageError> {
    use options::*;
    let on = |id: &str| m.get_flag(id);
    let number = if on(NUMBER_NONBLANK) {
        NumberingMode::NonEmpty
    } else if on(NUMBER) {
        NumberingMode::All
    } else {
        NumberingMode::None
    };
    let show_nonprint = [
        SHOW_ALL,
        SHOW_NONPRINTING_ENDS,
        SHOW_NONPRINTING_TABS,
        SHOW_NONPRINTING,
    ]
    .iter()
    .any(|o| on(o));
    let show_ends = [SHOW_ENDS, SHOW_ALL, SHOW_NONPRINTING_ENDS]
        .iter()
        .any(|o| on(o));
    let show_tabs = [SHOW_ALL, SHOW_TABS, SHOW_NONPRINTING_TABS]
        .iter()
        .any(|o| on(o));
    Ok(CatArgs {
        operands: m
            .get_many::<OsString>(FILE)
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
        opts: OutputOptions {
            number,
            squeeze_blank: on(SQUEEZE_BLANK),
            show_tabs,
            show_ends,
            show_nonprint,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> CatArgs {
        let m = command().try_get_matches_from(std::iter::once("cat").chain(args.iter().copied()));
        parse(&m.expect("valid args"), &ParseCtx::default()).expect("parse")
    }

    #[test]
    fn every_flag() {
        let o = |a: &[&str]| p(a).opts;
        assert_eq!(
            o(&[]),
            OutputOptions {
                number: NumberingMode::None,
                squeeze_blank: false,
                show_tabs: false,
                show_ends: false,
                show_nonprint: false
            }
        );
        assert_eq!(o(&["-n"]).number, NumberingMode::All);
        assert_eq!(o(&["--number"]).number, NumberingMode::All);
        assert_eq!(o(&["-b"]).number, NumberingMode::NonEmpty);
        assert_eq!(
            o(&["-bn"]).number,
            NumberingMode::NonEmpty,
            "-b overrides -n"
        );
        assert_eq!(o(&["-nb"]).number, NumberingMode::NonEmpty);
        assert!(o(&["-s"]).squeeze_blank);
        assert!(o(&["--squeeze-blank"]).squeeze_blank);
        let a = o(&["-A"]);
        assert!(a.show_nonprint && a.show_ends && a.show_tabs);
        let e = o(&["-e"]);
        assert!(e.show_nonprint && e.show_ends && !e.show_tabs);
        let t = o(&["-t"]);
        assert!(t.show_nonprint && t.show_tabs && !t.show_ends);
        assert!(o(&["-E"]).show_ends && !o(&["-E"]).show_nonprint);
        assert!(o(&["-T"]).show_tabs);
        assert!(o(&["-v"]).show_nonprint);
        assert!(o(&["--show-nonprinting"]).show_nonprint);
        assert_eq!(o(&["-u"]), o(&[]), "-u is ignored");
    }

    #[test]
    fn abbreviations_operands_and_double_dash() {
        assert!(p(&["--show-a"]).opts.show_ends, "--show-a = --show-all");
        assert_eq!(
            p(&["--number"]).opts.number,
            NumberingMode::All,
            "an exact name beats a longer match"
        );
        assert!(
            command().try_get_matches_from(["cat", "--num"]).is_err(),
            "ambiguous, as in GNU"
        );
        let a = p(&["a", "-", "--", "-n"]);
        assert_eq!(
            a.operands,
            vec![OsString::from("a"), "-".into(), "-n".into()]
        );
        assert_eq!(a.opts.number, NumberingMode::None);
        assert!(
            p(&["-nn", "-n"]).opts.number == NumberingMode::All,
            "repeats are fine"
        );
    }

    #[test]
    fn invalid_flags_are_rejected() {
        assert!(command().try_get_matches_from(["cat", "-x"]).is_err());
        assert!(
            command()
                .try_get_matches_from(["cat", "--number=3"])
                .is_err()
        );
    }
}
