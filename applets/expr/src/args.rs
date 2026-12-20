use gvnix_applet_api::prelude::*;

// In-scope operands (spec card §2): `EXPRESSION…`, the operators of §7, and the
// keywords `match`, `substr`, `index`, `length`. `expr` has no options of its own:
// `--help`/`--version` are accepted only as the sole operand (pitfall 9), a first
// `--` is dropped, and every other argument — including anything starting with `-` —
// is an operand (`VERBATIM_ARGS`, like `printf`).

mod options {
    pub const EXPRESSION: &str = "EXPRESSION";
}

/// What a lone `--help`/`--version` argument asks for (GNU prints it and exits 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct ExprArgs {
    /// Set when the only argument is `--help` or `--version`.
    pub display: Option<Display>,
    /// The EXPRESSION operands (GNU's `argv[1..]`), after the leading-`--` rule.
    pub operands: Vec<OsString>,
}

// upstream: src/uu/expr/src/expr.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`,
// adapted). Same `EXPRESSION` positional and the disabled clap help/version flags, with
// two changes, both marked below: `--help`/`--version` are not declared as clap actions,
// because GNU accepts them only as the single argument and every other argument is data
// (`VERBATIM_ARGS`, 04 §8) — clap would print its own text for `expr --help x`; and
// `trailing_var_arg`/`allow_hyphen_values` keep the whole vector as operands so the
// core's clap pass accepts any argument vector (`expr -1 + 1` is operands, not options).
// The positional is never read by `parse()`: the operands come from `ctx.args` (api-0.3).
pub fn command() -> clap::Command {
    clap::Command::new("expr")
        .about("Print the value of EXPRESSION to standard output.")
        .override_usage("Usage: expr EXPRESSION\n  or:  expr OPTION")
        .infer_long_args(true)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(options::EXPRESSION)
                .num_args(0..)
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true),
        )
}

/// The text of `expr --help` (stdout, exit 0): GNU coreutils 9.4's, verbatim.
pub fn help_text() -> String {
    ("Usage: expr EXPRESSION\n\
         \x20 or:  expr OPTION\n\
         \n\
         \x20     --help        display this help and exit\n\
         \x20     --version     output version information and exit\n\
         \n\
         Print the value of EXPRESSION to standard output.  A blank line below\n\
         separates increasing precedence groups.  EXPRESSION may be:\n\
         \n\
         \x20 ARG1 | ARG2       ARG1 if it is neither null nor 0, otherwise ARG2\n\
         \n\
         \x20 ARG1 & ARG2       ARG1 if neither argument is null or 0, otherwise 0\n\
         \n\
         \x20 ARG1 < ARG2       ARG1 is less than ARG2\n\
         \x20 ARG1 <= ARG2      ARG1 is less than or equal to ARG2\n\
         \x20 ARG1 = ARG2       ARG1 is equal to ARG2\n\
         \x20 ARG1 != ARG2      ARG1 is unequal to ARG2\n\
         \x20 ARG1 >= ARG2      ARG1 is greater than or equal to ARG2\n\
         \x20 ARG1 > ARG2       ARG1 is greater than ARG2\n\
         \n\
         \x20 ARG1 + ARG2       arithmetic sum of ARG1 and ARG2\n\
         \x20 ARG1 - ARG2       arithmetic difference of ARG1 and ARG2\n\
         \n\
         \x20 ARG1 * ARG2       arithmetic product of ARG1 and ARG2\n\
         \x20 ARG1 / ARG2       arithmetic quotient of ARG1 divided by ARG2\n\
         \x20 ARG1 % ARG2       arithmetic remainder of ARG1 divided by ARG2\n\
         \n\
         \x20 STRING : REGEXP   anchored pattern match of REGEXP in STRING\n\
         \n\
         \x20 match STRING REGEXP        same as STRING : REGEXP\n\
         \x20 substr STRING POS LENGTH   substring of STRING, POS counted from 1\n\
         \x20 index STRING CHARS         index in STRING where any CHARS is found, or 0\n\
         \x20 length STRING              length of STRING\n\
         \x20 + TOKEN                    interpret TOKEN as a string, even if it is a\n\
         \x20                              keyword like 'match' or an operator like '/'\n\
         \n\
         \x20 ( EXPRESSION )             value of EXPRESSION\n\
         \n\
         Beware that many operators need to be escaped or quoted for shells.\n\
         Comparisons are arithmetic if both ARGs are numbers, else lexicographical.\n\
         Pattern matches return the string matched between \\( and \\) or null; if\n\
         \\( and \\) are not used, they return the number of characters matched or 0.\n\
         \n\
         Exit status is 0 if EXPRESSION is neither null nor 0, 1 if EXPRESSION is null\n\
         or 0, 2 if EXPRESSION is syntactically invalid, and 3 if an error occurred.\n\
         \n\
         GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n\
         Report any translation bugs to <https://translationproject.org/team/>\n\
         Full documentation <https://www.gnu.org/software/coreutils/expr>\n\
         or available locally via: info '(coreutils) expr invocation'\n")
        .to_owned()
}

