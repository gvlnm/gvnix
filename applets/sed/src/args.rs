//! The command line (GNU sed 4.9 `sed.c`). The script pieces (`-e`, `-f`, or the first
//! operand) keep their order; without `-f` the script is compiled here, so a script error is
//! reported before anything is read (and the `w` files are known to `actions()`); with
//! `-f` it is compiled by `run()` after reading the files.

use crate::compile::{self, Opts, Origin, Piece, Program};
use gvnix_applet_api::prelude::*;

/// A piece of the script as given.
#[derive(Clone, Debug)]
pub enum Src {
    Expr(Vec<u8>),
    File(OsString),
}

#[derive(Clone, Debug)]
pub struct SedArgs {
    pub srcs: Vec<Src>,
    /// The script, when it could be compiled here (no `-f`).
    pub program: Option<Program>,
    pub files: Vec<OsString>,
    pub quiet: bool,
    pub extended: bool,
    pub in_place: Option<OsString>,
    pub separate: bool,
    pub null_data: bool,
    pub unbuffered: bool,
    pub line_len: usize,
    pub posix: bool,
    pub utf8: bool,
}

// upstream: src/sed/mod.rs@3b464d115afddedf2271ff7b3d9564aa2103d752 (`uu_app`, adapted):
// the same options with GNU 4.9's help texts; `-i` takes its suffix only inline (GNU's
// `i::`), the script is the first operand when there is no -e/-f.
/// GNU sed 4.9's usage text (its `usage ()`), including its closing lines: a blank line,
/// the GNU sed home page and the general-help line (job 337: the release sweep measured GNU
/// ending its usage error with them; before, gvnix stopped at "…the standard input is
/// read.").
pub const USAGE: &str = "\
Usage: sed [OPTION]... {script-only-if-no-other-script} [input-file]...

  -n, --quiet, --silent
                 suppress automatic printing of pattern space
      --debug
                 annotate program execution
  -e script, --expression=script
                 add the script to the commands to be executed
  -f script-file, --file=script-file
                 add the contents of script-file to the commands to be executed
  --follow-symlinks
                 follow symlinks when processing in place
  -i[SUFFIX], --in-place[=SUFFIX]
                 edit files in place (makes backup if SUFFIX supplied)
  -l N, --line-length=N
                 specify the desired line-wrap length for the `l' command
  --posix
                 disable all GNU extensions.
  -E, -r, --regexp-extended
                 use extended regular expressions in the script
                 (for portability use POSIX -E).
  -s, --separate
                 consider files as separate rather than as a single,
                 continuous long stream.
      --sandbox
                 operate in sandbox mode (disable e/r/w commands).
  -u, --unbuffered
                 load minimal amounts of data from the input files and flush
                 the output buffers more often
  -z, --null-data
                 separate lines by NUL characters
      --help     display this help and exit
      --version  output version information and exit

If no -e, --expression, -f, or --file option is given, then the first
non-option argument is taken as the sed script to interpret.  All
remaining arguments are names of input files; if no input files are
specified, then the standard input is read.

GNU sed home page: <https://www.gnu.org/software/sed/>.
General help using GNU software: <https://www.gnu.org/gethelp/>.
";

pub fn command() -> clap::Command {
    let flag = |id: &'static str, short: Option<char>, long: &'static str, help: &'static str| {
        let mut a = Arg::new(id)
            .long(long)
            .action(ArgAction::SetTrue)
            .help(help);
        if let Some(s) = short {
            a = a.short(s);
        }
        a
    };
    clap::Command::new("sed")
        .version(<crate::Sed as AppletImpl>::META.version)
        .about("Stream editor for filtering and transforming text.")
        .override_usage("sed [OPTION]... {script-only-if-no-other-script} [input-file]...")
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            flag("quiet", Some('n'), "quiet", "suppress automatic printing of pattern space")
                .visible_alias("silent"),
        )
        .arg(flag("debug", None, "debug", "annotate program execution (not supported by gvnix yet)"))
        .arg(
            Arg::new("expression")
                .short('e')
                .long("expression")
                .value_name("script")
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("add the script to the commands to be executed"),
        )
        .arg(
            Arg::new("file")
                .short('f')
                .long("file")
                .value_name("script-file")
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("add the contents of script-file to the commands to be executed"),
        )
        .arg(flag(
            "follow-symlinks",
            None,
            "follow-symlinks",
            "follow symlinks when processing in place (not supported by gvnix yet)",
        ))
        .arg(
            Arg::new("in-place")
                .short('i')
                .long("in-place")
                .value_name("SUFFIX")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("")
                .value_parser(value_parser!(OsString))
                .help("edit files in place (makes backup if SUFFIX supplied)"),
        )
        .arg(
            Arg::new("line-length")
                .short('l')
                .long("line-length")
                .value_name("N")
                .help("specify the desired line-wrap length for the `l' command"),
        )
        .arg(flag("posix", None, "posix", "disable all GNU extensions."))
        .arg(
            flag(
                "regexp-extended",
                Some('E'),
                "regexp-extended",
                "use extended regular expressions in the script (for portability use POSIX -E).",
            )
            .short_alias('r'),
        )
        .arg(flag(
            "separate",
            Some('s'),
            "separate",
            "consider files as separate rather than as a single continuous long stream.",
        ))
        .arg(flag("sandbox", None, "sandbox", "operate in sandbox mode (disable e/r/w commands)."))
        .arg(flag(
            "unbuffered",
            Some('u'),
            "unbuffered",
            "load minimal amounts of data from the input files and flush the output buffers more often",
        ))
        .arg(flag("null-data", Some('z'), "null-data", "separate lines by NUL characters"))
        .arg(flag(
            "binary",
            Some('b'),
            "binary",
            "open files in binary mode (CR+LFs are not processed specially)",
        ))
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
            Arg::new("operands")
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "If no -e, --expression, -f, or --file option is given, then the first\n\
             non-option argument is taken as the sed script to interpret.  All\n\
             remaining arguments are names of input files; if no input files are\n\
             specified, then the standard input is read.\n\n\
             Commands: s y d D p P n N g G h H x b t T : q Q = a i c r R w W l F z { } #\n\
             Addresses: N  $  /re/  \\%re%  first~step  addr1,+N  addr1,~N  0,/re/  addr!\n\
             s flags: g p N i I m M w FILE.  Not in this build: the e command and s///e,\n\
             --sandbox, --follow-symlinks, --debug.",
        )
}

