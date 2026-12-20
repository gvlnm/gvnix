//! `du`: Estimate file space usage. **The routing showcase**: `du -a /data --out_MaxFiles='size > 1M AND btime >= now() - 7d'`.
//!
//! Spec card: `docs/applets/du.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod exclude;
mod numbers;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Du;

impl AppletImpl for Du {
    type Args = args::DuArgs;

    const META: AppletMeta = AppletMeta {
        name: "du",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    fn command() -> clap::Command {
        args::command()
    }

    // api-0.80: `du.c` checks its option values inside its option loop (the switch
    // `du.c:759-923` of `while (true) { getopt_long … }` at du.c:754-924), so a refused
    // value comes before a getopt error the core finds at a later argument (04 §2,
    // "Value errors before a later getopt error"). `args::parse` splits its checks the
    // same way; see NOTES.md, "In-loop and post-loop checks".
    const OPTIONS_IN_ORDER: bool = true;

    // api-0.81 (04 §2, "Option loops that go on after getopt errors"): the switch's
    // `default:` is `ok = false` (`src-ref/gnu94/coreutils-9.4/src/du.c:921-922`), not
    // `usage (EXIT_FAILURE)`, so glibc's loop keeps reading and EVERY bad option is
    // reported in order (`du -Q -W` prints two lines), with one `usage (EXIT_FAILURE)`
    // after the loop closing the run (du.c:926-927). `args::parse` answers a cut with
    // the whole chain of what the loop printed for those arguments, its deferred checks
    // marked deferred; see NOTES.md, "Deferred and fatal checks on a cut".
    const GETOPT_CONTINUES: bool = true;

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

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::DuText::new(a)))
    }

    /// Every usage error of GNU `du` 9.4 exits 1 (`EXIT_FAILURE`): measured
    /// `du -1`, `du --bogus`, `du -a -s`, `du -d x`, `du -t x` all give 1.
    const USAGE_EXIT: u8 = 1;
}

register_applet!(Du);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Du::manifest() {
            assert!(d.name.starts_with("du."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["du"]);
        let a = Du::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Du::actions(&a, &PlanCtx::default()) {
            assert!(
                Du::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["du"]);
        let a = Du::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Du::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Du>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The opt-in itself, through the core: the `args.rs` tests build the cut by
    /// hand and so pass whatever `OPTIONS_IN_ORDER` says. This runs the registry
    /// (`registry.rs:341-360`), so it fails if the constant is dropped: the in-loop
    /// value errors must reach the user before getopt's message, and the post-loop
    /// checks must stay behind it.
    #[test]
    fn option_values_reach_the_user_in_gnus_order() {
        let run = |argv: &[&str]| -> (String, u8) {
            let o = gvnix_applet_api::testing::run::<Du>(argv, b"");
            (String::from_utf8_lossy(&o.stderr[..]).to_string(), o.code)
        };
        // In the loop (du.c:838-851, 857-864, 904-911): the refused value, nothing
        // else — the reference's `xstrtol_fatal`/`XARGMATCH` end the run there.
        for (argv, want) in [
            (vec!["-t", "x", "-B"], "du: invalid -t argument 'x'\n"),
            (vec!["-B", "x", "-Q"], "du: invalid -B argument 'x'\n"),
            (
                vec!["--time=bogus", "--bogus"],
                "du: invalid argument ‘bogus’ for ‘--time’\nValid arguments are:\n  - ‘atime’, ‘access’, ‘use’\n  - ‘ctime’, ‘status’\nTry 'du --help' for more information.\n",
            ),
        ] {
            let (err, code) = run(&argv);
            assert_eq!(err, want, "{argv:?}");
            assert_eq!(code, 1, "{argv:?}");
        }
        // In the loop and deferred (du.c:818-820 `error (0, 0, …); ok = false`): the
        // value line comes first and the core's getopt line follows it, because this
        // loop goes on after getopt errors too (`default: ok = false`, du.c:921-922);
        // one `usage (EXIT_FAILURE)` after the loop (du.c:926-927) closes the run —
        // one `Try` line, whatever the number of errors (`api-0.81`,
        // `GETOPT_CONTINUES`).
        let (err, code) = run(&["-d", "x", "-Q"]);
        assert_eq!(
            err,
            "du: invalid maximum depth ‘x’\ndu: invalid option -- 'Q'\nTry 'du --help' for more information.\n"
        );
        assert_eq!(code, 1);
        // Two deferred errors before one getopt error: all three lines, in loop order.
        let (err, code) = run(&["-d", "x", "--max-depth=y", "-Q"]);
        assert_eq!(
            err,
            "du: invalid maximum depth ‘x’\ndu: invalid maximum depth ‘y’\ndu: invalid option -- 'Q'\nTry 'du --help' for more information.\n"
        );
        assert_eq!(code, 1);
        // A deferred error and then a fatal one (xstrtol_fatal, du.c:843-844): the chain
        // ends there, as GNU's `error (EXIT_FAILURE, …)` does — no `Try` line, and the
        // getopt error behind it is never reached.
        let (err, code) = run(&["-d", "x", "-t", "y", "-Q"]);
        assert_eq!(
            err,
            "du: invalid maximum depth ‘x’\ndu: invalid -t argument 'y'\n"
        );
        assert_eq!(code, 1);
        // After the loop (du.c:929-933): getopt reaches `-Q` first, so its message
        // and the Try line are the core's, not the applet's.
        let (err, code) = run(&["-a", "-s", "-Q"]);
        assert_eq!(
            err,
            "du: invalid option -- 'Q'\nTry 'du --help' for more information.\n"
        );
        assert_eq!(code, 1);
    }
}
