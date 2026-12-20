//! `sed`: Stream editor. Its `:label`/`b`/`t` branching inspired the routing design; `w file` maps to ports.
//!
//! Spec card: `docs/applets/sed.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod compile;
mod exec;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Sed;

impl AppletImpl for Sed {
    type Args = args::SedArgs;

    const META: AppletMeta = AppletMeta {
        name: "sed",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU sed 4.9",
        upstream: "uutils/sed@3b464d115afddedf2271ff7b3d9564aa2103d752",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// GNU sed answers a usage error with its usage text (`usage (EXIT_BAD_USAGE)`), not
    /// with a "Try 'sed --help'" line.
    /// `-i[SUFFIX]`: GNU's `i::`, the suffix is the rest of the cluster.
    const INLINE_SHORT_VALUES: &'static [char] = &['i'];

    fn usage_hint() -> Option<String> {
        Some(args::USAGE.to_string())
    }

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

register_applet!(Sed);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Sed::manifest() {
            assert!(d.name.starts_with("sed."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["sed", "p"]);
        let a = Sed::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Sed::actions(&a, &PlanCtx::default()) {
            assert!(
                Sed::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["sed", "p"]);
        let a = Sed::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Sed::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Sed>(&["p"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