fn utf8_locale(env: &std::collections::BTreeMap<OsString, OsString>) -> bool {
    for k in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Some(v) = env.get(OsStr::new(k))
            && !v.is_empty()
        {
            let v = v.to_string_lossy().to_ascii_lowercase(); // lint: allow(lossy) locale names
            return v.contains("utf-8") || v.contains("utf8");
        }
    }
    false
}

/// The pieces in command-line order.
fn sources(m: &clap::ArgMatches) -> Vec<(usize, Src)> {
    let mut v: Vec<(usize, Src)> = Vec::new();
    if let (Some(vals), Some(idx)) = (
        m.get_many::<OsString>("expression"),
        m.indices_of("expression"),
    ) {
        for (s, i) in vals.zip(idx) {
            v.push((i, Src::Expr(s.as_encoded_bytes().to_vec())));
        }
    }
    if let (Some(vals), Some(idx)) = (m.get_many::<OsString>("file"), m.indices_of("file")) {
        for (s, i) in vals.zip(idx) {
            v.push((i, Src::File(s.clone())));
        }
    }
    v.sort_by_key(|(i, _)| *i);
    v
}

/// The pieces for the compiler; `files` reads a `-f` script.
pub fn pieces(
    srcs: &[Src],
    files: &mut dyn FnMut(&OsStr) -> Result<Vec<u8>, String>,
) -> Result<Vec<Piece>, String> {
    let mut v = Vec::new();
    let mut n = 0;
    for s in srcs {
        match s {
            Src::Expr(t) => {
                n += 1;
                v.push(Piece {
                    text: t.clone(),
                    origin: Origin::Expr(n),
                });
            }
            Src::File(f) => {
                let mut text = files(f)?;
                // a file's last newline ends its last line; it does not start another
                if text.last() == Some(&b'\n') {
                    text.pop();
                }
                v.push(Piece {
                    text,
                    origin: Origin::File(f.clone()),
                });
            }
        }
    }
    Ok(v)
}

/// An out-of-scope feature (spec card §3): refused with exit 1, without GNU's usage text
/// (it is no usage error).
pub fn unsupported(what: &str) -> UsageError {
    UsageError::fatal(format!("option '{what}' is not supported by gvnix yet"), 1)
}

