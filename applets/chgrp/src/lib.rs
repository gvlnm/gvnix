//! `chgrp`: Change the group of files. `chgrp GROUP FILE…` is `chown :GROUP FILE…` with
//! its own messages (spec card §1).
//!
//! Spec card: `docs/applets/chgrp.md`. Contract: `docs/04-linkage-contract.md`.
//!
//! The shape of the whole applet is `chown`'s, which is GNU's: `src/args.rs` is the
//! option table (`src/chgrp.c:90-105`), `src/upstream/parse_group.rs` the group
//! resolver (the measured GNU rules of card §4), `src/run.rs` the walk and the calls
//! (`src/chown-core.c`), and `src/text.rs` the report lines (`chown-core.c:151-199`).
//! Owner is left alone throughout: every change goes through `AuthFs::set_owner_at`
//! with `uid: None`, as chown's does (card §1).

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

pub struct Chgrp;

impl AppletImpl for Chgrp {
    type Args = args::ChgrpArgs;

    const META: AppletMeta = AppletMeta {
        name: "chgrp",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::UNIX,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// GNU's usage errors exit 1, not 2: every `usage (EXIT_FAILURE)` in `chgrp.c` and
    /// its option loop. Measured: `cargo xtask gnu-run chgrp -- --from=x f` →
    /// `chgrp: unrecognized option '--from=x'` + the Try line, status 1 (golden
    /// `chgrp-from`); `chgrp` with no operands → `missing operand`, status 1.
    const USAGE_EXIT: u8 = 1;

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

    /// Built from the arguments: `describe_change` chooses its wording from what the
    /// *request* touched, not from the file (`chown-core.c:176-196`, `text::Wording`),
    /// and that answer is the same for every row of the run (04 §9). chgrp's request
    /// only ever touches the group.
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::ChgrpText::for_args(a)))
    }
}

register_applet!(Chgrp);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    /// G11, one version: `AppletMeta.version` is the package version.
    #[test]
    fn the_version_is_the_packages() {
        assert_eq!(Chgrp::META.version, env!("CARGO_PKG_VERSION"));
        assert!(!Chgrp::META.version.is_empty());
    }

    /// G0: `AppletMeta` as the spec card's header says.
    #[test]
    fn the_meta_is_the_spec_card() {
        let m = &Chgrp::META;
        assert_eq!(m.name, "chgrp");
        assert_eq!(m.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            m.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(m.kind, AppletKind::Effect);
        assert_eq!(m.input, InputKind::None);
        assert_eq!(m.platforms, PlatformSet::UNIX);
        assert!(m.bounded_memory);
        assert!(m.inputs.is_empty(), "card: no input ports");
        assert_eq!(m.outputs, [PortDef::OUT, PortDef::ERR]);
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Chgrp::manifest() {
            assert!(d.name.starts_with("chgrp."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::matches_for(&["staff", "f"]);
        let a = Chgrp::parse(&m, &args::ctx_for(&["staff", "f"])).expect("parse");
        for act in Chgrp::actions(&a, &PlanCtx::default()) {
            assert!(
                Chgrp::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_default_arguments() {
        let m = args::matches_for(&["staff", "f"]);
        let a = Chgrp::parse(&m, &args::ctx_for(&["staff", "f"])).expect("parse");
        assert!(Chgrp::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// A run with nothing to do: GNU's missing-operand line, its Try line, status 1
    /// (pitfall 11).
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Chgrp>(&[], b"");
        assert_eq!(
            out.code,
            1,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "chgrp: missing operand\nTry 'chgrp --help' for more information.\n"
        );
    }
}
