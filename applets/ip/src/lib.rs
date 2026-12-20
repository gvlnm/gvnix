//! `ip`: Show network interfaces, addresses, routes and neighbours, **read-only** in the pilot
//!
//! Spec card: `docs/applets/ip.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
#[cfg(test)]
mod iproute2_cases;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod pr;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Ip;

impl AppletImpl for Ip {
    type Args = args::IpArgs;

    const META: AppletMeta = AppletMeta {
        name: "ip",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "iproute2 6.1.0",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::LINUX,
        bounded_memory: false,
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

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::IpText::new(a)))
    }
}

register_applet!(Ip);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Ip::manifest() {
            assert!(d.name.starts_with("ip."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        // `ip` alone is its usage error (exit 255); `ip link` is the smallest show
        let m = args::command().get_matches_from(["ip", "link"]);
        let a = Ip::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Ip::actions(&a, &PlanCtx::default()) {
            assert!(
                Ip::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["ip", "link"]);
        let a = Ip::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Ip::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Ip>(&["link"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // the bare command is ip's usage on stderr, exit 255, nothing on stdout
        let out = gvnix_applet_api::testing::run::<Ip>(&[], b"");
        assert_eq!(out.code, 255);
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).starts_with("Usage: ip [ OPTIONS ] OBJECT"));
    }
}
