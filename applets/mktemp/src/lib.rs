//! `mktemp`: Create a temporary file or directory.
//!
//! Spec card: `docs/applets/mktemp.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Mktemp;

impl AppletImpl for Mktemp {
    type Args = args::MktempArgs;

    const META: AppletMeta = AppletMeta {
        name: "mktemp",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// GNU's `-u, --dry-run` is in scope (card §2), and `--dry-run` is one of the exact
    /// reserved core options (04 §8). Claiming it keeps GNU's meaning before the `--gvnix`
    /// marker; gvnix's `--dry-run` still works after it (`gvnix mktemp --gvnix --dry-run`).
    const CLAIMED_OPTIONS: &'static [&'static str] = &["dry-run"];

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

register_applet!(Mktemp);

#[cfg(test)]
mod tests {
    use super::*;

    /// G0: `AppletMeta` is the spec card's header.
    #[test]
    fn meta_matches_the_spec_card() {
        assert_eq!(Mktemp::META.name, "mktemp");
        assert_eq!(Mktemp::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Mktemp::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Mktemp::META.kind, AppletKind::Effect);
        assert_eq!(Mktemp::META.input, InputKind::None);
        assert_eq!(Mktemp::META.platforms, PlatformSet::ALL);
        let bounded = Mktemp::META.bounded_memory;
        assert!(bounded, "the card says bounded_memory: true");
        assert!(Mktemp::META.inputs.is_empty(), "the card: Input = None");
        assert_eq!(Mktemp::META.outputs, [PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            Mktemp::META.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml"
        );
    }

    /// `--dry-run` is claimed, so `lint-applet` and `catalog-check` accept the option that
    /// card §2 requires (04 §8).
    #[test]
    fn dry_run_is_claimed() {
        assert_eq!(Mktemp::CLAIMED_OPTIONS, ["dry-run"]);
        assert!(
            args::command()
                .get_matches_from(vec!["mktemp", "--dry-run", "fXXX"])
                .get_flag("dry-run"),
            "the claim is what makes the long name ours"
        );
    }

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Mktemp::manifest() {
            assert!(d.name.starts_with("mktemp."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn every_action_is_in_the_manifest() {
        for args in [
            &[][..],
            &["-p", "."][..],
            &["a/bXXX"][..],
            &["-d", "-u"][..],
        ] {
            let m = args::matches_for(args);
            let a = args::parse(&m, &args::ctx_for(args)).expect("parse");
            for act in Mktemp::actions(&a, &PlanCtx::default()) {
                assert!(
                    Mktemp::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["mktemp"]);
        let a = Mktemp::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Mktemp::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Mktemp>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stdout.starts_with(b"/tmp/tmp.") && out.stdout.ends_with(b"\n"),
            "{:?}",
            String::from_utf8_lossy(&out.stdout)
        );
        let name =
            std::path::PathBuf::from(String::from_utf8(out.stdout).expect("utf-8").trim_end());
        assert!(name.is_file(), "{}", name.display());
        let _ = std::fs::remove_file(&name);
    }
}
