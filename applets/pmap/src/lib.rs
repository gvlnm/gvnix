//! `pmap`: Report the memory map of processes from `/proc/PID/maps` (and `smaps` for `-x`, `-X`, `-XX`) via `RunCtx::proc_read`; the command line from the process API. Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).
//!
//! Spec card: `docs/applets/pmap.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Pmap;

impl AppletImpl for Pmap {
    type Args = args::PmapArgs;

    const META: AppletMeta = AppletMeta {
        name: "pmap",
        version: "0.1.0",
        gnu_ref: "procps-ng 4.0.4 (`pmap`)",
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

    /// Item 8 of review round 1 (job 293): after an option error the reference prints
    /// its whole usage text (`usage (stderr)`), in place of the "Try" line.
    fn usage_hint() -> Option<String> {
        args::usage_hint()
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

    fn text_formatter(a: &Self::Args, s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        let _ = s;
        Some(Box::new(text::PmapFormatter::new(a)))
    }
}

register_applet!(Pmap);

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixture tree every in-process run reads instead of `/proc`
    /// (`GVNIX_TEST_PROC`, `gvnix_sys::process_source_at`).
    fn fixture_env() -> (&'static str, String) {
        (
            "GVNIX_TEST_PROC",
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pmap/proc").to_string(),
        )
    }

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Pmap::manifest() {
            assert!(d.name.starts_with("pmap."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["pmap", "1"]);
        let a = Pmap::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Pmap::actions(&a, &PlanCtx::default()) {
            assert!(
                Pmap::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["pmap", "1"]);
        let a = Pmap::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Pmap::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// The run against the fixture tree: the header line, the mapping rows and the
    /// trailer of the default format (the goldens pin the bytes; this pins the shape).
    #[test]
    fn runs_in_process() {
        let (k, v) = fixture_env();
        let out = gvnix_applet_api::testing::run_env::<Pmap>(&["1"], b"", &[(k, v.as_str())]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).expect("utf8");
        assert!(text.starts_with("1:   /bin/sh -c echo hi\n"), "{text}");
        assert!(text.ends_with(&format!(" total {:>16}K\n", 52)), "{text}");
    }
}
