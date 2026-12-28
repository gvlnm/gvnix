//! `ss`: List sockets: TCP, UDP and unix (raw with `-w` once the core reads them, §3), with
//!
//! Spec card: `docs/applets/ss.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod filter;
mod hostnames;
#[cfg(test)]
mod iproute2_cases;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod services;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Ss;

impl AppletImpl for Ss {
    type Args = args::SsArgs;

    const META: AppletMeta = AppletMeta {
        name: "ss",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "iproute2 6.1.0",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet(1 | 2 | 4),
        bounded_memory: false,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// ss's `usage()` is called as `usage (EXIT_FAILURE)` only after `exit(-1)`…: the
    /// option loop ends in `exit(-1)` for an unknown option (measured: 255).
    const USAGE_EXIT: u8 = 255;

    /// `--in` is one of the exact reserved core options (the input format, 04 §8), and
    /// GNU's ss resolves the abbreviation `--in` against its own table (`info`,
    /// `inet-sockopt`: ambiguous, measured). Claiming the name keeps `--in` and every
    /// abbreviation of it with the applet; gvnix's `--in` still works after the `--gvnix`
    /// marker (job 335).
    const CLAIMED_OPTIONS: &'static [&'static str] = &["in"];

    /// Where GNU would print "Try 'ss --help' for more information.", ss prints its whole
    /// usage text (`usage()`'s body, ss.c:5256).
    fn usage_hint() -> Option<String> {
        Some(String::from_utf8_lossy(args::USAGE).into_owned())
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

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::SsText::new(a)))
    }
}

register_applet!(Ss);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Ss::manifest() {
            assert!(d.name.starts_with("ss."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["ss"]);
        let a = Ss::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Ss::actions(&a, &PlanCtx::default()) {
            assert!(
                Ss::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Ss>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn shows_the_table() {
        for args in [
            vec!["-t", "-l", "-n"],
            vec!["-t", "-a", "-n"],
            vec!["-x", "-a", "-n"],
            vec!["-s"],
        ] {
            let out = gvnix_applet_api::testing::run::<Ss>(&args, b"");
            eprintln!(
                "=== ss {} code={}\n{}--- stderr\n{}",
                args.join(" "),
                out.code,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}