/// The text of `expr --version` (stdout, exit 0): gvnix's, as every applet's (08 §2; Claude
/// 2026-12-07: GNU's text named GNU's authors and the FSF's copyright for this program).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Expr as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/expr/src/expr.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`'s `--help`/`--version` handling), adapted: the operands are taken from
// `ctx.args` instead of the clap matches, following GNU 9.4's `expr.c` `main` exactly —
// `--help`/`--version` only when they are the sole argument, then one leading `--` is
// dropped, then a missing operand is the usage error (exit 2, `USAGE_EXIT`).
pub fn parse(_: &clap::ArgMatches, ctx: &ParseCtx) -> Result<ExprArgs, UsageError> {
    let all: &[OsString] = &ctx.args;

    if all.len() == 1 {
        // GNU: only the exact strings, and only alone (`expr --help x` is operands).
        match all[0].as_encoded_bytes() {
            b"--help" => {
                return Ok(ExprArgs {
                    display: Some(Display::Help),
                    operands: Vec::new(),
                });
            }
            b"--version" => {
                return Ok(ExprArgs {
                    display: Some(Display::Version),
                    operands: Vec::new(),
                });
            }
            _ => {}
        }
    }

    // GNU 9.4 `expr.c`: one leading `--` ends the options; past it every operand is
    // data (`expr -- --help` prints `--help`, spec card §7.9).
    let skip = usize::from(all.first().is_some_and(|a| a.as_encoded_bytes() == b"--"));
    let operands = &all[skip..];
    if operands.is_empty() {
        // `expr: missing operand` + `Try 'expr --help' for more information.` (exit 2).
        return Err(UsageError::new("missing operand"));
    }
    Ok(ExprArgs {
        display: None,
        operands: operands.to_vec(),
    })
}

/// The arguments the core hands `parse()` (test helper, 04 §8).
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&[u8]]) -> ParseCtx {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    ParseCtx {
        prog: "expr".into(),
        args: args
            .iter()
            .map(|a| OsString::from_vec(a.to_vec()))
            .collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` (it always runs clap first).
#[cfg(test)]
pub(crate) fn matches_for(args: &[&[u8]]) -> ArgMatches {
    use std::os::unix::ffi::OsStringExt;
    let argv: Vec<OsString> = std::iter::once(OsString::from("expr"))
        .chain(args.iter().map(|a| OsString::from_vec(a.to_vec())))
        .collect();
    command()
        .try_get_matches_from(argv)
        .expect("expr accepts every argument vector")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(args: &[&[u8]]) -> ExprArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    #[test]
    fn lone_help_and_version_are_options() {
        assert_eq!(e(&[b"--help"]).display, Some(Display::Help));
        assert_eq!(e(&[b"--version"]).display, Some(Display::Version));
        // Everything else is an operand (spec card §7.9).
        assert_eq!(e(&[b"--help", b"x"]).display, None);
        assert_eq!(e(&[b"--help", b"x"]).operands, vec![os("--help"), os("x")]);
        assert_eq!(
            e(&[b"-1", b"+", b"1"]).operands,
            vec![os("-1"), os("+"), os("1")]
        );
    }

    #[test]
    fn one_leading_dash_dash_is_dropped() {
        let a = e(&[b"--", b"1"]);
        assert_eq!(a.operands, vec![os("1")]);
        let a = e(&[b"--", b"--help"]);
        assert_eq!(a.operands, vec![os("--help")]);
        let a = e(&[b"--", b"--"]);
        assert_eq!(a.operands, vec![os("--")]);
        assert!(parse(&matches_for(&[]), &ctx_for(&[])).is_err());
    }

    fn os(s: &str) -> OsString {
        OsString::from(s)
    }
}

#[cfg(test)]
mod text_tests {
    use super::*;

    #[test]
    fn help_is_gnus_and_version_is_gvnixs() {
        // --help: GNU coreutils 9.4's text (spec card §7.9); --version: gvnix's (08 §2).
        assert!(help_text().starts_with("Usage: expr EXPRESSION\n"));
        assert!(help_text().contains("substr STRING POS LENGTH"));
        assert!(
            help_text().contains("GNU coreutils 9.4 online help")
                || help_text().contains("GNU coreutils online help")
        );
        assert!(version_text().starts_with("expr (gvnix, GNU coreutils compatible) 9.4\n"));
        assert!(version_text().contains("License GPLv3+"));
        assert!(!version_text().contains("Free Software Foundation"));
    }
}
