//! `fmt`: Refill paragraphs: join the lines of each paragraph and break them again to fit a width,
//!
//! Spec card: `docs/applets/fmt.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Fmt;

impl AppletImpl for Fmt {
    type Args = args::FmtArgs;

    // api-0.80 (04 §2, "Value errors before a later getopt error"): `fmt.c` reads its
    // options in one `getopt_long` loop (fmt.c:317-411) and a digit away from `argv[1]`
    // hits `default:` → `usage (EXIT_FAILURE)` there (fmt.c:355-360), *before* any later
    // option is read. So `fmt -s2 -Q` prints fmt's digit error, not `invalid option --
    // 'Q'`; `parse` answers GNU's loop (see `args::parse` and `upstream::options`). A
    // *width* value error is the opposite: `fmt.c` validates widths only after the loop
    // (fmt.c:378-395), so `-w x -Q` reports the getopt error, and `parse` leaves that
    // decision to the core by returning the bad width in its `Ok` args.
    const OPTIONS_IN_ORDER: bool = true;

    const META: AppletMeta = AppletMeta {
        name: "fmt",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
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

register_applet!(Fmt);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Fmt::manifest() {
            assert!(d.name.starts_with("fmt."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["fmt"]);
        let a = Fmt::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Fmt::actions(&a, &PlanCtx::default()) {
            assert!(
                Fmt::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["fmt"]);
        let a = Fmt::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Fmt::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Fmt>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
