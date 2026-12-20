//! `uniq`: Report or omit **adjacent** repeated lines.
//!
//! Spec card: `docs/applets/uniq.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Uniq;

impl AppletImpl for Uniq {
    type Args = args::UniqArgs;

    const META: AppletMeta = AppletMeta {
        name: "uniq",
        // One version, in one place (04 §2, G11): the package's.
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // GNU checks `-f`, `-s` and `-w` values, and the two METHOD arguments, INSIDE its
    // option loop: `size_opt` (uniq.c:233-245, called at 600-603, 610-612, 620-622)
    // and `XARGMATCH` (uniq.c:585-587, 591-597) end the run there, so `uniq -f x -s`
    // reports `x: invalid number of fields to skip` and never reaches the missing value
    // of `-s` (measured, and the goldens `uniq-order-*`). 04 §2, api-0.80.
    const OPTIONS_IN_ORDER: bool = true;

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

    /// GNU's line for the rows of `coreutils.uniq@1` (04 §9): the `-c` prefix, the
    /// group separators, and the line terminator. Built from the arguments, because the
    /// text is what the flags select — never a field that only exists because a query
    /// named it (spec card §4.3, as `applets/uname` does).
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::UniqText::new(a)))
    }
}

register_applet!(Uniq);
