use crate::parser::{Expr, Syntax};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). Upstream `uu_app()` (`src/uu/test/src/main.rs`) declares
// only the positional operands — GNU's `test` has no options at all: every argument is
// data (`VERBATIM_ARGS`), because `-eq`, `-f`, `--help`, `( … ` are all operands and a
// getopt-style parser would eat them. The grammar, from GNU 9.4's `src/test.c`:
//   EXPRESSION — `!`, `-a`, `-o`, `( … )`, string `= == !=`, `-n -z`, integer
//                `-eq -ne -lt -le -gt -ge`, `-l STRING` as an integer operand (its
//                length), the file tests, `FILE1 -nt/-ot/-ef FILE2`
//   --help, --version — only when they are the **sole** argument, and then GNU (POSIX)
//                prints nothing and exits 0 (a one-word string is true); G12 round 1
//                (S1) chose that silence. The help text below stays for the `[` applet,
//                which GNU does honour the options on (NOTES.md).
// `<` and `>` are NOT operators in GNU 9.4 (measured: `test a < b` is
// `‘<’: binary operator expected`, exit 2), so they are not in scope.

/// What a lone `--help`/`--version` argument asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// One invocation of `test` (or, later, `[`): the arguments, and what they parse to.
#[derive(Clone, Debug)]
pub struct TestArgs {
    /// The name the applet was invoked as (`ParseCtx::prog`): the syntax-error prefix,
    /// GNU's `program_name` (G12 round 1 nit: `test:` was hard-coded; `[` prints `[:`).
    pub prog: String,
    /// The arguments as given (with the trailing `]` when `bracket`).
    pub operands: Vec<OsString>,
    /// Set when the only argument was `--help` or `--version`.
    pub display: Option<Display>,
    /// GNU's `main` LBRACKET branch: the last argument must be `]`, and `--help`/
    /// `--version` are recognized only in the sole-argument form. The dispatcher has no
    /// second applet name yet, so `parse()` always sets this `false`; the logic and its
    /// unit tests are here so `[` is a one-line registration later (NOTES.md).
    pub bracket: bool,
    /// `ParseCtx::stdin_tty`, carried for `-t 0` (the `tty` applet's rule): whether this
    /// stage reads a terminal, which the core knows but `RunCtx` does not carry.
    pub stdin_tty: bool,
    /// The parse of the expression to evaluate (GNU's grammar; `src/upstream/test.rs`).
    /// A syntax error is stored, not raised: `run()` prints it as `test: <msg>` and
    /// exits 2, which the core's `UsageError` would not word.
    pub parsed: Result<Expr, Syntax>,
}

// upstream: src/uu/test/src/main.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`,
// adapted): no options are declared, because every argument is data (`VERBATIM_ARGS`,
// card §2) and clap would otherwise eat `-eq`/`-f`/`(`. The positional is not read by
// `parse()` (the arguments come from `ctx.args`); it is what makes the core's clap pass
// accept every argument vector instead of reporting "unknown argument".
pub fn command() -> clap::Command {
    clap::Command::new("test")
        .about("Evaluate a conditional expression and exit with its status.")
        .infer_long_args(true)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new("operands")
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
}

// upstream: src/uu/test/src/main.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`,
// adapted): the parse is GNU's `posixtest`/`expr` walk (`src/upstream/test.rs`); the
// result goes in `TestArgs`, and messages are written in `run()`.
pub fn parse(_: &clap::ArgMatches, ctx: &ParseCtx) -> Result<TestArgs, UsageError> {
    // A `VERBATIM_ARGS` applet reads its arguments here, not from the clap matches
    // (04 §8, api-0.3): clap is not a GNU parser and would drop a leading `--`.
    let all: &[OsString] = &ctx.args;
    let bracket = false; // only `test` is registered; see `TestArgs::bracket`
    let (operands, display, stored_err) = match bracket_then_display(all, bracket) {
        Read::Display(d) => (Vec::new(), Some(d), None),
        Read::Operands(v) => (v, None, None),
        Read::Syntax(e) => (all.to_vec(), None, Some(e)),
    };
    let parsed = match stored_err {
        Some(e) => Err(e),
        None if display.is_some() => Ok(Expr::Lit(false)),
        None => crate::parser::parse(&operands),
    };
    Ok(TestArgs {
        // GNU's `program_name`: argv[0] as invoked. `ParseCtx::prog` is empty only in
        // hand-made contexts (unit tests set it); the applet's own name is the answer.
        prog: if ctx.prog.is_empty() {
            crate::Test::META.name.to_string()
        } else {
            ctx.prog.clone()
        },
        operands,
        display,
        bracket,
        stdin_tty: ctx.stdin_tty,
        parsed,
    })
}

