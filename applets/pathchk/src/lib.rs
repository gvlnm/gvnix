//! `pathchk`: diagnose invalid or non-portable file names. Prints nothing for a good
//! name; one message on stderr for each bad one; exit 1 if any was bad (spec card §1).
//!
//! Spec card: `docs/applets/pathchk.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Pathchk;

impl AppletImpl for Pathchk {
    type Args = args::PathchkArgs;

    const META: AppletMeta = AppletMeta {
        name: "pathchk",
        version: "0.1.0",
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

register_applet!(Pathchk);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Pathchk::manifest() {
            assert!(d.name.starts_with("pathchk."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for argv in [&[][..], &["a/b/c"][..], &["-p", "a"][..], &["-P", "a"][..]] {
            let Ok(a) = Pathchk::parse(&args::matches_for(argv), &args::ctx_for(argv)) else {
                continue; // no operand: a usage error, and `actions()` is never reached
            };
            for act in Pathchk::actions(&a, &PlanCtx::default()) {
                assert!(
                    Pathchk::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = Pathchk::parse(&args::matches_for(&["a/b/c"]), &args::ctx_for(&["a/b/c"]))
            .expect("parse");
        assert!(Pathchk::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// A good name: nothing printed, exit 0 (spec card §1).
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Pathchk>(&["-p", "a/b/c"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty());
        assert!(out.stderr.is_empty());
    }

    /// `pathchk` with no operand is a usage error in GNU (exit 1, spec card §7 pitfall
    /// 7), not an empty run.
    #[test]
    fn no_operand_is_a_usage_error() {
        let out = gvnix_applet_api::testing::run::<Pathchk>(&[], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"pathchk: missing operand\nTry 'pathchk --help' for more information.\n"
        );
    }
}
