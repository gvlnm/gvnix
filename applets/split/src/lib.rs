//! `split`: Split a file into pieces.
//!
//! Spec card: `docs/applets/split.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Split;

impl AppletImpl for Split {
    type Args = args::SplitArgs;

    const META: AppletMeta = AppletMeta {
        name: "split",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Sink,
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
}

register_applet!(Split);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Split::manifest() {
            assert!(d.name.starts_with("split."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["split"]);
        let a = Split::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Split::actions(&a, &PlanCtx::default()) {
            assert!(
                Split::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["split"]);
        let a = Split::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Split::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Split>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The reviewer's `finding-huge-suffix`: the reference allocates the suffix in
    /// `make_name` (`split.c:211-296`), not in its option loop, so a length it cannot
    /// allocate is fatal only where a name is asked for. Measured on the host's GNU 9.4:
    /// `split -a 66542562175252 </dev/null` gives no output and rc=0; with input it is
    /// `split: memory exhausted` and rc=1. Neither run creates a file, so neither needs a
    /// scratch directory.
    #[test]
    fn a_huge_suffix_length_fails_only_where_a_name_is_asked_for() {
        let out = gvnix_applet_api::testing::run::<Split>(&["-a", "66542562175252"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stderr, b"");
        let out = gvnix_applet_api::testing::run::<Split>(&["-a", "66542562175252"], b"one\n");
        assert_eq!(out.code, 1);
        assert_eq!(out.stderr, b"split: memory exhausted\n");
    }
}
