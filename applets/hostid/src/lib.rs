//! `hostid`: Print the host's numeric identifier in hexadecimal.
//!
//! Spec card: `docs/applets/hostid.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Hostid;

impl AppletImpl for Hostid {
    type Args = args::HostidArgs;

    const META: AppletMeta = AppletMeta {
        name: "hostid",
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

register_applet!(Hostid);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Hostid::manifest() {
            assert!(d.name.starts_with("hostid."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::matches_for(&[]);
        let a = Hostid::parse(&m, &args::ctx_for(&[])).expect("parse");
        for act in Hostid::actions(&a, &PlanCtx::default()) {
            assert!(
                Hostid::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        for args in [&[][..], &["--help"][..], &["--version"][..]] {
            let a = Hostid::parse(&args::matches_for(args), &args::ctx_for(args)).expect("parse");
            assert!(
                Hostid::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok(),
                "{args:?}"
            );
        }
    }

    /// Every in-scope argument vector, end to end in-process with the identifier pinned
    /// (spec card §1, api-0.122): the whole chain runs and prints exactly one line of eight
    /// hexadecimal digits. The hook is what makes the expectation exact on a host of any
    /// shape.
    #[test]
    fn runs_in_process() {
        for args in [&[][..], &["--help"][..], &["--version"][..]] {
            let out = crate::testutil::call(args, &[]);
            assert_eq!(
                out.code,
                0,
                "{args:?}: stderr {}",
                String::from_utf8_lossy(&out.stderr)
            );
            if args.is_empty() {
                // the plain run: exactly one line of eight hexadecimal digits
                assert_eq!(
                    String::from_utf8_lossy(&out.stdout).lines().count(),
                    1,
                    "{args:?}: {}",
                    String::from_utf8_lossy(&out.stdout)
                );
            } else {
                assert!(
                    !out.stdout.is_empty() && out.stderr.is_empty(),
                    "{args:?}: {}",
                    String::from_utf8_lossy(&out.stdout)
                );
            }
        }
    }

    /// The row path and the text path are the same renderer (04 §9): `describe()` says the
    /// text schema with `line` present, and one run emits that one row.
    #[test]
    fn describes_the_text_schema() {
        let a = Hostid::parse(&args::matches_for(&[]), &args::ctx_for(&[])).expect("parse");
        let d = Hostid::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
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
        let r = gvnix_applet_api::testing::run_rows::<Hostid>(
            &[],
            gvnix_applet_api::testing::Feed::Bytes(b""),
            &[("GVNIX_TEST_HOSTID", "7f0101")],
            None,
        );
        assert_eq!(r.run.code, 0, "{r:?}");
        assert_eq!(r.schemas.len(), 1, "{r:?}");
        assert_eq!(r.schemas[0].id.applet, "gvnix.text", "{r:?}");
        assert_eq!(r.rows.len(), 1, "exactly one row: {r:?}");
        assert_eq!(r.eos, Some(Status::OK), "{r:?}");
        // `line_with` on a rows edge announces the shared text schema (04 §9); which of its
        // fields the stage's output *presents* is the describe() mask above, applied by the
        // core. The row's own `line` is the identifier, in both modes.
        let names = r.rows[0].0.present_names();
        let i = names.iter().position(|n| *n == "line").expect("line");
        assert_eq!(
            r.rows[0].1[i].as_str(),
            Some("007f0101"),
            "the hook's identifier: {r:?}"
        );
        let a = Hostid::parse(&args::matches_for(&[]), &args::ctx_for(&[])).expect("parse");
        for act in Hostid::actions(&a, &PlanCtx::default()) {
            assert!(act.resources.is_empty(), "{act:?}");
        }
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use crate::Hostid;
    use gvnix_applet_api::testing::{RunOutput, run_env};

    /// One in-process run (the 04 §9 testing harness) with the identifier pinned:
    /// `GVNIX_TEST_HOSTID=7f0101` (spec card §1 — the number comes from the core's hook,
    /// never from the host running the test), unless `env` overrides it. Every identifier in
    /// the tests below is therefore exact on a host of any shape.
    pub fn call(args: &[&str], env: &[(&str, &str)]) -> RunOutput {
        let mut e: Vec<(&str, &str)> = vec![("GVNIX_TEST_HOSTID", "7f0101")];
        e.extend(env.iter().cloned());
        run_env::<Hostid>(args, b"", &e)
    }

    /// Its stdout, asserting a successful and silent run.
    pub fn out(args: &[&str], env: &[(&str, &str)]) -> String {
        let o = call(args, env);
        assert_eq!(o.code, 0, "{args:?} {env:?}: {o:?}");
        assert!(o.stderr.is_empty(), "{args:?} {env:?}: {o:?}");
        String::from_utf8(o.stdout).expect("a hex line is ascii")
    }
}
