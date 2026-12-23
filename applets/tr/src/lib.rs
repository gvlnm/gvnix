//! `tr`: Translate, squeeze, and/or delete characters from stdin.
//!
//! Spec card: `docs/applets/tr.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Tr;

impl AppletImpl for Tr {
    type Args = args::TrArgs;

    const META: AppletMeta = AppletMeta {
        name: "tr",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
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
}

register_applet!(Tr);

#[cfg(test)]
mod tests {
    use super::*;

    /// `tr` needs a SET operand (spec card §7.1), so the scaffold's default-argument tests
    /// use the spec card's own example, `a-z A-Z`.
    const ARGS: &[&str] = &["a-z", "A-Z"];

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["tr"].into_iter().chain(ARGS.iter().copied()));
        let a = Tr::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Tr::actions(&a, &PlanCtx::default()) {
            assert!(
                Tr::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["tr"].into_iter().chain(ARGS.iter().copied()));
        let a = Tr::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Tr::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Tr>(ARGS, b"abc");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"ABC");
    }
}
