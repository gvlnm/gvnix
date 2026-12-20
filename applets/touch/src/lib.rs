//! `touch`: Change file timestamps, creating files if needed.
//!
//! Spec card: `docs/applets/touch.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Touch;

impl AppletImpl for Touch {
    type Args = args::TouchArgs;

    const META: AppletMeta = AppletMeta {
        name: "touch",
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

    /// The reference checks two option values *inside* its `getopt_long` loop, so a
    /// bad value is reported before any later option is read (04 section 2, api-0.80):
    /// `touch -t x -Q` says `invalid date format 'x'` and never reaches `-Q` (measured,
    /// and golden `touch-err-stamp-then-unknown` in tests/golden/errors.yaml).
    ///
    /// In the loop (`touch.c:277-334`): `case 't'` at `touch.c:309-318` (`posixtime`
    /// then `error (EXIT_FAILURE, …)`) and `case TIME_OPTION` at `touch.c:320-322`
    /// (`XARGMATCH`). After the loop: the conflict check at `touch.c:445-449`, the
    /// reference stat at `touch.c:445-452`, `-d` at `touch.c:465-483` via
    /// `date_relative` (`touch.c:108-115`), the obsolete operand at `touch.c:531-549`,
    /// and the missing operand at `touch.c:521-524`. NOTES.md keeps the list.
    const OPTIONS_IN_ORDER: bool = true;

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

register_applet!(Touch);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Touch::manifest() {
            assert!(d.name.starts_with("touch."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    // Every action this applet can emit is in the manifest, whichever arguments came
    // (`touch` always has a write, and `-r` adds a read: card §5). `actions::actions`
    // itself is tested in src/actions.rs, per row.
    #[test]
    fn actions_of_a_run_with_operands_are_in_the_manifest() {
        let m = args::command().get_matches_from(["touch", "f", "g"]);
        let a = Touch::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Touch::actions(&a, &PlanCtx::default()) {
            assert!(
                Touch::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_for_a_real_invocation() {
        // `describe()` does not depend on the arguments (plan.rs), and neither `parse`
        // nor `describe` is reached without an operand (`touch.c:521-524`).
        for argv in [vec!["touch", "f"], vec!["touch", "-r", "ref", "-c", "f"]] {
            let m = args::command().get_matches_from(&argv);
            let a = Touch::parse(&m, &ParseCtx::default()).expect("parse");
            assert!(
                Touch::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok(),
                "{argv:?}"
            );
        }
    }

    #[test]
    fn runs_in_process() {
        // The same guard the `run` tests use, so a failure here leaves nothing in /tmp
        // (08 §4 step 9.8). A real invocation end to end: parse, describe, run. With no
        // time option the applet asks the *system* for "now" (spec card §7 pitfall 1,
        // api-0.91's `SetTime::Now`), so this reads the clock it must not name.
        let d = crate::run::tests::dir("lib");
        crate::run::tests::is_now(&d, "f", &[0, 1], || {
            let (c, o, e) = crate::run::tests::run_in(&d, vec![OsString::from("f")], vec![]);
            assert_eq!(c, 0, "stderr: {e}");
            assert_eq!(o, "");
            assert_eq!(e, "");
            assert!(d.join("f").exists());
        });
    }
}
