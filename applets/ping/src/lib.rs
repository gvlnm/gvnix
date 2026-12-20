//! `ping`: ICMP echo to one host (owner, 2026-11-20; release 0.1's M6-lite, 2026-12-02): iputils'
//!
//! Spec card: `docs/applets/ping.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Ping;

impl AppletImpl for Ping {
    type Args = args::PingArgs;

    const META: AppletMeta = AppletMeta {
        name: "ping",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "iputils 20240117",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::LINUX,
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

    /// The default output is iputils' text (§7); `--emit jsonl` and friends bypass this
    /// formatter and print the rows themselves. Clock-less: `-D`'s stamp comes from
    /// `RunCtx::wall_clock` (api-0.117), which the trait hook has no access to —
    /// `run()` reconfigures the output with the context-bound formatter before any row
    /// flows.
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::PingText::new(a)))
    }
}

register_applet!(Ping);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Ping::manifest() {
            assert!(d.name.starts_with("ping."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["ping", "db"]);
        let a = Ping::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Ping::actions(&a, &PlanCtx::default()) {
            assert!(
                Ping::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["ping", "127.0.0.1"]);
        let a = Ping::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Ping::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        // No HOST: iputils' usage error, exit 1 (ping.c:574).
        let out = gvnix_applet_api::testing::run::<Ping>(&[], b"");
        assert_eq!(
            out.code,
            1,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("usage error: Destination address required"),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
