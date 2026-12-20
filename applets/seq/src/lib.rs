//! `seq`: Print a sequence of numbers.
//!
//! Spec card: `docs/applets/seq.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
/// Exact decimal arithmetic: the value model behind `seq` (see `num` and `UPSTREAM.md`).
mod dec;
mod num;
/// printf-style number formatting: `-f` and the derived default format.
mod numfmt;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
/// GNU's text for the rows of `coreutils.seq@1` (04 §5, api-0.9).
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Seq;

impl AppletImpl for Seq {
    type Args = args::SeqArgs;

    const META: AppletMeta = AppletMeta {
        name: "seq",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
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

    /// The rows of `coreutils.seq@1` carry the text GNU prints for a value (`run` formats
    /// it once, with the format this applet derives from the arguments), so all the
    /// formatter adds is what a row cannot carry: the separator between them and the newline
    /// that ends the stream (04 §5). `--help`, `--version` and a bad `-f` produce text that
    /// is not a row, and keep passing through as bytes.
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        match a {
            crate::args::SeqArgs::Seq(inv) => Some(Box::new(text::SeqText::new(inv))),
            _ => None,
        }
    }
}

register_applet!(Seq);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Seq::manifest() {
            assert!(d.name.starts_with("seq."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let a = args::parse(&args::matches_for(&["5"]), &args::ctx_for(&["5"])).expect("parse");
        for act in Seq::actions(&a, &PlanCtx::default()) {
            assert!(
                Seq::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse(&args::matches_for(&["5"]), &args::ctx_for(&["5"])).expect("parse");
        assert!(Seq::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Seq>(&["5"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"1\n2\n3\n4\n5\n");
    }

    /// No operands is GNU's `missing operand`, with its `Try` line and exit 1; the core
    /// prints a `UsageError` that way (04 §2).
    #[test]
    fn missing_operand_is_a_usage_error() {
        let out = gvnix_applet_api::testing::run::<Seq>(&[], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "seq: missing operand\nTry 'seq --help' for more information.\n"
        );
        assert!(out.stdout.is_empty());
    }
}
