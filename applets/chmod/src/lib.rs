//! `chmod`: Change file mode bits.
//!
//! Spec card: `docs/applets/chmod.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Chmod;

impl AppletImpl for Chmod {
    type Args = args::ChmodArgs;

    const META: AppletMeta = AppletMeta {
        name: "chmod",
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

    /// GNU's optstring (`chmod.c:392-393`) gives every mode letter an optional value that
    /// is the rest of its own word, and `chmod.c:462-478` takes the *whole argument* as the
    /// mode text — `-w,-x`, `-Rv755` and `-u+x,-w` are each one mode. The core therefore
    /// has to hand such a cluster to clap as `-w=,-x` (api-0.45, `getopt::inline_optional_
    /// shorts`); without it clap ends the cluster at the inner `-`, reports an unknown
    /// argument, and `chmod -u+x,-w f` answers `unrecognized option ‘--’` where the reference
    /// changes the mode. Measured; the rows are in `tests/gnu-diff.yaml`.
    const INLINE_SHORT_VALUES: &'static [char] = args::MODE_LETTERS;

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

    /// The `-v`/`-c` lines, as GNU's `describe_change` writes them (04 §9). Like
    /// `mkdir`'s, the formatter does not need the arguments: `-c` only ever emits the
    /// rows of a real change, so the row itself says which line to print.
    fn text_formatter(_: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::ChmodText))
    }
}

register_applet!(Chmod);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Chmod::manifest() {
            assert!(d.name.starts_with("chmod."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::matches_for(&["755", "f"]);
        let a = args::parse(&m, &args::ctx_for(&["755", "f"])).expect("parse");
        for act in Chmod::actions(&a, &PlanCtx::default()) {
            assert!(
                Chmod::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::matches_for(&["755", "f"]);
        let a = args::parse(&m, &args::ctx_for(&["755", "f"])).expect("parse");
        let d = Chmod::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.schema.id.to_string(), "coreutils.chmod@1");
        assert!(Chmod::text_formatter(&a, &d.schema).is_some());
    }

    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Chmod::META.name, "chmod");
        assert_eq!(Chmod::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Chmod::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Chmod::META.kind, AppletKind::Effect);
        assert_eq!(Chmod::META.input, InputKind::None);
        assert_eq!(Chmod::META.platforms, PlatformSet::UNIX);
        let bounded = Chmod::META.bounded_memory;
        assert!(bounded, "the card says bounded_memory: true");
        assert!(Chmod::META.inputs.is_empty(), "the card: no input ports");
        assert_eq!(Chmod::META.outputs, [PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            Chmod::META.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml"
        );
    }
}
