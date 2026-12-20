//! `sum`: Print the BSD (16-bit, 1 KiB blocks) or System V (512-byte blocks) checksum and block count of each file. Both algorithms already exist in the core's `gvnix_applet_api::checksum` (`Algo::Bsd`, `Algo::Sysv`; `cksum -a bsd|sysv` uses them, api-0.110): the applet is a thin wrapper — its arguments, `AppletMeta`, schema and the output line. `applets/cksum` (merged) is the template; read inputs through the core exactly as it does.
//!
//! Spec card: `docs/applets/sum.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Sum;

impl AppletImpl for Sum {
    type Args = args::SumArgs;

    const META: AppletMeta = AppletMeta {
        name: "sum",
        version: "0.1.0",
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

    /// The rows are a checksum and a block count about a file; GNU's line for each of them
    /// is `SUM SIZE NAME` (BSD `%05u %5u`, System V `%u %u`), none of which is what the
    /// default row rendering would write (04 §9). The applet's `SumText` holds it.
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        text::SumText::new(a).map(|f| Box::new(f) as Box<dyn TextFormatter>)
    }
}

register_applet!(Sum);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Sum::manifest() {
            assert!(d.name.starts_with("sum."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["sum"]);
        let a = Sum::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Sum::actions(&a, &PlanCtx::default()) {
            assert!(
                Sum::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["sum"]);
        let a = Sum::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Sum::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Sum>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
