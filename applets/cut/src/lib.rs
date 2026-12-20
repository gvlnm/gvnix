//! `cut`: Remove sections from each line. When the upstream is structured, `-f` also accepts field names (gvnix extension).
//!
//! Spec card: `docs/applets/cut.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
/// Ours, not upstream's: the chunk-at-a-time ports of upstream's per-line writers.
mod stream;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Cut;

impl AppletImpl for Cut {
    type Args = args::CutArgs;

    const META: AppletMeta = AppletMeta {
        name: "cut",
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

register_applet!(Cut);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Cut::manifest() {
            assert!(d.name.starts_with("cut."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    /// `cut` with no list is a usage error (spec card §7.3), so the scaffold's
    /// "defaults" tests use the smallest valid request — and the same `ctx.args` the
    /// core passes, which is where this applet reads its values (04 §2).
    fn min_args() -> (clap::ArgMatches, ParseCtx) {
        let argv: Vec<OsString> = ["-b1"].iter().map(OsString::from).collect();
        let m = args::command()
            .get_matches_from(std::iter::once(OsString::from("cut")).chain(argv.iter().cloned()));
        (
            m,
            ParseCtx {
                prog: "cut".into(),
                args: argv,
                ..Default::default()
            },
        )
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let (m, ctx) = min_args();
        let a = Cut::parse(&m, &ctx).expect("parse");
        for act in Cut::actions(&a, &PlanCtx::default()) {
            assert!(
                Cut::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let (m, ctx) = min_args();
        let a = Cut::parse(&m, &ctx).expect("parse");
        assert!(Cut::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Cut>(&["-b1"], b"a\n");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
