//! `wc`: Count lines, words, characters, bytes, and the maximum line length of each input.
//!
//! Spec card: `docs/applets/wc.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
/// The C-library character classes `-w` and `-L` need in this locale, as ranges.
mod charclass;
/// The counting: GNU's `wc.c` state machine over chunks.
mod count;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
/// GNU's text for the rows of `coreutils.wc@1` (04 §9): the columns, their order, their
/// width, and the name or `total` after them.
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Wc;

impl AppletImpl for Wc {
    type Args = args::WcArgs;

    const META: AppletMeta = AppletMeta {
        name: "wc",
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

    /// The rows of `coreutils.wc@1` are counts; the text GNU writes for them is columns of
    /// a single width, in `wc.c`'s order, followed by the input's name or `total` — none of
    /// which is a field of the row. The width is not either: it is a property of the run, so
    /// `run` works it out from the inputs' sizes (as GNU does, before reading any of them)
    /// and leaves it on the invocation for this formatter to read (`args::TextWidth`).
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::WcText::new(a)))
    }
}

register_applet!(Wc);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Wc::manifest() {
            assert!(d.name.starts_with("wc."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for argv in [
            vec![],
            vec!["-l"],
            vec!["f1", "f2"],
            vec!["--files0-from=list"],
            vec!["--help"],
        ] {
            let a = args::parse(&args::matches_for(&argv), &args::ctx_for(&argv)).expect("parse");
            for act in Wc::actions(&a, &PlanCtx::default()) {
                assert!(
                    Wc::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        for argv in [vec![], vec!["-lwmcL"], vec!["--total=only", "f"]] {
            let a = args::parse(&args::matches_for(&argv), &args::ctx_for(&argv)).expect("parse");
            assert!(Wc::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
        }
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Wc>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // An empty pipe: not a file, so the reference's minimum column width.
        assert_eq!(out.stdout, b"      0       0       0\n");
    }
}
