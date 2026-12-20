//! `unlink`: Remove one file by calling `unlink` on it: no options, no directories, no
//! recursion.
//!
//! Spec card: `docs/applets/unlink.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Unlink;

impl AppletImpl for Unlink {
    type Args = args::UnlinkArgs;

    const META: AppletMeta = AppletMeta {
        name: "unlink",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        // The card header: no input ports, `out` and `err` out.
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

register_applet!(Unlink);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Unlink::manifest() {
            assert!(d.name.starts_with("unlink."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
        assert_eq!(Unlink::manifest().len(), 1, "spec card §5 has one row");
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for args in [&["f"][..], &["--", "./d/e"][..], &["-"][..]] {
            let a = args::p(args);
            for act in Unlink::actions(&a, &PlanCtx::default()) {
                assert!(
                    Unlink::manifest().iter().any(|d| d.name == act.name),
                    "{args:?}: {} is not in the manifest",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::p(&["f"]);
        let d = Unlink::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.schema.id.to_string(), "gvnix.text@1");
    }

    /// G0/G11: `AppletMeta` is the spec card's header, and the version comes from
    /// `Cargo.toml` (05 §G11: one version).
    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Unlink::META.name, "unlink");
        assert_eq!(Unlink::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Unlink::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Unlink::META.kind, AppletKind::Effect);
        assert_eq!(Unlink::META.input, InputKind::None);
        assert_eq!(Unlink::META.inputs, &[] as &[PortDef]);
        assert_eq!(Unlink::META.platforms, PlatformSet::ALL);
        let bounded = Unlink::META.bounded_memory;
        assert!(bounded, "the card says bounded_memory: true");
        assert_eq!(Unlink::META.outputs, [PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            Unlink::META.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml"
        );
        // GNU's usage errors exit 1 (measured: `unlink`, `unlink -x`, `unlink a b` all
        // exit 1), which is the default `USAGE_EXIT`.
        assert_eq!(Unlink::USAGE_EXIT, 1, "unlink's usage errors exit 1");
    }

    /// The whole applet end to end, in the process: a file goes, its symlink's target
    /// stays, and the errors are GNU's. The golden suite compares the same against the
    /// reference; this is the smoke test that the pieces are wired together.
    #[test]
    fn runs_in_process() {
        // The same guard the `run` tests use, so a failure here leaves nothing in /tmp.
        let d = crate::run::tests::dir("lib");
        std::fs::write(d.join("t"), b"target").expect("write");
        std::os::unix::fs::symlink("t", d.join("lk")).expect("symlink");
        let t = d.join("t").to_str().expect("path").to_owned();
        let lk = d.join("lk").to_str().expect("path").to_owned();
        let o = gvnix_applet_api::testing::run::<Unlink>(&[&lk], b"");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert!(o.stdout.is_empty());
        assert!(std::path::Path::new(&t).exists(), "the target remains");
        let o = gvnix_applet_api::testing::run::<Unlink>(&[&t], b"");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert!(!std::path::Path::new(&t).exists());
    }
}
