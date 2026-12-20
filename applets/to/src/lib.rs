//! `to`: Owner, 2026-12-02: M6-lite for release 0.1 (Qwen; the core part is api-0.112, Claude).
//!
//! Spec card: `docs/applets/to.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct To;

impl AppletImpl for To {
    type Args = args::ToArgs;

    const META: AppletMeta = AppletMeta {
        name: "to",
        version: "0.1.0",
        gnu_ref: "n/a (gvnix-native)",
        upstream: "fresh",
        kind: AppletKind::Sink,
        input: InputKind::Rows,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::ERR],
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

register_applet!(To);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in To::manifest() {
            assert!(d.name.starts_with("to."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["to", "jsonl"]);
        let a = To::parse(&m, &ParseCtx::default()).expect("parse");
        for act in To::actions(&a, &PlanCtx::default()) {
            assert!(
                To::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["to", "jsonl"]);
        let a = To::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(To::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<To>(&["jsonl"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
