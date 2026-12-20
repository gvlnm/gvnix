//! `csplit`: Split a file into pieces at line numbers and regular-expression matches (`N`, `/RE/[OFFSET]`, `%RE%[OFFSET]`, `{N}`, `{*}`), writing `xx00`, `xx01`, … and printing each piece's size. Files are created through `ctx.fs()` (`applets/split`, merged, is the template for writing pieces); regexes are the core's GNU BRE (`gnu::posix_regex`, as `grep -G`/`expr`).
//!
//! Spec card: `docs/applets/csplit.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Csplit;

impl AppletImpl for Csplit {
    type Args = args::CsplitArgs;

    const META: AppletMeta = AppletMeta {
        name: "csplit",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: false,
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

    /// The rows of `coreutils.csplit@1` are pieces; the text GNU writes for them is each
    /// piece's size in bytes, one per line and nothing else (`csplit.c:985`). The piece's
    /// name is not part of that text, so it is only in the row form.
    fn text_formatter(_a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::CsplitText::new()))
    }
}

register_applet!(Csplit);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Csplit::manifest() {
            assert!(d.name.starts_with("csplit."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let a = args::a(&["s", "4"]);
        for act in Csplit::actions(&a, &PlanCtx::default()) {
            assert!(
                Csplit::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::a(&["s", "4"]);
        assert!(Csplit::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        // The `--help` path: it prints and exits without touching the file system, so the
        // run needs no scratch directory (a real split would create `xx00`, … in the CWD).
        let out = gvnix_applet_api::testing::run::<Csplit>(&["--help"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stdout).starts_with("Usage: csplit"),
            "stdout: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}
