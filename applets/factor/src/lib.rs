//! `factor`: Print the prime factors of each NUMBER operand, or of each whitespace-separated token on
//!
//! Spec card: `docs/applets/factor.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
// The applet's own u64 factorizer (job 274, G10) — not vendored code, so it is not
// under `src/upstream/` (G2 wants a uutils MIT header there).
mod fast64;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;
// The vendored number layer stays reachable for the ported upstream unit tests
// (tests/uutils.rs); nothing else in the crate uses it outside `run`.
pub use crate::upstream::{Number, Parsed, parse_num};

use gvnix_applet_api::prelude::*;

pub struct Factor;

impl AppletImpl for Factor {
    type Args = args::FactorArgs;

    const META: AppletMeta = AppletMeta {
        name: "factor",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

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

    /// The rows are `N: factor …` lines; GNU's line for each number is `n:` + ` p` per
    /// factor (or ` p^e` with `-h`), which is what the row's `line` carries (spec card §4).
    /// The core's default row rendering (fields tab-separated) is not that text, so the
    /// stage supplies its own formatter (04 §9).
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        match a {
            // `--help`/`--version` write bytes, not rows: no formatter (as in `seq`).
            args::FactorArgs::Display(_) => None,
            args::FactorArgs::Run(_) => Some(Box::new(text::FactorText) as Box<dyn TextFormatter>),
        }
    }
}

register_applet!(Factor);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Factor::manifest() {
            assert!(d.name.starts_with("factor."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["factor"]);
        let a = Factor::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Factor::actions(&a, &PlanCtx::default()) {
            assert!(
                Factor::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["factor"]);
        let a = Factor::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Factor::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Factor>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
