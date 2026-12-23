//! `expr`: Evaluate the expression given as operands and print its value; the **exit status** says
//!
//! Spec card: `docs/applets/expr.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod engine;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Expr;

impl AppletImpl for Expr {
    type Args = args::ExprArgs;

    const META: AppletMeta = AppletMeta {
        name: "expr",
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

    // GNU `expr` exits 2 for a syntax or usage error (`expr: missing operand`, spec card
    // §7.2) and 3 for an error on its own account after the value is computed (api-0.62:
    // a write error on its output). run() returns 2 itself for the evaluation errors.
    const USAGE_EXIT: u8 = 2;
    const FAILURE_EXIT: u8 = 3;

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

register_applet!(Expr);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Expr::manifest() {
            assert!(d.name.starts_with("expr."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["expr", "1", "+", "1"]);
        let ctx = args::ctx_for(&[b"1", b"+", b"1"]);
        let a = Expr::parse(&m, &ctx).expect("parse");
        for act in Expr::actions(&a, &PlanCtx::default()) {
            assert!(
                Expr::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["expr", "1", "+", "1"]);
        let ctx = args::ctx_for(&[b"1", b"+", b"1"]);
        let a = Expr::parse(&m, &ctx).expect("parse");
        assert!(Expr::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        // GNU prints the value of `1 + 1` and exits 0 (neither null nor 0).
        let out = gvnix_applet_api::testing::run::<Expr>(&["1", "+", "1"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"2\n");
    }
}
