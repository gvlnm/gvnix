use crate::upstream::rev::options;
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()` (08 §1.1):
//   FILE…            — operands (upstream's positional arg)
//   -0, --zero       — NUL-terminated lines. The pinned util-linux 2.39.3 implements it
//                      (`rev -0` and `rev --zero` both work) even though `rev --help` does
//                      not list it, so it stays in scope.
// `-h/-V/--help/--version` are declared so the core handles them; util-linux has them.
// Nothing is out of scope for this applet (spec card §3), so `parse` never returns
// `UsageError::unsupported`.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RevOptions {
    /// `-0`: the line separator is NUL, not newline.
    pub zero: bool,
}

impl RevOptions {
    /// The byte that separates lines: what `Input::next_line` splits on and what the
    /// output puts back.
    pub fn term(&self) -> u8 {
        if self.zero { 0 } else { b'\n' }
    }
}

#[derive(Clone, Debug)]
pub struct RevArgs {
    pub opts: RevOptions,
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    // Upstream's `uu_app()`, in src/upstream/rev.rs, with the `[adapted]`/`[added]` marks
    // there and the `-h`/`-V` flags the core handles.
    crate::upstream::rev::command()
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<RevArgs, UsageError> {
    let opts = RevOptions {
        zero: m.get_flag(options::ZERO),
    };
    Ok(RevArgs {
        opts,
        operands: m
            .get_many::<OsString>(options::FILE)
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the core does: clap first, then `parse` with the raw arguments in `ParseCtx`
    /// (04 §8). `ParseCtx::default()` would carry no arguments at all.
    fn args_of(argv: &[&str]) -> Result<RevArgs, String> {
        let c = command();
        match c.try_get_matches_from(std::iter::once("rev").chain(argv.iter().copied())) {
            Ok(m) => {
                let ctx = ParseCtx {
                    prog: "rev".into(),
                    args: argv.iter().map(OsString::from).collect(),
                    ..Default::default()
                };
                parse(&m, &ctx).map_err(|e| e.message)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn opts(argv: &[&str]) -> RevArgs {
        args_of(argv).expect("parses")
    }

    #[test]
    fn no_arguments_is_stdin_with_newline_separated_rows() {
        let a = opts(&[]);
        assert_eq!(a.opts, RevOptions::default());
        assert!(a.operands.is_empty());
        assert_eq!(a.opts.term(), b'\n');
    }

    #[test]
    fn zero_flag_in_any_spelling_switches_the_separator() {
        for f in ["-0", "--zero"] {
            let a = opts(&[f]);
            assert!(a.opts.zero, "{f}");
            assert_eq!(a.opts.term(), 0, "{f}");
        }
        // Repeating it is harmless, as in GNU (`rev -00`).
        assert!(opts(&["-0", "-0"]).opts.zero);
        assert!(opts(&["-00"]).opts.zero);
    }

    #[test]
    fn operands_are_kept_in_order_as_bytes() {
        let a = opts(&["a.txt", "-", "b.txt"]);
        assert_eq!(
            a.operands,
            vec![
                OsString::from("a.txt"),
                OsString::from("-"),
                OsString::from("b.txt")
            ]
        );
    }

    #[test]
    fn an_option_between_operands_keeps_both_operands_in_order() {
        // Upstream's positional is `ArgAction::Set`; with the `.args_override_self(true)`
        // that a repeated `-0` needs, a second run of the positional replaces the first, so
        // `rev a -0 b` would keep only `b`. getopt_long keeps every operand, in order —
        // which is why the positional is `ArgAction::Append` here.
        for argv in [
            &["-", "-0", "x"][..],
            &["-", "--zero", "x"],
            &["-", "-0"],
            &["x", "-", "y"],
            &["a", "-0", "b"],
            &["a", "-0", "b", "--zero", "c"],
            &["a", "b"],
        ] {
            let a = opts(argv);
            assert_eq!(
                a.operands,
                argv.iter()
                    .filter(|t| **t != "-0" && **t != "--zero")
                    .map(|t| OsString::from(*t))
                    .collect::<Vec<_>>(),
                "{argv:?}"
            );
        }
    }

    #[test]
    fn an_empty_operand_and_a_dash_after_double_dash_are_operands() {
        assert_eq!(opts(&[""]).operands, [OsString::new()]);
        assert_eq!(opts(&["--", "-0", "-"]).operands, ["-0", "-"]);
    }

    #[test]
    fn operands_keep_their_exact_spelling() {
        // A path is bytes and may need no quoting; nothing here re-quotes or normalises it.
        let a = opts(&["a b", "./-0", "it's"]);
        assert_eq!(
            a.operands,
            vec![
                OsString::from("a b"),
                OsString::from("./-0"),
                OsString::from("it's")
            ]
        );
    }

    #[test]
    fn options_after_operands_are_permuted_like_gnu() {
        // `rev f.txt -0` behaves as `-0` (util-linux uses getopt_long without `+`).
        let a = opts(&["f.txt", "-0"]);
        assert!(a.opts.zero);
        assert_eq!(a.operands, vec![OsString::from("f.txt")]);
    }

    #[test]
    fn double_dash_ends_the_options() {
        let a = opts(&["--", "-0"]);
        assert!(!a.opts.zero);
        assert_eq!(a.operands, vec![OsString::from("-0")]);
    }

    // The exact wording of a usage error is the core's (glibc-style, as util-linux prints
    // it); it is pinned by golden cases (G8) and by the G5 matrix, not here. Here: what we
    // accept and what we refuse.
    #[test]
    fn unknown_options_are_refused() {
        for bad in ["-z", "--bogus", "--0", "-0z"] {
            assert!(args_of(&[bad]).is_err(), "{bad} must be refused");
        }
    }

    #[test]
    fn long_options_are_abbreviated_as_getopt_long_does() {
        // `rev --z`/`rev --zer` work in the reference container: util-linux matches a
        // unique prefix, and clap's `infer_long_args(true)` (upstream's) does the same.
        assert!(opts(&["--zer"]).opts.zero);
        assert!(opts(&["--z"]).opts.zero);
    }

    #[test]
    fn help_and_version_are_left_to_the_core() {
        // util-linux has `-h`/`-V`/`--help`/`--version`; the core answers those before
        // parsing, so `command()` must not declare its own (which would collide with clap's
        // automatic flags).
        let c = command();
        assert!(!c.get_arguments().any(|a| a.get_id().as_str() == "help"));
        assert!(!c.get_arguments().any(|a| a.get_id().as_str() == "version"));
    }

    #[test]
    fn help_and_version_run_through_the_core() {
        for (flag, what) in [
            ("--help", "rev [options] [file ...]"),
            ("-h", "rev [options] [file ...]"),
            ("--version", "rev from gvnix (util-linux compatible) 2.39\n"),
            ("-V", "rev from gvnix (util-linux compatible) 2.39\n"),
        ] {
            let r = gvnix_applet_api::testing::run::<crate::Rev>(&[flag], b"x\n");
            assert_eq!(r.code, 0, "{flag}");
            let out = String::from_utf8_lossy(&r.stdout);
            assert!(out.contains(what), "{flag} -> {out}");
            assert!(r.stderr.is_empty(), "{flag}");
        }
    }

    #[test]
    fn every_in_scope_flag_is_in_the_help_text() {
        // G11 item 1: `--help` lists every flag the spec card puts in scope.
        let help = String::from_utf8_lossy(
            &gvnix_applet_api::testing::run::<crate::Rev>(&["--help"], b"").stdout,
        )
        .into_owned();
        for f in ["-0", "--zero", "FILE"] {
            assert!(help.contains(f), "{f} missing from --help:\n{help}");
        }
    }

    #[test]
    fn nothing_is_left_unsupported() {
        // The spec card has no out-of-scope flags, so parse() must not refuse a declared one.
        assert!(args_of(&["--zero"]).is_ok());
    }
}
