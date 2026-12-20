//! `sort`: Sort lines or rows. Memory is bounded by spilling to disk (external merge sort).
//!
//! Spec card: `docs/applets/sort.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod cmp;
mod debug;
mod encode;
mod engine;
mod gnum;
mod keys;
mod md5;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod rows;
mod run;
mod schema;
mod sqlstore;
mod store;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Sort;

impl AppletImpl for Sort {
    type Args = args::SortArgs;

    const META: AppletMeta = AppletMeta {
        name: "sort",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// GNU sort exits 2 (`SORT_FAILURE`) on usage errors.
    const USAGE_EXIT: u8 = 2;

    /// api-0.80: GNU `sort` checks option values inside its `getopt_long` loop
    /// (`src/sort.c`: the `-k`, `-t`, `-S`, `-o`, `--sort`, `--check`, `--batch-size`,
    /// `--parallel`, `--random-source` cases, `sort.c:4414`…`4662`), so a bad value is
    /// reported before a later getopt error. `parse()` answers with `ctx.options_cut`
    /// (04 §2); the checks GNU makes after its loop (`sort.c:4663`…`4810`) are skipped
    /// there (NOTES.md lists both sides).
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

register_applet!(Sort);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Sort::manifest() {
            assert!(d.name.starts_with("sort."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["sort"]);
        let a = Sort::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Sort::actions(&a, &PlanCtx::default()) {
            assert!(
                Sort::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["sort"]);
        let a = Sort::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Sort::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Sort>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Every store gives the same output: the in-memory sort and the spill store forced to
    /// spill tiny buffers (`GVNIX_TEST_SORT_SPILL=1`, several runs, multi-pass merges).
    #[test]
    fn spill_store_matches_in_memory_store() {
        let mut input = Vec::new();
        let words = [
            "b", "a", "B", "10", "9", "-1", "x 2", "x 1", "", " c", "1K", "jan",
        ];
        for i in 0..3000usize {
            input.extend_from_slice(words[i * 7 % words.len()].as_bytes());
            input.push(b' ');
            input.extend_from_slice(words[i * 5 % words.len()].as_bytes());
            input.extend_from_slice(format!(" {}\n", i % 37).as_bytes());
        }
        for args in [
            vec![],
            vec!["-r"],
            vec!["-n", "-k3"],
            vec!["-u", "-k1,1"],
            vec!["-s", "-k2,2"],
            vec!["-f", "-u"],
            vec!["-h", "-k2,2", "--batch-size=2"],
            vec!["-V", "-k1"],
        ] {
            let env = [("LC_ALL", "C.UTF-8")];
            let mem = gvnix_applet_api::testing::run_env::<Sort>(&args, &input, &env);
            let spill = gvnix_applet_api::testing::run_env::<Sort>(
                &args,
                &input,
                &[("LC_ALL", "C.UTF-8"), ("GVNIX_TEST_SORT_SPILL", "1")],
            );
            assert_eq!(
                mem.code,
                0,
                "{args:?}: {}",
                String::from_utf8_lossy(&mem.stderr)
            );
            assert_eq!(mem.stdout, spill.stdout, "{args:?}");
            assert_eq!(mem.code, spill.code);
            assert!(!mem.stdout.is_empty());
        }
    }
}
