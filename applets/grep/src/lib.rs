//! `grep`: print lines that match patterns.
//!
//! Spec card: `docs/applets/grep.md`. Contract: `docs/04-linkage-contract.md`.
//! The three modules that do the work mirror `grep.c`: `args` is its option loop
//! (with the in-loop/post-loop split of NOTES.md), `matcher` is `dfasearch.c`
//! (`GEAcompile`'s pattern wrapping) on the core's `gnu::posix_regex`, and `run` is
//! `grep.c`'s `grep()`/`prtext()` line machine, emitting the rows of `gvnix.grep@1`
//! for `text` to render as GNU's bytes.

mod actions;
mod args;
mod exclude;
mod matcher;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;

use gvnix_applet_api::prelude::*;

pub struct Grep;

impl AppletImpl for Grep {
    type Args = args::GrepArgs;

    const META: AppletMeta = AppletMeta {
        name: "grep",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU grep 3.11",
        // The card names uutils/grep 0.2.0 as the upstream to evaluate; it was evaluated
        // and the implementation is fresh — applets/grep/UPSTREAM.md gives the reason.
        upstream: "uutils/grep@2ff48db61cb0588a89115461db1c0baf686bce83",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // Every usage error of `grep.c:usage (EXIT_TROUBLE)` exits 2 (04 §2.1).
    const USAGE_EXIT: u8 = 2;

    // `grep.c`'s option loop ends at the first getopt error (`default: usage (EXIT_TROUBLE)`,
    // 2725-2727), so every option is reported once: no `GETOPT_CONTINUES` (api-0.81).
    const OPTIONS_IN_ORDER: bool = true;

    // A `die()` in `grep.c`'s loop and a write error (`die (EXIT_TROUBLE, stdout_errno,
    // "write error")`, grep.c:1346-1352) both leave status 2.
    const FAILURE_EXIT: u8 = 2;

    /// GNU's `usage()` short form follows every usage error, and an argument-less run
    /// prints it alone (measured: bare `grep` prints the Usage and Try lines, exit 2).
    fn usage_hint() -> Option<String> {
        Some(args::USAGE.to_string())
    }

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

    /// The rows of `gvnix.grep@1` are lines and their numbers; the text GNU writes for
    /// them (the separators of pitfall 3, the `Binary file … matches` line of pitfall 4)
    /// is `text::GrepText`.
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::GrepText::new(a)))
    }
}

register_applet!(Grep);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Grep::manifest() {
            assert!(d.name.starts_with("grep."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for argv in [
            &["ab"][..],
            &["-r", "ab", "d"][..],
            &["-f", "pats", "ab"][..],
        ] {
            let m = args::matches_for(argv);
            let a = args::parse(&m, &args::ctx_for(argv)).expect("parse");
            for act in Grep::actions(&a, &PlanCtx::default()) {
                assert!(
                    Grep::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name,
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        for argv in [&["x"][..], &["-lLHh", "x"][..], &["-c", "x", "f"][..]] {
            let m = args::matches_for(argv);
            let a = args::parse(&m, &args::ctx_for(argv)).expect("parse");
            assert!(
                Grep::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok(),
                "{argv:?}",
            );
        }
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Grep>(&["ab"], b"abc\nxyz\nabd\n");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"abc\nabd\n");
    }

    #[test]
    fn the_no_match_exit_is_one_and_the_error_exit_two() {
        // pitfall 1
        let out = gvnix_applet_api::testing::run::<Grep>(&["zz"], b"abc\n");
        assert_eq!(out.code, 1);
        let out = gvnix_applet_api::testing::run::<Grep>(&["ab", "nosuch"], b"abc\n");
        assert_eq!(
            out.code,
            2,
            "an error outranks a match: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
