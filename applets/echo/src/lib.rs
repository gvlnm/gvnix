//! `echo`: Display a line of text.
//!
//! Spec card: `docs/applets/echo.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Echo;

impl AppletImpl for Echo {
    type Args = args::EchoArgs;

    const META: AppletMeta = AppletMeta {
        name: "echo",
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

    /// echo's arguments are data (spec card §6.1): the core removes nothing before `--gvnix`,
    /// so `echo --sql x` prints `--sql x`.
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

register_applet!(Echo);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Echo::manifest() {
            assert!(d.name.starts_with("echo."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::matches_for(&[]);
        let a = Echo::parse(&m, &args::ctx_for(&[])).expect("parse");
        for act in Echo::actions(&a, &PlanCtx::default()) {
            assert!(
                Echo::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::matches_for(&[]);
        let a = Echo::parse(&m, &args::ctx_for(&[])).expect("parse");
        assert!(Echo::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// Spec card §6.1: the arguments are data. The core removes none of them before the
    /// `--gvnix` marker, and neither may our own `command()`.
    #[test]
    fn reserved_looking_arguments_are_kept_as_data() {
        // 04 §8 / spec card §6.1 — a compile-time requirement, so it cannot regress:
        // the next line only type-checks while `VERBATIM_ARGS` is true.
        const _: [(); true as usize] = [(); Echo::VERBATIM_ARGS as usize];
        let m = args::matches_for(&[
            "-n",
            "--sql",
            "--select",
            "--emit",
            "--out_x=y",
            "--port",
            "--",
        ]);
        let a = Echo::parse(
            &m,
            &args::ctx_for(&[
                "-n",
                "--sql",
                "--select",
                "--emit",
                "--out_x=y",
                "--port",
                "--",
            ]),
        )
        .expect("parse");
        assert_eq!(
            a.plain.strings,
            ["--sql", "--select", "--emit", "--out_x=y", "--port", "--"]
                .map(std::ffi::OsString::from),
            "`-n` is the only option here; the reserved-looking words are data"
        );
        assert!(!a.plain.opts.trailing_newline);
        // with a non-option first argument, even `-n` is data (GNU's rule, spec card §7.1)
        let b = Echo::parse(
            &args::matches_for(&["x", "-n", "--emit"]),
            &args::ctx_for(&["x", "-n", "--emit"]),
        )
        .expect("parse");
        assert_eq!(
            b.plain.strings,
            ["x", "-n", "--emit"].map(std::ffi::OsString::from)
        );
        assert!(b.plain.opts.trailing_newline);
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Echo>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