/// What [`bracket_then_display`] resolved the argument vector to.
enum Read {
    /// A lone `--help`/`--version` (GNU: print it, exit 0).
    Display(Display),
    /// The expression operands.
    Operands(Vec<OsString>),
    /// The `[` form's syntax error (`missing ‘]’`).
    Syntax(Syntax),
}

/// GNU's `main`: the lone `--help`/`--version` check (both forms), the LBRACKET
/// `]`-stripping, then the expression parse.
fn bracket_then_display(all: &[OsString], bracket: bool) -> Read {
    if all.len() == 1 {
        let only = all[0].as_encoded_bytes();
        if only == b"--help" {
            return Read::Display(Display::Help);
        }
        if only == b"--version" {
            return Read::Display(Display::Version);
        }
    }
    if bracket {
        let last_ok = all.last().is_some_and(|o| o.as_encoded_bytes() == b"]");
        if !last_ok {
            // `[` with anything but a trailing `]`: `missing ‘]’`, exit 2.
            return Read::Syntax(Syntax(format!(
                "missing {}",
                quote_name(OsStr::new("]"), QuoteStyle::Locale)
            )));
        }
        return Read::Operands(all[..all.len() - 1].to_vec());
    }
    Read::Operands(all.to_vec())
}

/// The help text kept for the `[` applet (GNU: "[ honors the --help and --version
/// options, but test does not"). `test` itself prints nothing for a lone `--help`
/// (G12 round 1 S1; NOTES.md), so nothing calls this until `[` is registered.
#[allow(dead_code)] // used by the `[` applet when it is registered (NOTES.md)
pub fn help_text() -> String {
    const GRAMMAR: &str = "\
Usage: test EXPRESSION
  or:  test
  or:  [ EXPRESSION ]
  or:  [ ]
  or:  [ OPTION
Exit with the status determined by EXPRESSION.

      --help        display this help and exit
      --version     output version information and exit

An omitted EXPRESSION defaults to false.  Otherwise,
EXPRESSION is true or false and sets exit status.  It is one of:

  ( EXPRESSION )               EXPRESSION is true
  ! EXPRESSION                 EXPRESSION is false
  EXPRESSION1 -a EXPRESSION2   both EXPRESSION1 and EXPRESSION2 are true
  EXPRESSION1 -o EXPRESSION2   either EXPRESSION1 or EXPRESSION2 is true

  -n STRING            the length of STRING is nonzero
  STRING               equivalent to -n STRING
  -z STRING            the length of STRING is zero
  STRING1 = STRING2    the strings are equal
  STRING1 != STRING2   the strings are not equal

  INTEGER1 -eq INTEGER2   INTEGER1 is equal to INTEGER2
  INTEGER1 -ge INTEGER2   INTEGER1 is greater than or equal to INTEGER2
  INTEGER1 -gt INTEGER2   INTEGER1 is greater than INTEGER2
  INTEGER1 -le INTEGER2   INTEGER1 is less than or equal to INTEGER2
  INTEGER1 -lt INTEGER2   INTEGER1 is less than INTEGER2
  INTEGER1 -ne INTEGER2   INTEGER1 is not equal to INTEGER2

  FILE1 -ef FILE2   FILE1 and FILE2 have the same device and inode numbers
  FILE1 -nt FILE2   FILE1 is newer (modification date) than FILE2
  FILE1 -ot FILE2   FILE1 is older than FILE2

  -b FILE     FILE exists and is block special
  -c FILE     FILE exists and is character special
  -d FILE     FILE exists and is a directory
  -e FILE     FILE exists

  -f FILE     FILE exists and is a regular file
  -g FILE     FILE exists and is set-group-ID
  -G FILE     FILE exists and is owned by the effective group ID
  -h FILE     FILE exists and is a symbolic link (same as -L)
  -k FILE     FILE exists and has its sticky bit set

  -L FILE     FILE exists and is a symbolic link (same as -h)
  -N FILE     FILE exists and has been modified since it was last read
  -O FILE     FILE exists and is owned by the effective user ID
  -p FILE     FILE exists and is a named pipe
  -r FILE     FILE exists and the user has read access
  -s FILE     FILE exists and has a size greater than zero

  -S FILE     FILE exists and is a socket
  -t FD       file descriptor FD is opened on a terminal
  -u FILE     FILE exists and its set-user-ID bit is set
  -w FILE     FILE exists and the user has write access
  -x FILE     FILE exists and the user has execute (or search) access

Except for -h and -L, all FILE-related tests dereference symbolic links.
Beware that parentheses need to be escaped (e.g., by backslashes) for shells.
INTEGER may also be -l STRING, which evaluates to the length of STRING.

NOTE: Binary -a and -o are inherently ambiguous.  Use 'test EXPR1 && test
EXPR2' or 'test EXPR1 || test EXPR2' instead.

NOTE: [ honors the --help and --version options, but test does not.
test treats each of those as it treats any other nonempty STRING.
";
    GRAMMAR.to_string()
}

/// The `--version` text kept for the `[` applet (as [`help_text`] is kept for it); `test`
/// prints nothing for a lone `--version` (G12 round 1 S1). The core's text (08 §2, api-0.137).
#[allow(dead_code)] // used by the `[` applet when it is registered (NOTES.md)
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Test as gvnix_applet_api::AppletImpl>::META)
}

