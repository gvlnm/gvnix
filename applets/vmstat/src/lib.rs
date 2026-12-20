//! `vmstat`: Report virtual memory, processes, I/O, interrupts and CPU activity from `/proc/stat`, `/proc/vmstat`, `/proc/meminfo`, `/proc/loadavg` (and `/proc/diskstats`, `/proc/slabinfo` for `-d -p -D -m`), as procps 4.0.4. The first report is the average since boot; later ones (delay, count) are deltas. Read every `/proc` file with `RunCtx::proc_read(rel)` / `RunCtx::proc_list(rel)` (api-0.131), never `std::fs`: under `GVNIX_TEST_PROC=DIR` they read the fixture tree `DIR/<rel>`, which is how the goldens get fixed numbers. Fixture trees go in `tests/fixtures/` (see `applets/ps` and `applets/pidof`, merged, for the layout and `tests/procdiff.yaml`). The golden cases that read a fixture are `skip_gnu` (procps would read the real `/proc`): write their expected output by hand from procps's formulas in the vendored source. The comparison with procps itself is the procdiff harness (`tests/procdiff.yaml`, as `applets/pidof`), which runs gvnix and procps on the live system and compares the fields that do not move between two reads (totals, names, layout).
//!
//! Spec card: `docs/applets/vmstat.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod procfs;
mod report;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Vmstat;

impl AppletImpl for Vmstat {
    type Args = args::VmstatArgs;

    const META: AppletMeta = AppletMeta {
        name: "vmstat",
        version: "0.1.0",
        gnu_ref: "procps-ng 4.0.4 (`vmstat`)",
        upstream: "uutils/procps@7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::LINUX,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// GNU's `-s, --stats` is in scope (card §2), and `--stats` is one of the exact
    /// reserved core options (04 §8). Claiming it keeps GNU's meaning before the `--gvnix`
    /// marker; gvnix's `--stats` still works after it (`gvnix vmstat --gvnix --stats`).
    const CLAIMED_OPTIONS: &'static [&'static str] = &["stats"];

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

    /// The report's GNU text; the other modes write bytes of their own, so there is
    /// nothing to render (pidof's `-h` shape).
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        if a.display.is_some() || a.mode != args::Mode::Report {
            return None;
        }
        Some(Box::new(text::VmstatText::new(a, a.tz)))
    }

    /// procps's `usage (EXIT_FAILURE)` prints the whole help where other applets print
    /// "Try … --help" (vmstat.c:869-872; `cargo xtask gnu-run vmstat -- -Q`).
    fn usage_hint() -> Option<String> {
        args::usage_hint()
    }

    /// A delay operand without a count runs forever, as the reference does (review round
    /// 1 #5): the core then refuses the whole-input operations (`ORDER BY`, aggregates,
    /// `GROUP BY`, `DISTINCT`) at plan time, like `tail -f`.
    fn unbounded(a: &Self::Args) -> bool {
        a.infinite
    }
}

register_applet!(Vmstat);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn the_one_reserved_option_is_claimed() {
        // 04 §8: `--stats` is GNU's own (card §2); the claim is what lets it through.
        assert_eq!(Vmstat::CLAIMED_OPTIONS, ["stats"]);
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Vmstat::manifest() {
            assert!(d.name.starts_with("vmstat."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn delay_without_count_is_unbounded() {
        // Review round 1 #5: `vmstat 1` never ends, so a whole-input `--sql` is refused
        // at plan time; a count makes it bounded.
        let ctx1 = ParseCtx {
            args: vec![std::ffi::OsString::from("1")],
            ..ParseCtx::default()
        };
        let m = args::command().get_matches_from(["vmstat", "1"]);
        let a = Vmstat::parse(&m, &ctx1).expect("parse");
        assert!(Vmstat::unbounded(&a));
        let ctx2 = ParseCtx {
            args: vec![std::ffi::OsString::from("1"), std::ffi::OsString::from("2")],
            ..ParseCtx::default()
        };
        let m = args::command().get_matches_from(["vmstat", "1", "2"]);
        let a = Vmstat::parse(&m, &ctx2).expect("parse");
        assert!(!Vmstat::unbounded(&a));
        let m = args::command().get_matches_from(["vmstat"]);
        let a = Vmstat::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(!Vmstat::unbounded(&a));
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["vmstat"]);
        let a = Vmstat::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Vmstat::actions(&a, &PlanCtx::default()) {
            assert!(
                Vmstat::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["vmstat"]);
        let a = Vmstat::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Vmstat::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Vmstat>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
