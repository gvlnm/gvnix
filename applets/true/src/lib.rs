//! `true`: Do nothing and exit 0 (success). Used in shell conditions and pipelines; it must
//! start fast.
//!
//! Spec card: `docs/applets/true.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct True;

impl AppletImpl for True {
    type Args = args::TrueArgs;

    const META: AppletMeta = AppletMeta {
        name: "true",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// `true`'s arguments are data (spec card §3): the core removes nothing before `--gvnix`,
    /// so `true --bogus`, `true -x` and `true --sql x` all print nothing and exit 0, exactly
    /// as GNU ignores every one of them.
    const VERBATIM_ARGS: bool = true;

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

register_applet!(True);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in True::manifest() {
            assert!(d.name.starts_with("true."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for a in [&[][..], &["--help"][..], &["a", "--bogus", "-x"][..]] {
            let m = args::matches_for(a);
            let x = True::parse(&m, &args::ctx_for(a)).expect("parse");
            for act in True::actions(&x, &PlanCtx::default()) {
                assert!(
                    True::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::matches_for(&[]);
        let a = True::parse(&m, &args::ctx_for(&[])).expect("parse");
        let d = True::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.schema.present_names(), vec!["line".to_string()]);
    }

    /// Spec card §3: the arguments are data. The core removes none of them before the
    /// `--gvnix` marker, and neither may our own `command()`.
    #[test]
    fn reserved_looking_arguments_are_kept_as_data() {
        // 04 §8 / spec card §3 — a compile-time requirement, so it cannot regress:
        // the next line only type-checks while `VERBATIM_ARGS` is true.
        const _: [(); true as usize] = [(); True::VERBATIM_ARGS as usize];
        for arg in [
            "--sql",
            "--select",
            "--emit",
            "--out_x=y",
            "--port",
            "--snapshot",
            "--",
            "-",
        ] {
            let m = args::matches_for(&[arg]);
            let a = True::parse(&m, &args::ctx_for(&[arg])).expect("parse");
            assert_eq!(a.display, None, "{arg} is data, not a request");
            assert_eq!(run_in_process(&[arg]).code, 0, "{arg}");
        }
        // and with a real request beside it, nothing is printed at all (spec card §7.2)
        let m = args::matches_for(&["--emit", "--help"]);
        let a = True::parse(&m, &args::ctx_for(&["--emit", "--help"])).expect("parse");
        assert_eq!(a.display, None);
        assert_eq!(
            run_in_process(&["--emit", "--help"]).stdout,
            Vec::<u8>::new()
        );
    }

    fn run_in_process(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<True>(args, b"")
    }

    #[test]
    fn runs_in_process() {
        let out = run_in_process(&[]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, Vec::<u8>::new(), "true prints nothing");
    }
}