/// What the core hands `parse()`: the arguments of this invocation, unmodified (04 §8).
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "test".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> TestArgs {
        let ctx = ctx_for(args);
        parse(
            &command().try_get_matches_from(["test"]).expect("clap"),
            &ctx,
        )
        .expect("parse")
    }

    #[test]
    fn a_lone_help_or_version_is_a_display_request() {
        assert_eq!(p(&["--help"]).display, Some(Display::Help));
        assert_eq!(p(&["--version"]).display, Some(Display::Version));
    }

    #[test]
    fn help_with_another_word_is_an_expression() {
        // `test --help x`: GNU says `missing argument after ‘x’`, exit 2 (measured).
        let a = p(&["--help", "x"]);
        assert_eq!(a.display, None);
        assert!(a.parsed.is_err());
    }

    #[test]
    fn every_option_shaped_word_is_a_plain_operand() {
        // `test -eq`: one word, non-empty, true (card §7 pitfall 1).
        let a = p(&["-eq"]);
        assert!(matches!(a.parsed, Ok(Expr::Lit(true))));
        // `test -f x`: two arguments — a unary operator, not a flag.
        let a = p(&["-f", "x"]);
        assert!(a.parsed.is_ok());
        // `test ( a` keeps the paren as data.
        assert!(p(&["( a"]).parsed.is_ok());
    }

    #[test]
    fn the_syntax_error_is_carried_not_raised() {
        let a = p(&["1", "-eq", "x"]);
        assert_eq!(
            a.parsed.unwrap_err().0,
            "invalid integer ‘x’",
            "GNU's wording (card §7 pitfall 3)"
        );
    }

    // The `[` form (card §1): not registered yet, so these test the logic directly.

    #[test]
    fn bracket_needs_a_trailing_rbracket() {
        // GNU: `[` with no `]` is `missing ‘]’`, exit 2.
        match bracket_then_display(&[OsString::from("a")], true) {
            Read::Syntax(e) => assert_eq!(e.0, "missing ‘]’"),
            _ => panic!("the missing ] must be a syntax error"),
        }
        // `[` alone: still `missing ‘]’`.
        assert!(matches!(bracket_then_display(&[], true), Read::Syntax(_)));
        // With `]`: the expression is everything before it.
        let all = vec![OsString::from("x"), OsString::from("]")];
        match bracket_then_display(&all, true) {
            Read::Operands(ops) => assert_eq!(ops, [OsString::from("x")]),
            _ => panic!("] stripped"),
        }
    }

    #[test]
    fn bracket_help_and_version_are_sole_argument_forms() {
        // `[ --help` prints usage; `[ --help ]` is an expression (`--help` a truthy word).
        assert!(matches!(
            bracket_then_display(&[OsString::from("--help")], true),
            Read::Display(Display::Help)
        ));
        let all = vec![OsString::from("--help"), OsString::from("]")];
        match bracket_then_display(&all, true) {
            Read::Operands(ops) => {
                let e = crate::parser::parse(&ops).expect("parses");
                assert!(matches!(e, Expr::Lit(true)));
            }
            _ => panic!("] stripped"),
        }
    }

    #[test]
    fn help_text_lists_the_options_g11_checks() {
        let t = help_text();
        assert!(t.contains("--help"), "G11: --help must list --help");
        assert!(t.contains("--version"), "G11: --help must list --version");
    }
}
