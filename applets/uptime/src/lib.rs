//! `uptime`: Print the time, how long the system has been up, the number of logged-in users and the load averages, as procps-ng's `uptime` (Ubuntu's; the coreutils one is not installed there). Reads `uptime` and `loadavg` with `RunCtx::proc_read`; the users come from utmp (`/run/utmp`, `USER_PROCESS` entries, Linux's 384-byte record) through `ctx.fs()`, 0 when it is missing (containers). The clock is `ctx.clock()` (tests pin it). Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).
//!
//! Spec card: `docs/applets/uptime.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
pub(crate) mod text;
mod upstream;
mod utmp;

use gvnix_applet_api::prelude::*;

pub struct Uptime;

impl AppletImpl for Uptime {
    type Args = args::UptimeArgs;

    const META: AppletMeta = AppletMeta {
        name: "uptime",
        version: "0.1.2",
        gnu_ref: "procps-ng 4.0.4 (`uptime`)",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet(1 | 2 | 4),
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

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        if a.display.is_some() {
            // `-h`, `-V`, `-s` write bytes of their own; there are no rows to render.
            return None;
        }
        Some(Box::new(text::UpText {
            pretty: a.pretty,
            tz: a.tz,
        }))
    }
}

register_applet!(Uptime);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Uptime::manifest() {
            assert!(d.name.starts_with("uptime."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["uptime"]);
        let a = Uptime::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Uptime::actions(&a, &PlanCtx::default()) {
            assert!(
                Uptime::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["uptime"]);
        let a = Uptime::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Uptime::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Uptime>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
