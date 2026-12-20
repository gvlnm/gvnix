//! `find`: Search for files in a directory hierarchy. The expression tree is lowered into the plan where possible.
//!
//! Spec card: `docs/applets/find.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod expr;
mod glob;
mod parse;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod printf;
mod re;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Find;

impl AppletImpl for Find {
    type Args = args::FindArgs;

    const META: AppletMeta = AppletMeta {
        name: "find",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU findutils 4.9.0",
        upstream: "uutils/findutils@2cb3adea013fbbe4c01750224183c95d8900416f",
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
        match a.stdout {
            parse::Stdout::Rows(term) => Some(Box::new(text::FindText { term })),
            _ => None,
        }
    }
}

register_applet!(Find);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Find::manifest() {
            assert!(d.name.starts_with("find."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["find"]);
        let a = Find::parse(&m, &ParseCtx::default()).expect("parse");
        assert_eq!(a.starts, ["."]);
        for act in Find::actions(&a, &PlanCtx::default()) {
            assert!(
                Find::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["find"]);
        let a = Find::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Find::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Find>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
