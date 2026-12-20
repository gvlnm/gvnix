//! `pwdx`: Print the current working directory of processes: `ctx.process(pid, Want{cwd})` (the `cwd` link, already read by `ps`); `GVNIX_TEST_PROC` fixtures have `cwd` links. Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).
//!
//! Spec card: `docs/applets/pwdx.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Pwdx;

impl AppletImpl for Pwdx {
    type Args = args::PwdxArgs;

    const META: AppletMeta = AppletMeta {
        name: "pwdx",
        version: "0.1.0",
        gnu_ref: "procps-ng 4.0.4 (`pwdx`)",
        upstream: "uutils/procps@7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::LINUX,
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

    fn usage_hint() -> Option<String> {
        // procps prints the whole usage after every option error, so there is no "Try"
        // line of its own (04 api-0.44).
        args::usage_hint()
    }

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        if a.display.is_some() {
            // `-h`/`-V` write bytes of their own; there are no rows to render.
            return None;
        }
        Some(Box::new(text::PxText::new(&a.operands)))
    }
}

register_applet!(Pwdx);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Pwdx::manifest() {
            assert!(d.name.starts_with("pwdx."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["pwdx", "1"]);
        let a = Pwdx::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Pwdx::actions(&a, &PlanCtx::default()) {
            assert!(
                Pwdx::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["pwdx", "1"]);
        let a = Pwdx::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Pwdx::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn help_runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Pwdx>(&["-h"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, args::USAGE_TEXT.as_bytes());
    }

    #[test]
    fn pwdx_has_one_failure_code() {
        // one exit code for everything: usage, a missing process, an invalid operand
        assert_eq!(Pwdx::USAGE_EXIT, 1);
        assert_eq!(Pwdx::FAILURE_EXIT, 1);
    }
}
