//! `tail`: Output the last part of files.
//!
//! Spec card: `docs/applets/tail.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Tail;

impl AppletImpl for Tail {
    type Args = args::TailArgs;

    const META: AppletMeta = AppletMeta {
        name: "tail",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // api-0.80 (04 §2, "Value errors before a later getopt error"): `tail.c` checks
    // its option values *inside* the `getopt_long` loop (`case 'c': case 'n':`
    // tail.c:2155-2165, `case 's':` 2206-2213, `case PID_OPTION:` 2194-2196, the
    // digits 2228-2231, `case MAX_UNCHANGED_STATS_OPTION:` 2183-2188), so a bad
    // value is reported before a getopt error at a later argument (`tail -n x -c`
    // says `invalid number of lines: ‘x’`, not that `-c` lacks its value). `args::
    // parse` splits its checks the same way; what `tail.c` checks after its loop
    // (2357-2358 and friends) is skipped there on a cut.
    const OPTIONS_IN_ORDER: bool = true;

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
    }

    fn manifest() -> &'static [ActionDef] {
        actions::MANIFEST
    }

    fn actions(a: &Self::Args, c: &PlanCtx) -> Vec<Action> {
        actions::actions(a, c)
    }

    fn describe(
        a: &Self::Args,
        i: &[Arc<Schema>],
        r: &Requirements,
        c: &PlanCtx,
    ) -> Result<Described, PlanError> {
        plan::describe(a, i, r, c)
    }

    fn run(a: &Self::Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        run::run(a, ctx, io)
    }

    /// Spec card §4.4: with following turned on the output never ends, whatever the files
    /// actually are — so the plan must not depend on run-time facts (a pipe stdin, or
    /// every file gone, would let GNU end early). The core then refuses `ORDER BY`,
    /// aggregates and `GROUP BY` in this stage's `--sql` at plan time with exit 2, and a
    /// record decoder after the stage (`--in FMT,at=output`) turns a bad record into an
    /// error record and goes on (04 §8 "`unbounded`", 02 §13.2).
    fn unbounded(a: &Self::Args) -> bool {
        a.follow.on()
    }
}

register_applet!(Tail);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Tail::manifest() {
            assert!(d.name.starts_with("tail."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["tail"]);
        let a = Tail::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Tail::actions(&a, &PlanCtx::default()) {
            assert!(
                Tail::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["tail"]);
        let a = Tail::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Tail::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// spec card §4.4: `unbounded` is a function of the *arguments*, never of what the
    /// files turn out to be — a pipe stdin or a gone file would let GNU end early, and
    /// the plan must not depend on that.
    #[test]
    fn unbounded_exactly_with_following() {
        for argv in [
            vec!["-f"],
            vec!["-F"],
            vec!["--follow"],
            vec!["--follow=name"],
            vec!["-zf", "f"],
            vec!["-10f", "f"],
            vec!["-f", "-n", "0", "f"],
            vec!["--pid=1", "-f", "f"],
        ] {
            assert!(Tail::unbounded(&parse_of(&argv)), "{argv:?}");
        }
        for argv in [
            vec![],
            vec!["f"],
            vec!["-n", "+2", "f"],
            vec!["--retry", "f"],
            vec!["--pid=1", "f"],
            vec!["-s", "0.5", "f"],
        ] {
            assert!(!Tail::unbounded(&parse_of(&argv)), "{argv:?}");
        }
    }

    /// The arguments as `run` sees them: the option replay over `ctx.args`, which is what
    /// produces the values (clap's matches are not used — NOTES.md, "The option loop").
    fn parse_of(argv: &[&str]) -> <Tail as AppletImpl>::Args {
        let m = args::command()
            .try_get_matches_from(std::iter::once("tail").chain(argv.iter().copied()))
            .expect("args");
        let ctx = ParseCtx {
            prog: "tail".into(),
            args: argv.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        Tail::parse(&m, &ctx).expect("parse")
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Tail>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The opt-in itself, through the core: the `args.rs` tests build the cut by
    /// hand, which passes whatever `OPTIONS_IN_ORDER` says. This one goes through
    /// the registry (`registry.rs:217-234`), so it fails if the constant is dropped:
    /// the in-loop answer is what the user sees, and the post-loop check
    /// (`tail.c:2357-2358`) stays behind the core's getopt error.
    #[test]
    fn option_values_reach_the_user_in_gnus_order() {
        let run = |argv: &[&str]| -> (String, u8) {
            let o = gvnix_applet_api::testing::run::<Tail>(argv, b"");
            (String::from_utf8_lossy(&o.stderr[..]).to_string(), o.code)
        };
        // In the loop (`tail.c:2143-2233`): the value reached before the failing
        // option — one line, no `Try` line — for a missing value, an unknown short
        // option and an unknown long option.
        for (argv, want) in [
            (
                vec!["-n", "x", "-c"],
                "tail: invalid number of lines: ‘x’\n",
            ),
            (
                vec!["-s", "x", "-Q"],
                "tail: invalid number of seconds: ‘x’\n",
            ),
            (vec!["--pid=x", "--bogus"], "tail: invalid PID: ‘x’\n"),
        ] {
            let (err, code) = run(&argv);
            assert_eq!(err, want, "{argv:?}: one line, no Try line");
            assert_eq!(code, 1, "{argv:?}");
        }
        // After the loop (2357-2358): `-Q` is reached first, so only getopt's error.
        let (err, code) = run(&["-F", "-", "-Q"]);
        assert_eq!(
            err,
            "tail: invalid option -- 'Q'\nTry 'tail --help' for more information.\n"
        );
        assert_eq!(code, 1);
    }
}
