//! `dirname`: Strip the last component from file names.
//!
//! Spec card: `docs/applets/dirname.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Dirname;

impl AppletImpl for Dirname {
    type Args = args::DirnameArgs;

    const META: AppletMeta = AppletMeta {
        name: "dirname",
        version: "0.1.1",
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

register_applet!(Dirname);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Dirname::manifest() {
            assert!(d.name.starts_with("dirname."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        // `dirname` needs at least one NAME (GNU's "missing operand"), so the default
        // invocation under test has one
        let a = args::parse(
            &args::matches_for(&["-z", "/usr/bin/", "stdio.h"]),
            &args::ctx_for(&["-z", "/usr/bin/", "stdio.h"]),
        )
        .expect("parse");
        for act in Dirname::actions(&a, &PlanCtx::default()) {
            assert!(
                Dirname::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse(&args::matches_for(&["a/b"]), &args::ctx_for(&["a/b"])).expect("parse");
        assert!(Dirname::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn no_operand_is_gnu_usage_error_not_a_panic() {
        let out = gvnix_applet_api::testing::run::<Dirname>(&[], b"");
        assert_eq!(out.code, 1, "GNU exits 1 for a missing operand");
        assert!(out.stdout.is_empty());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Dirname>(&["/usr/bin/sed"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"/usr/bin\n");
    }
}
