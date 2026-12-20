//! `from`: read records in a structured format: `from jsonl app.jsonl --sql "WHERE …"`,
//! `tail -f app.jsonl | from jsonl --out_Err="level = 'ERROR'" --port Err=errors.jsonl`.
//!
//! M4 (minimal, owner 2026-11-14): the applet copies its input; it declares
//! `output_format`, and the core decodes, infers the fields, runs the query and the routes,
//! and writes `--emit`'s format (by default the input's).
//!
//! Spec card: `docs/applets/from.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct From;

impl AppletImpl for From {
    type Args = args::FromArgs;

    const META: AppletMeta = AppletMeta {
        name: "from",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "n/a (gvnix-native)",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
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

    /// The core decodes `from`'s output with FORMAT (04 §8).
    fn output_format(a: &Self::Args) -> Option<&'static str> {
        Some(a.format)
    }
}

register_applet!(From);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in From::manifest() {
            assert!(d.name.starts_with("from."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["from", "jsonl", "f"]);
        let a = From::parse(&m, &ParseCtx::default()).expect("parse");
        for act in From::actions(&a, &PlanCtx::default()) {
            assert!(
                From::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["from", "csv"]);
        let a = From::parse(&m, &ParseCtx::default()).expect("parse");
        assert_eq!(From::output_format(&a), Some("csv"));
        assert!(From::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        // in process the applet copies its input; the decoding is the core's (runner tests)
        let out = gvnix_applet_api::testing::run::<From>(&["jsonl"], b"{\"a\":1}\n");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"{\"a\":1}\n");
        let out = gvnix_applet_api::testing::run::<From>(&[], b"");
        assert_eq!(out.code, 1);
    }
}
