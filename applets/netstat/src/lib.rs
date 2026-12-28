//! `netstat`: The name people type on macOS, Windows and the BSDs, and on Linux hosts of habit: a thin
//!
//! Spec card: `docs/applets/netstat.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod hostnames;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod services;
mod tables;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Netstat;

impl AppletImpl for Netstat {
    type Args = args::NetstatArgs;

    /// netstat's `usage(E_OPTERR)` is `exit(3)` (measured: a bad option and `-r -i` both
    /// leave 3).
    const USAGE_EXIT: u8 = 3;

    /// `usage()`'s own text on stdout, then `print_aflist`'s lines, which net-tools writes
    /// to stderr; the core prints both as the tail of an option error.
    fn usage_hint() -> Option<String> {
        let mut s = String::from_utf8_lossy(args::USAGE).into_owned();
        s.push_str(&String::from_utf8_lossy(args::AF_LIST));
        Some(s)
    }

    const META: AppletMeta = AppletMeta {
        name: "netstat",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "net-tools 2.10",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet(1 | 2 | 4),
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
        Some(Box::new(text::NetstatText::new(a)))
    }
}

register_applet!(Netstat);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Netstat::manifest() {
            assert!(d.name.starts_with("netstat."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["netstat"]);
        let a = Netstat::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Netstat::actions(&a, &PlanCtx::default()) {
            assert!(
                Netstat::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["netstat"]);
        let a = Netstat::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Netstat::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Netstat>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn route_and_interface_tables_run_in_process() {
        // The whole `-r`/`-i` path: parse, RunCtx::routes()/links(), the net-tools layout.
        let r = gvnix_applet_api::testing::run::<Netstat>(&["-r", "-n"], b"");
        assert_eq!(r.code, 0, "stderr: {}", String::from_utf8_lossy(&r.stderr));
        let out = String::from_utf8_lossy(&r.stdout).into_owned();
        assert!(out.starts_with("Kernel IP routing table\n"), "{out:?}");
        let i = gvnix_applet_api::testing::run::<Netstat>(&["-i"], b"");
        assert_eq!(i.code, 0, "stderr: {}", String::from_utf8_lossy(&i.stderr));
        let out = String::from_utf8_lossy(&i.stdout).into_owned();
        assert!(
            out.starts_with("Kernel Interface table\nIface             MTU"),
            "{out:?}"
        );
    }
}
