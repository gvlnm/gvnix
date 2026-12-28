//! `free`: Print memory and swap use from `/proc/meminfo` (`RunCtx::proc_read("meminfo")`).
//! Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the gnu-diff matrix on the argument handling (`tests/gnu-diff.yaml`) — the numbers are the live machine's and no two reads of `/proc/meminfo` agree.
//!
//! The derived fields are procps-ng 4.0.4's (`library/meminfo.c`): `used = MemTotal −
//! MemAvailable` (with spec card §1's `total − free − buffers − cache` NOT what the
//! reference computes — see NOTES.md), `cache = Cached + SReclaimable`, `available =
//! MemAvailable` with `MemFree` fallbacks. Spec card: `docs/applets/free.md`. Contract:
//! `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
pub mod text;

use gvnix_applet_api::prelude::*;

pub struct Free;

impl AppletImpl for Free {
    type Args = args::FreeArgs;

    const META: AppletMeta = AppletMeta {
        name: "free",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "procps-ng 4.0.4 (`free`)",
        upstream: "uutils/procps@7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet(1 | 4),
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
        Some(Box::new(text::FreeText::new(a)))
    }

    fn usage_hint() -> Option<String> {
        // procps prints its whole usage block after every option error, not a "Try"
        // line (free.c:356-364).
        Some(args::USAGE_TAIL.to_string())
    }
}

register_applet!(Free);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Free::manifest() {
            assert!(d.name.starts_with("free."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["free"]);
        let a = Free::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Free::actions(&a, &PlanCtx::default()) {
            assert!(
                Free::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["free"]);
        let a = Free::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Free::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Free>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
