//! `nproc`: Print the number of processing units available.
//!
//! Spec card: `docs/applets/nproc.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Nproc;

impl AppletImpl for Nproc {
    type Args = args::NprocArgs;

    const META: AppletMeta = AppletMeta {
        name: "nproc",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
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

register_applet!(Nproc);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Nproc::manifest() {
            assert!(d.name.starts_with("nproc."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::matches_for(&[]);
        let a = Nproc::parse(&m, &args::ctx_for(&[])).expect("parse");
        for act in Nproc::actions(&a, &PlanCtx::default()) {
            assert!(
                Nproc::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        for args in [
            &[][..],
            &["--all"][..],
            &["--ignore=1"][..],
            &["--all", "--ignore=999"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let a = Nproc::parse(&args::matches_for(args), &args::ctx_for(args)).expect("parse");
            assert!(
                Nproc::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok(),
                "{args:?}"
            );
        }
    }

    /// Every in-scope argument vector, end to end in-process with the CPU counts pinned
    /// (spec card §6): the whole chain runs and prints exactly one line. The hook is what
    /// makes the expectations below exact on a host of any shape.
    #[test]
    fn runs_in_process() {
        for args in [
            &[][..],
            &["--all"][..],
            &["--ignore=0"][..],
            &["--ignore=1"][..],
            &["--ignore=999"][..],
            &["--all", "--ignore=999"][..],
            &["--al"][..],
            &["--ignore=1", "--ignore=2"][..],
        ] {
            let out = crate::testutil::call(args, &[]);
            assert_eq!(
                out.code,
                0,
                "{args:?}: stderr {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).lines().count(),
                1,
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stdout)
            );
        }
    }

    /// The row path and the text path are the same renderer (04 §9): `describe()` says the
    /// text schema with `line` present, and one run emits that one row.
    #[test]
    fn describes_the_text_schema() {
        let a = Nproc::parse(&args::matches_for(&[]), &args::ctx_for(&[])).expect("parse");
        let d = Nproc::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.output, OutputKind::Bytes);
        assert_eq!(d.schema.id.applet, "gvnix.text");
        assert_eq!(d.schema.present_names(), vec!["line"]);
    }

    /// The row path (`--emit jsonl` downstream, 04 §9) is the same single `line` row as the
    /// text path, and an authorized run plans one path-free action, so nothing about the
    /// filesystem can reach it. `--emit`/`--sql` are the core's own options, which the
    /// in-process harness does not split; a rows edge is what they drive, so that is what is
    /// run here, and the `structured` golden suite covers the options through the CLI.
    #[test]
    fn a_row_run_emits_one_line_and_plans_no_path() {
        let r = gvnix_applet_api::testing::run_rows::<Nproc>(
            &[],
            gvnix_applet_api::testing::Feed::Bytes(b""),
            &[("GVNIX_TEST_CPUS", "4 8")],
            None,
        );
        assert_eq!(r.run.code, 0, "{r:?}");
        assert_eq!(r.schemas.len(), 1, "{r:?}");
        assert_eq!(r.schemas[0].id.applet, "gvnix.text", "{r:?}");
        assert_eq!(r.rows.len(), 1, "exactly one row: {r:?}");
        assert_eq!(r.eos, Some(Status::OK), "{r:?}");
        // `line_with` on a rows edge announces the shared text schema (04 §9); which of its
        // fields the stage's output *presents* is the describe() mask above, applied by the
        // core. The row's own `line` is the count, in both modes.
        let names = r.rows[0].0.present_names();
        let i = names.iter().position(|n| *n == "line").expect("line");
        assert_eq!(
            r.rows[0].1[i].as_str(),
            Some("4"),
            "the hook's available count: {r:?}"
        );
        for args in [
            &[][..],
            &["--all"][..],
            &["--ignore=1"][..],
            &["--all", "--ignore=999"][..],
        ] {
            let a = Nproc::parse(&args::matches_for(args), &args::ctx_for(args)).expect("parse");
            for act in Nproc::actions(&a, &PlanCtx::default()) {
                assert!(act.resources.is_empty(), "{args:?}: {act:?}");
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use crate::Nproc;
    use gvnix_applet_api::testing::{RunOutput, run_env};

    /// One in-process run (the 04 §9 testing harness) with the stage environment pinned:
    /// `GVNIX_TEST_CPUS="4 8"` (spec card §6 — the counts come from the core's hook, never
    /// from the host running the test), unless `env` overrides it. Every count in the tests
    /// below is therefore exact on a host of any shape.
    pub fn call(args: &[&str], env: &[(&str, &str)]) -> RunOutput {
        let mut e: Vec<(&str, &str)> = vec![("GVNIX_TEST_CPUS", "4 8")];
        e.extend(env.iter().cloned());
        run_env::<Nproc>(args, b"", &e)
    }

    /// Its stdout, asserting a successful and silent run.
    pub fn out(args: &[&str], env: &[(&str, &str)]) -> String {
        let o = call(args, env);
        assert_eq!(o.code, 0, "{args:?} {env:?}: {o:?}");
        assert!(o.stderr.is_empty(), "{args:?} {env:?}: {o:?}");
        String::from_utf8(o.stdout).expect("a count is ascii")
    }
}