/// A compile error as `parse()` reports it (or the out-of-scope `e`).
pub fn compile_error(msg: String) -> UsageError {
    if msg == compile::UNSUPPORTED_E {
        return unsupported("e");
    }
    let (m, code) = compile::split_error(&msg);
    UsageError::fatal(m, code)
}

pub fn opts(a: &SedArgs) -> Opts {
    Opts {
        extended: a.extended,
        utf8: a.utf8,
        posix: a.posix,
    }
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<SedArgs, UsageError> {
    for (id, name) in [
        ("debug", "--debug"),
        ("sandbox", "--sandbox"),
        ("follow-symlinks", "--follow-symlinks"),
    ] {
        if m.get_flag(id) {
            return Err(unsupported(name));
        }
    }
    let mut operands: Vec<OsString> = m
        .get_many::<OsString>("operands")
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let mut srcs: Vec<Src> = sources(m).into_iter().map(|(_, s)| s).collect();
    if srcs.is_empty() {
        if operands.is_empty() {
            // GNU: the usage text alone (see `usage_hint`)
            return Err(UsageError::new("").with_code(1));
        }
        srcs.push(Src::Expr(operands.remove(0).as_encoded_bytes().to_vec()));
    }
    let line_len = match m.get_one::<String>("line-length") {
        Some(s) => s
            .parse::<usize>()
            .map_err(|_| UsageError::fatal(format!("invalid line length: {}", quote_arg(s)), 1))?,
        None => 70,
    };
    let in_place = m.get_one::<OsString>("in-place").cloned();
    let mut a = SedArgs {
        srcs,
        program: None,
        files: operands,
        quiet: m.get_flag("quiet"),
        extended: m.get_flag("regexp-extended"),
        separate: m.get_flag("separate") || in_place.is_some(),
        in_place,
        null_data: m.get_flag("null-data"),
        unbuffered: m.get_flag("unbuffered"),
        line_len,
        posix: m.get_flag("posix"),
        utf8: utf8_locale(&c.env),
    };
    if a.srcs.iter().all(|s| matches!(s, Src::Expr(_))) {
        let p = pieces(&a.srcs, &mut |_| Ok(Vec::new())).map_err(compile_error)?;
        a.program = Some(compile::compile(&p, opts(&a)).map_err(compile_error)?);
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Result<SedArgs, String> {
        let args: Vec<OsString> = v.iter().map(OsString::from).collect();
        let mut argv = vec![OsString::from("sed")];
        argv.extend(
            gvnix_applet_api::getopt::OptTable::new(&command())
                .inline_optional_shorts(&args, &['i']),
        );
        let m = command()
            .try_get_matches_from(argv)
            .map_err(|e| e.to_string())?;
        parse(&m, &ParseCtx::default()).map_err(|e| e.message)
    }

    #[test]
    fn script_sources_and_order() {
        let x = a(&["p", "f1", "f2"]).unwrap();
        assert_eq!(x.files, ["f1", "f2"]);
        assert!(x.program.is_some());
        let x = a(&["-e", "p", "-f", "s.sed", "-e", "d", "f"]).unwrap();
        assert!(matches!(
            &x.srcs[..],
            [Src::Expr(_), Src::File(_), Src::Expr(_)]
        ));
        assert!(x.program.is_none());
        assert_eq!(x.files, ["f"]);
        let x = a(&["-i.bak", "s/a/b/", "f"]).unwrap();
        assert_eq!(x.in_place.as_deref(), Some(OsStr::new(".bak")));
        assert!(x.separate);
        let x = a(&["-i", "s/a/b/", "f"]).unwrap();
        assert_eq!(x.in_place.as_deref(), Some(OsStr::new("")));
        assert_eq!(x.files, ["f"]);
        let x = a(&["-nE", "--line-length=5", "p"]).unwrap();
        assert!(x.quiet && x.extended && x.line_len == 5);
    }

    #[test]
    fn errors() {
        assert_eq!(a(&[]).unwrap_err(), "");
        assert_eq!(
            a(&["s/a"]).unwrap_err(),
            "-e expression #1, char 3: unterminated `s' command"
        );
        assert!(a(&["--debug", "p"]).unwrap_err().contains("not supported"));
        assert!(a(&["e ls"]).unwrap_err().contains("not supported"));
    }
}
