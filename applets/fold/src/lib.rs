//! `fold`: Wrap each input line to fit a width.
//!
//! Spec card: `docs/applets/fold.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Fold;

impl AppletImpl for Fold {
    type Args = args::FoldArgs;

    // 04 §2 (api-0.45): fold's optstring spells every digit `N::` — the value of one of
    // these shorts is the rest of its own word — so the core hands clap `-N=rest` and its
    // option check stops the cluster at the digit (`fold -5x` is the invalid width `5x`,
    // not `invalid option -- 'x'`; measured against the reference).
    const INLINE_SHORT_VALUES: &'static [char] = args::OBS_LETTERS;

    // api-0.80 (04 §2, "Value errors before a later getopt error"): `fold.c` checks the
    // width value inside its option loop (fold.c:255 the `while ((optc = getopt_long …))`
    // loop, fold.c:280-282 `case 'w':` → lib/xdectoint.c:70 `error (EXIT_FAILURE, …)`),
    // so `fold -w x -w` must report `invalid number of columns: ‘x’`, not the getopt
    // error. `parse` answers GNU's loop: see `args::parse` for the division.
    const OPTIONS_IN_ORDER: bool = true;

    const META: AppletMeta = AppletMeta {
        name: "fold",
        version: "0.1.1",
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
}

register_applet!(Fold);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Fold::manifest() {
            assert!(d.name.starts_with("fold."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["fold"]);
        let a = Fold::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Fold::actions(&a, &PlanCtx::default()) {
            assert!(
                Fold::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["fold"]);
        let a = Fold::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Fold::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Fold>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The opt-in itself, through the core: `args.rs` builds the cut by hand and so
    /// passes whatever `OPTIONS_IN_ORDER` says. This goes through the registry
    /// (`registry.rs:217-234`), so it fails if the constant is dropped: the width
    /// `fold.c` refuses inside its loop (fold.c:280-282) is what reaches the user,
    /// and the post-loop operand decision (fold.c:294-300) stays behind getopt's error.
    #[test]
    fn option_values_reach_the_user_in_gnus_order() {
        let run = |argv: &[&str]| -> (String, u8) {
            let o = gvnix_applet_api::testing::run::<Fold>(argv, b"");
            (String::from_utf8_lossy(&o.stderr[..]).to_string(), o.code)
        };
        for (argv, want) in [
            (
                vec!["-w", "x", "-w"],
                "fold: invalid number of columns: ‘x’\n",
            ),
            (
                vec!["-w", "x", "-Q"],
                "fold: invalid number of columns: ‘x’\n",
            ),
            (
                vec!["-w", "x", "--bogus"],
                "fold: invalid number of columns: ‘x’\n",
            ),
            (vec!["-2b", "-Q"], "fold: invalid number of columns: ‘2b’\n"),
        ] {
            let (err, code) = run(&argv);
            assert_eq!(err, want, "{argv:?}: one line, no Try line");
            assert_eq!(code, 1, "{argv:?}");
        }
        // After the loop (fold.c:294-300): the operand `nope` is never opened, the
        // getopt error wins.
        let (err, code) = run(&["-w", "5", "nope", "-Q"]);
        assert_eq!(
            err,
            "fold: invalid option -- 'Q'\nTry 'fold --help' for more information.\n"
        );
        assert_eq!(code, 1);
    }
}
