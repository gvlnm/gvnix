//! `mv`: Move (rename) files.
//!
//! Spec card: `docs/applets/mv.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Mv;

impl AppletImpl for Mv {
    type Args = args::MvArgs;

    const META: AppletMeta = AppletMeta {
        name: "mv",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Effect,
        // The stage reads one thing: the answers to the prompt it issues itself when a
        // destination is not writable (card §2's last row, api-0.79; GNU's `yesno()`
        // reads its own stdin). Nothing else is taken from it. Same shape as
        // `applets/rm/src/lib.rs:29-40`.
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

    /// `mv: renamed 'a' -> 'b'` / `mv: copied 'a' -> 'b'` for every move `-v` reports,
    /// as GNU's `emit_verbose` prints it (04 §9).
    fn text_formatter(_: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::MvText))
    }

    /// GNU's `usage (EXIT_FAILURE)` (`mv.c:281`): 1, not 2.
    const USAGE_EXIT: u8 = 1;
}

register_applet!(Mv);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Mv::manifest() {
            assert!(d.name.starts_with("mv."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for args in [&["a", "b"][..], &["-f", "-t", "d", "a"][..]] {
            let m = args::matches_for(args);
            let a = args::parse(&m, &args::ctx_for(args)).expect("parse");
            for act in Mv::actions(&a, &PlanCtx::default()) {
                assert!(
                    Mv::manifest().iter().any(|d| d.name == act.name),
                    "{} {:?}",
                    act.name,
                    args
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        for args in [&["a", "b"][..], &["-v", "a", "b"][..]] {
            let m = args::matches_for(args);
            let a = args::parse(&m, &args::ctx_for(args)).expect("parse");
            let d = Mv::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(d.schema.id.to_string(), "coreutils.mv@1");
            assert!(Mv::text_formatter(&a, &d.schema).is_some());
        }
    }

    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Mv::META.name, "mv");
        assert_eq!(Mv::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Mv::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Mv::META.kind, AppletKind::Effect);
        // Card §1, clarified with api-0.79: `Bytes` — the answers to the prompt
        // §2 asks for; nothing else this applet reads from stdin.
        assert_eq!(Mv::META.input, InputKind::Bytes);
        assert_eq!(Mv::META.platforms, PlatformSet::ALL);
        // `bounded_memory: true` (the card's §1) is not asserted here — a constant
        // assertion on a literal is optimized away. It is pinned by G7's
        // `mv-bounded-mem` and by G10 (NOTES.md, "Performance (G10)").
        // Card §1's `Input ports (AppletMeta.inputs)`: `in`, the prompt answers —
        // the same single input `applets/rm/src/lib.rs:34` declares.
        assert_eq!(Mv::META.inputs, &[PortDef::IN]);
        assert_eq!(Mv::META.outputs, [PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            Mv::META.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml"
        );
        assert_eq!(Mv::USAGE_EXIT, 1, "GNU's usage (EXIT_FAILURE), mv.c:281");
    }
}
