//! `tar`: Put files into one archive, list it, unpack it.
//!
//! The program is `gvnix_archive::tar`; this crate is its name, its actions and its end-to-end
//! tests.
//!
//! Spec card: `docs/applets/tar.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Tar;

impl AppletImpl for Tar {
    type Args = args::TarArgs;

    const META: AppletMeta = AppletMeta {
        name: "tar",
        version: "0.1.0",
        gnu_ref: "GNU tar 1.35",
        upstream: "fresh",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// argp's: an option that does not exist.
    const USAGE_EXIT: u8 = 64;
    const FAILURE_EXIT: u8 = 2;

    /// tar's value errors come from inside its option loop.
    const OPTIONS_IN_ORDER: bool = true;

    fn usage_hint() -> Option<String> {
        Some(gvnix_archive::tar::usage_hint())
    }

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
        gvnix_archive::tar::formatter(a)
    }
}

register_applet!(Tar);
