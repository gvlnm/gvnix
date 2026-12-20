//! `env`: Print the environment, or run a command in a modified environment.
//!
//! Spec card: `docs/applets/env.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
/// `pub` and `#[doc(hidden)]` for one reason: so `tests/uutils.rs` can hold upstream's unit
/// tests of the ported splitter (`split_*`, `join_followed_by_split_is_identity`) under their
/// upstream names, which is what `cargo xtask uutils-tests env` counts as ported (08 §4 step
/// 9.2). Nothing outside this crate is meant to read it.
#[doc(hidden)]
pub mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Env;

impl AppletImpl for Env {
    type Args = args::EnvArgs;

    const META: AppletMeta = AppletMeta {
        name: "env",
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

    /// GNU answers every usage error with `EXIT_CANCELED`, 125 (measured: `env --bogus`,
    /// `env -0 -i /bin/true`, `env -C /tmp`).
    const USAGE_EXIT: u8 = 125;

    /// And every other failure of its own: `env.c:762` calls
    /// `initialize_exit_failure (EXIT_CANCELED)`, so a failed write (`env > /dev/full`) or
    /// a returned error leaves 125 too — api-0.62's `FAILURE_EXIT` (the golden case
    /// `env-full`).
    const FAILURE_EXIT: u8 = 125;

    /// The `use -[v]S to pass options in shebang lines` line, which `env.c` puts between a
    /// glibc option error and the `Try` line when the option character was white space.
    fn usage_note(args: &[OsString], ctx: &ParseCtx) -> Option<String> {
        crate::args::usage_note(args, ctx)
    }
}

/// The applet a `COMMAND` names, if it names one (spec card §2, §5).
///
/// `env` runs a gvnix applet in the stage (`RunCtx::run_applet`, so its actions are
/// authorized and its rows stay rows) and everything else as an external process
/// (`RunCtx::spawn_external`). A name with a directory in it is a file, never an applet.
pub(crate) fn applet_named(name: &OsStr) -> Option<&'static str> {
    if Path::new(name).components().count() > 1 {
        return None;
    }
    // `to_str`, not a lossy conversion: an applet's name is ASCII, so a name that is not
    // UTF-8 is no applet's name and goes to the external path unchanged (04 §7).
    let n = name.to_str()?;
    gvnix_applet_api::find(n).map(|a| a.meta().name)
}

register_applet!(Env);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Env::manifest() {
            assert!(d.name.starts_with("env."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["env"]);
        let a = Env::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Env::actions(&a, &PlanCtx::default()) {
            assert!(
                Env::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["env"]);
        let a = Env::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Env::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Env>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
