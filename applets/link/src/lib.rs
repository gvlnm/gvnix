//! `link`: Make a hard link `FILE2` to an existing `FILE1` by calling `link`: no options. `applets/ln` (merged) is the template for creating links through the core (`gvnix_applet_api::fs::hard_link`), so the auth policy sees the new name (class Write) before it is made. Never `std::fs`.
//!
//! Spec card: `docs/applets/link.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Link;

impl AppletImpl for Link {
    type Args = args::LinkArgs;

    const META: AppletMeta = AppletMeta {
        name: "link",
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

register_applet!(Link);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Link::manifest() {
            assert!(d.name.starts_with("link."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["link", "a", "b"]);
        let a = Link::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Link::actions(&a, &PlanCtx::default()) {
            assert!(
                Link::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["link", "a", "b"]);
        let a = Link::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Link::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// G11: one version, and it comes from Cargo.toml.
    #[test]
    fn the_version_is_the_package_version() {
        assert_eq!(Link::META.version, env!("CARGO_PKG_VERSION"));
    }

    /// The meta matches the spec card header: name, `gnu_ref`, `upstream`, kind, input,
    /// platforms, `bounded_memory`, ports.
    #[test]
    fn the_meta_is_the_cards() {
        assert_eq!(Link::META.name, "link");
        assert_eq!(Link::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Link::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Link::META.kind, AppletKind::Effect);
        assert_eq!(Link::META.input, InputKind::None);
        assert_eq!(Link::META.platforms, PlatformSet::ALL);
        let bounded = &Link::META.bounded_memory;
        assert!(*bounded, "the card says bounded_memory: true");
        assert!(Link::META.inputs.is_empty());
        assert_eq!(Link::META.outputs, &[PortDef::OUT, PortDef::ERR]);
    }

    /// In-process: a missing operand is GNU's message and exit 1, and nothing else is
    /// touched. (`run.rs`'s tests do the file-system work in their own trees.)
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Link>(&[], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "link: missing operand\nTry 'link --help' for more information.\n"
        );
    }
}
