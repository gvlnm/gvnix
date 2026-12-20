//! `pr`: Paginate or columnate files for printing: page headers with date, file name and page number, columns (`-COLUMN`, `-a`), merging (`-m`), numbering (`-n`), form feeds. The header's date is the file's modification time (stdin: the current time), in the format `%Y-%m-%d %H:%M` (`-D`), from `ctx.clock()` and the file metadata; goldens set the mtime with `touch -d` in their setup or use `-h`/`-t`/`-T`.
//!
//! Spec card: `docs/applets/pr.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Pr;

impl AppletImpl for Pr {
    type Args = args::PrArgs;

    const META: AppletMeta = AppletMeta {
        name: "pr",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: false,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
    }

    /// GNU's `pr` checks option values while its `getopt` loop reads them (src/pr.c:
    /// `getoptnum`/`getoptarg`/`first_last_page` fire inside the loop), so the core
    /// re-parses the arguments before a getopt error with `options_cut` (api-0.80).
    const OPTIONS_IN_ORDER: bool = true;

    /// `-e`, `-i`, `-n`, `-s`, `-S` are `::` in GNU's optstring: their optional value
    /// is the rest of the cluster, handed to clap as `-e=8` (api-0.45).
    const INLINE_SHORT_VALUES: &'static [char] = &['e', 'i', 'n', 's', 'S'];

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

register_applet!(Pr);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Pr::manifest() {
            assert!(d.name.starts_with("pr."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["pr"]);
        let a = Pr::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Pr::actions(&a, &PlanCtx::default()) {
            assert!(
                Pr::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["pr"]);
        let a = Pr::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Pr::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Pr>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
