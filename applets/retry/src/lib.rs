//! `retry`: Run a command again until it succeeds (*wait*, the default), or on a fixed schedule for ever
//!
//! Spec card: `docs/applets/retry.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod sched;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Retry;

impl AppletImpl for Retry {
    type Args = args::RetryArgs;

    const META: AppletMeta = AppletMeta {
        name: "retry",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "n/a (gvnix-native)",
        upstream: "fresh",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// retry's own failures (usage, a write error) are 125, as `env`'s and `timeout`'s, so
    /// they are told from the command's (card §7 pitfall 1).
    const USAGE_EXIT: u8 = 125;
    const FAILURE_EXIT: u8 = 125;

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

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::RetryText {
            watch: matches!(a.mode, args::Mode::Watch { .. }),
        }))
    }

    fn run(a: &Self::Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        run::run(a, ctx, io)
    }
}

register_applet!(Retry);

/// The gvnix applet `name` names, if any (card §2): a bare name, no `/`.
pub(crate) fn applet_named(name: &OsStr) -> Option<&'static str> {
    if Path::new(name).components().count() > 1 {
        return None;
    }
    gvnix_applet_api::find(name.to_str()?).map(|a| a.meta().name)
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
        for d in Retry::manifest() {
            assert!(d.name.starts_with("retry."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn plan_runs_nothing_and_prints_the_schedule() {
        let out = gvnix_applet_api::testing::run::<Retry>(
            &[
                "--plan",
                "--tries",
                "3",
                "--min-sleep",
                "2s",
                "no-such-program-xyz",
                "a",
            ],
            b"",
        );
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "attempt 1: at once\nattempt 2: after 2s\nattempt 3: after 2s\n"
        );
    }

    /// An external program runs in-process tests too (a gvnix child needs the gvnix
    /// binary: the goldens cover those). Sleeps are capped by `GVNIX_TEST_MAX_SLEEP` in
    /// the goldens; here they are zero.
    #[test]
    fn an_external_program_until_it_succeeds_or_the_tries_run_out() {
        let dir = std::env::temp_dir().join(format!("gvnix-retry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let flag = dir.join("flag");
        let script = format!(
            "n=$(cat {f} 2>/dev/null || echo 0); n=$((n+1)); echo $n > {f}; [ $n -ge 3 ]",
            f = flag.display()
        );
        let r = |extra: &[&str]| {
            let _ = std::fs::remove_file(&flag);
            let mut a = vec!["--min-sleep", "0"];
            a.extend_from_slice(extra);
            a.extend_from_slice(&["/bin/sh", "-c", &script]);
            gvnix_applet_api::testing::run::<Retry>(&a, b"")
        };
        let out = r(&[]);
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        assert!(out.stdout.is_empty(), "wait mode is silent");
        assert_eq!(std::fs::read_to_string(&flag).unwrap().trim(), "3");
        let out = r(&["--tries", "2"]);
        assert_eq!(out.code, 1);
        assert_eq!(std::fs::read_to_string(&flag).unwrap().trim(), "2");
        let out = r(&["--tries", "2", "-v"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("retry: attempt 1/2 failed (exit 1), next in 0ms")
                && err.contains("retry: attempt 2/2 failed (exit 1)\n"),
            "{err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_that_cannot_run_stops_at_once() {
        let out = gvnix_applet_api::testing::run::<Retry>(
            &["--min-sleep", "0", "no-such-program-xyz", "a"],
            b"",
        );
        assert_eq!(out.code, 127, "{}", String::from_utf8_lossy(&out.stderr));
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("no-such-program-xyz"), "{err}");
    }

    #[test]
    fn an_attempt_timeout_stops_the_attempt() {
        let t = std::time::Instant::now();
        let out = gvnix_applet_api::testing::run::<Retry>(
            &[
                "--tries",
                "2",
                "--min-sleep",
                "0",
                "--attempt-timeout",
                "100ms",
                "/bin/sh",
                "-c",
                "exec sleep 30",
            ],
            b"",
        );
        assert_eq!(out.code, 1, "{}", String::from_utf8_lossy(&out.stderr));
        assert!(
            t.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            t.elapsed()
        );
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let a = args::parse_args(&["true"]).expect("parse");
        for act in Retry::actions(&a, &PlanCtx::default()) {
            assert!(
                Retry::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse_args(&["true"]).expect("parse");
        assert!(Retry::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn no_command_is_a_usage_error_with_125() {
        let out = gvnix_applet_api::testing::run::<Retry>(&[], b"");
        assert_eq!(out.code, 125, "{}", String::from_utf8_lossy(&out.stderr));
    }
}
