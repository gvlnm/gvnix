//! `logname`: Print the user's login name, as glibc's `getlogin`: the audit login uid from `RunCtx::login_uid()` (api-0.122, `/proc/self/loginuid`), and its name from `RunCtx::passwd_by_uid`. Test hooks `GVNIX_TEST_LOGINUID=UID|unset` and `GVNIX_TEST_PASSWD`. `applets/whoami` (merged) is the template.
//!
//! Spec card: `docs/applets/logname.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Logname;

impl AppletImpl for Logname {
    type Args = args::LognameArgs;

    const META: AppletMeta = AppletMeta {
        name: "logname",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::UNIX,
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

register_applet!(Logname);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Logname::manifest() {
            assert!(d.name.starts_with("logname."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["logname"]);
        let a = Logname::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Logname::actions(&a, &PlanCtx::default()) {
            assert!(
                Logname::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["logname"]);
        let a = Logname::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Logname::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Logname>(&[], b"");
        // The real system: the login uid's name (exit 0), or GNU's complaint when there
        // is no login name to print (exit 1) — either is the real answer here; the exact
        // bytes are pinned by the hook-driven tests in `run.rs` and the golden cases.
        assert!(
            out.code == 0
                || (out.code == 1
                    && out.stderr == b"logname: no login name\n"
                    && out.stdout.is_empty()),
            "code {} stderr: {}",
            out.code,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
