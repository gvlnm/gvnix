//! `hostname`: Print the host name and its parts. The name comes from `ctx.sys()` (`uname`'s nodename, as the `uname` applet reads it); `-f`, `-d`, `-i`, `-A`, `-I` resolve it with `RunCtx::net_resolve` (api-0.118) and read the interfaces through the `ip` applet's API, so `GVNIX_TEST_RESOLVE` and `GVNIX_TEST_NETLINK` make goldens deterministic. Compatible with Ubuntu's `hostname` 3.23, which is what containers ship, not coreutils' (Debian does not build coreutils' `hostname`).
//!
//! Spec card: `docs/applets/hostname.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Hostname;

impl AppletImpl for Hostname {
    type Args = args::HostnameArgs;

    const META: AppletMeta = AppletMeta {
        name: "hostname",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "hostname 3.23 (Debian/Ubuntu `hostname` package)",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// Every usage path of the reference ends in `usage()`, whose `exit(-1)` is 255
    /// (measured: `gnu-run hostname -- -x`), as for `ss`.
    const USAGE_EXIT: u8 = 255;

    /// The tail of a usage error is the reference's whole usage text, not the
    /// "Try 'hostname --help'" line: the reference prints `hostname: <message>` and then
    /// the usage (hostname.c:64-70 `usage`), exactly as `ss` and `sed` do it.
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

register_applet!(Hostname);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Hostname::manifest() {
            assert!(d.name.starts_with("hostname."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["hostname"]);
        let a = Hostname::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Hostname::actions(&a, &PlanCtx::default()) {
            assert!(
                Hostname::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["hostname"]);
        let a = Hostname::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Hostname::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Hostname>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
