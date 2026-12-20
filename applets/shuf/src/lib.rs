//! `shuf`: Write a random permutation of the input lines, of the `-e` arguments, or of the numbers
//!
//! Spec card: `docs/applets/shuf.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod rand;
mod randperm;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Shuf;

impl AppletImpl for Shuf {
    type Args = args::ShufArgs;

    const META: AppletMeta = AppletMeta {
        name: "shuf",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: false,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
    }

    /// `shuf.c` checks `-n`, `-i` and the `-e`/`-i` combination inside its `getopt_long`
    /// loop (shuf.c:413-436), so a bad value is reported before an option error that
    /// follows it — `shuf -r -n 1K -e a` says `invalid line count: ‘1K’`, and never
    /// reaches what comes after. `args.rs` splits the checks into the reference's in-loop
    /// and post-loop halves and honours `ctx.options_cut` (04 §2, api-0.80; NOTES.md).
    const OPTIONS_IN_ORDER: bool = true;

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

    /// 04 §2 "`unbounded`", api-0.38, and spec card §7.4: `-r` without `-n` never ends by
    /// itself — the reference's `head_lines` is `SIZE_MAX` (shuf.c:373) and its repeat loop
    /// runs until the reader stops. With `-n` the count ends it, and without `-r` the input
    /// does, so this is exactly `-r` with no `-n`.
    fn unbounded(a: &Self::Args) -> bool {
        a.repeat && a.head_count == args::NO_HEAD_COUNT
    }

    /// 04 §9: the text bytes of a row are the line plus the run's delimiter (`text.rs`);
    /// `n` and `index` are never printed.
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(crate::text::ShufText::new(a)))
    }
}

register_applet!(Shuf);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Shuf::manifest() {
            assert!(d.name.starts_with("shuf."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["shuf"]);
        let a = Shuf::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Shuf::actions(&a, &PlanCtx::default()) {
            assert!(
                Shuf::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["shuf"]);
        let a = Shuf::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Shuf::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Shuf>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Spec card §7.4 and 04 §2: only `-r` without a head count is endless.
    #[test]
    fn unbounded_only_with_repeat_and_no_head_count() {
        for argv in [&["-r"][..], &["--repeat"][..]] {
            let a = args::tests::p(argv);
            assert!(Shuf::unbounded(&a), "{argv:?}");
        }
        for argv in [
            &["-n", "5", "-r"][..],
            &["-n", "1", "--repeat"][..],
            // `-r -n 0` writes nothing: `shuf.c:575` never enters the loop.
            &["-r", "-n", "0"][..],
            &["-e", "a"][..],
            &[][..],
        ] {
            let a = args::tests::p(argv);
            assert!(!Shuf::unbounded(&a), "{argv:?}");
        }
    }
}
