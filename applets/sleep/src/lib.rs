//! `sleep`: Delay for a specified amount of time.
//!
//! Spec card: `docs/applets/sleep.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Sleep;

impl AppletImpl for Sleep {
    type Args = args::SleepArgs;

    const META: AppletMeta = AppletMeta {
        name: "sleep",
        version: "0.1.0",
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

register_applet!(Sleep);

/// The interval these arguments would sleep for, or `None` when they are not a valid
/// invocation — an option error, or an operand that is not an interval — in which case
/// nothing sleeps.
///
/// `pub` for the G9 fuzz targets only, which have to bound their own wall clock: libFuzzer's
/// per-input budget is 5 s (05 G9) and a random vector like `9` or `1e300` names an
/// interval of years. This is the applet's real argument path — the core's option check, then
/// clap, then [`AppletImpl::parse`] — so a panic, a wrong acceptance, or a hang in the
/// interval reader still shows up in the fuzz run; only the wait itself is skipped. See
/// `CONTRACT_REQUEST.md`: with a core-side cap on `RunCtx::sleep` (the family of
/// `GVNIX_TEST_*` test hooks) the targets would not need this.
impl Sleep {
    /// The interval these arguments would sleep for, or `None` when they are not a valid
    /// invocation — an option error, or an operand that is not an interval — in which case
    /// nothing sleeps.
    ///
    /// Public for the G9 fuzz targets only, which have to bound their own wall clock:
    /// libFuzzer's per-input budget is 5 s (05 G9) and a random vector like `9` or `1e300`
    /// names an interval of years. This is the applet's real argument path — the core's
    /// option check, then clap, then [`AppletImpl::parse`] — so a panic, a wrong
    /// acceptance, or a hang in the interval reader still shows up in the fuzz run; only the
    /// wait itself is skipped. See `CONTRACT_REQUEST.md`: with a core-side cap on
    /// `RunCtx::sleep` (the family of `GVNIX_TEST_*` test hooks) the targets would not need
    /// this.
    pub fn planned_interval(args: &[&str]) -> Option<std::time::Duration> {
        use gvnix_applet_api::Registration;
        let argv: Vec<OsString> = args.iter().map(OsString::from).collect();
        let applet = Registration::new::<Sleep>().applet();
        applet.options().check(&argv).ok()?;
        let m = args::command()
            .try_get_matches_from(
                std::iter::once(OsString::from("sleep")).chain(argv.iter().cloned()),
            )
            .ok()?;
        let ctx = ParseCtx {
            prog: "sleep".into(),
            args: argv,
            ..Default::default()
        };
        Sleep::parse(&m, &ctx).ok().map(|a| a.total())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Sleep::manifest() {
            assert!(d.name.starts_with("sleep."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        // `sleep` needs at least one NUMBER (GNU's "missing operand"), so the default
        // invocation under test has one
        let a =
            args::parse(&args::matches_for(&["0.001"]), &args::ctx_for(&["0.001"])).expect("parse");
        for act in Sleep::actions(&a, &PlanCtx::default()) {
            assert!(
                Sleep::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse(&args::matches_for(&["0"]), &args::ctx_for(&["0"])).expect("parse");
        assert!(Sleep::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn no_operand_is_gnu_usage_error_not_a_panic() {
        let out = gvnix_applet_api::testing::run::<Sleep>(&[], b"");
        assert_eq!(out.code, 1, "GNU exits 1 for a missing operand");
        assert!(out.stdout.is_empty());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Sleep>(&["0.001"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty(), "sleep writes nothing");
    }

    /// The helper the G9 targets use must answer what a real run would do: the same
    /// interval for a valid vector, and nothing at all (`None`) for a vector that never
    /// reaches `run()`.
    #[test]
    fn planned_interval_follows_the_real_argument_path() {
        use std::time::Duration;
        assert_eq!(
            Sleep::planned_interval(&["0.5"]),
            Some(Duration::from_millis(500))
        );
        assert_eq!(
            Sleep::planned_interval(&["1", "2"]),
            Some(Duration::from_secs(3))
        );
        assert_eq!(
            Sleep::planned_interval(&["0.001m", "0.01s"]),
            Some(Duration::from_millis(70))
        );
        assert_eq!(
            Sleep::planned_interval(&["--", "9"]),
            Some(Duration::from_secs(9))
        );
        assert_eq!(Sleep::planned_interval(&["inf"]), Some(Duration::MAX));
        assert_eq!(Sleep::planned_interval(&["1e300"]), Some(Duration::MAX));
        // no interval: an invalid operand, no operand, an option error, a help flag
        assert_eq!(Sleep::planned_interval(&["x"]), None);
        assert_eq!(Sleep::planned_interval(&[]), None);
        assert_eq!(
            Sleep::planned_interval(&["-1"]),
            None,
            "a glibc option error"
        );
        assert_eq!(Sleep::planned_interval(&["--help"]), Some(Duration::ZERO));
        assert_eq!(
            Sleep::planned_interval(&["--version"]),
            Some(Duration::ZERO)
        );
    }
}
