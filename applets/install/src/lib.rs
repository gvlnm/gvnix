//! `install`: Copy files and set their mode (default 0755), owner and group; create directories (`-d`, `-D`). Built from the core's copy, mode and owner APIs as `cp`, `chmod`, `chown` and `mkdir` use them (all merged: their `src/` are the templates). `-s` runs the strip program through `ctx.spawn_external` (its `Exec` action), as `env` and `find -exec` do.
//!
//! Spec card: `docs/applets/install.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Install;

impl AppletImpl for Install {
    type Args = args::InstallArgs;

    const META: AppletMeta = AppletMeta {
        name: "install",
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

    fn text_formatter(_: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::InstallText::new()))
    }
}

register_applet!(Install);

/// One in-process run at a time (the shape `applets/cp/src/lib.rs` uses): a run asks the
/// kernel for the process umask by setting it and reading the old value back
/// (`crates/gvnix-sys/src/unix.rs`), and the mask belongs to the *process* — while one run
/// asks, every other thread creates its files under `0o022`. The mode assertions in
/// `run.rs` take their reference point from runs of their own, which holds only while no
/// other run is in flight. A real process runs one applet at a time, as GNU does.
#[cfg(test)]
pub(crate) static TEST_RUNS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Install::manifest() {
            assert!(d.name.starts_with("install."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["install", "a", "b"]);
        let a = Install::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Install::actions(&a, &PlanCtx::default()) {
            assert!(
                Install::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["install", "a", "b"]);
        let a = Install::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Install::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let _one_run_at_a_time = TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
        // `install -d d1` is the smallest effect that succeeds (spec card §7 pitfall 2).
        // The operand is absolute and under a directory of its own: a relative operand
        // would land in the test process's working directory (the package root), which
        // the gate's TMPDIR note asks the applet to keep clean.
        let d = std::env::temp_dir().join("gvnix-install-unit-runs-in-process");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        let target = d.join("d1");
        let out = gvnix_applet_api::testing::run::<Install>(
            &["-d", target.to_str().expect("utf-8 path")],
            b"",
        );
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(target.is_dir());
        let _ = std::fs::remove_dir_all(&d);
    }
}
