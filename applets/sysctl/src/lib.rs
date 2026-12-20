//! `sysctl`: Read kernel parameters under `/proc/sys` (`RunCtx::proc_read("sys/…")`, `RunCtx::proc_list` for `-a`). Read-only in 0.1: writing is an Admin action for a later version. Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).
//!
//! Spec card: `docs/applets/sysctl.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Sysctl;

impl AppletImpl for Sysctl {
    type Args = args::SysctlArgs;

    const META: AppletMeta = AppletMeta {
        name: "sysctl",
        version: "0.1.1",
        gnu_ref: "procps-ng 4.0.4 (`sysctl`)",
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

    /// procps `sysctl` prints every option-table error with its message on stderr and
    /// its whole usage text on **stdout**, exiting 0, and with no Try line (release sweep
    /// 12a, job 365; api-0.146). Its non-option errors (`no variables specified`, the
    /// `-N`/`-q` conflict, the write refusal) keep the Try line and exit 1.
    const USAGE_EXIT: u8 = 0;
    const USAGE_ON_STDOUT: bool = true;

    fn usage_hint() -> Option<String> {
        Some(args::USAGE_TEXT.to_string())
    }

    /// `--dry-run`: procps' own option ("Print the key and values but do not write"),
    /// so `--dr` and every other abbreviation of it must resolve (job 365). The core
    /// reserves the exact name; procps only acts on it when writing, and 0.1 refuses
    /// every write, so on reads it is accepted and ignored (NOTES.md).
    const CLAIMED_OPTIONS: &'static [&'static str] = &["dry-run"];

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

    /// GNU's line: one variable per row, `key = value` (or the bare value with `-n`, the
    /// bare key with `-N`) — 04 §9. The formatter is built from the arguments, because
    /// which of the forms a variable takes is decided by the flags, not by the query.
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        if a.help || a.version {
            // `-h`/`-V` write bytes of their own; there are no rows to render.
            return None;
        }
        Some(Box::new(text::SysctlText::new(a.names, a.values)))
    }
}

register_applet!(Sysctl);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Sysctl::manifest() {
            assert!(d.name.starts_with("sysctl."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["sysctl"]);
        let a = Sysctl::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Sysctl::actions(&a, &PlanCtx::default()) {
            assert!(
                Sysctl::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["sysctl"]);
        let a = Sysctl::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Sysctl::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Sysctl>(&["kernel.ostype"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
