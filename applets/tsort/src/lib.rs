//! `tsort`: Read pairs of tokens (an edge from the first to the second) and print a total
//! order consistent with them; report loops.
//!
//! Spec card: `docs/applets/tsort.md`. Contract: `docs/04-linkage-contract.md`. The parser of
//! the token pairs and the sort itself are in `upstream/` (`parser.rs` is upstream's, `graph.rs`
//! is `tsort.c`'s Algorithm T); this file is the linkage.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Tsort;

impl AppletImpl for Tsort {
    type Args = args::TsortArgs;

    const META: AppletMeta = AppletMeta {
        name: "tsort",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        // The whole graph is held: the order cannot be known before the last token is read
        // (spec card §1 and §11).
        bounded_memory: false,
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
}

register_applet!(Tsort);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    /// Spec card §1 and §10: what the registry prints has to be what the card says.
    #[test]
    fn meta_matches_the_spec_card() {
        let m = &Tsort::META;
        assert_eq!(m.name, "tsort");
        assert_eq!(m.version, "0.1.0");
        assert_eq!(m.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            m.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(m.kind, AppletKind::Transform);
        assert_eq!(m.input, InputKind::Either);
        assert_eq!(m.platforms, PlatformSet::ALL);
        assert!(!m.bounded_memory, "the whole graph is held");
        assert_eq!(m.inputs, &[PortDef::IN]);
        assert_eq!(m.outputs, &[PortDef::OUT, PortDef::ERR]);
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Tsort::manifest() {
            assert!(d.name.starts_with("tsort."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["tsort"]);
        let a = Tsort::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Tsort::actions(&a, &PlanCtx::default()) {
            assert!(
                Tsort::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["tsort"]);
        let a = Tsort::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Tsort::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Tsort>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
