//! `comm`: Compare two sorted files line by line.
//!
//! Spec card: `docs/applets/comm.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
/// GNU's text for the rows: the column indentation and the `--total` summary.
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Comm;

impl AppletImpl for Comm {
    type Args = args::CommArgs;

    const META: AppletMeta = AppletMeta {
        name: "comm",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[
            PortDef {
                name: "left",
                doc: "FILE1: the first sorted input (`-` is the stage input)",
                variadic: false,
            },
            PortDef {
                name: "right",
                doc: "FILE2: the second sorted input (`-` is the stage input)",
                variadic: false,
            },
        ],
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

    /// The rows of `coreutils.comm@1` are a line and the column it belongs to; GNU's text
    /// for that is the line indented by one separator per earlier column that is still
    /// printed (spec card §7.1), and the `--total` side row's text is the summary line
    /// (§7.2). The row path and the text fast path in `run` both call these writers, which
    /// is what keeps their bytes identical (04 §9.1).
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::CommText::new(a)))
    }
}

register_applet!(Comm);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Comm::manifest() {
            assert!(d.name.starts_with("comm."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["comm", "x", "y"]);
        let a = Comm::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Comm::actions(&a, &PlanCtx::default()) {
            assert!(
                Comm::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["comm", "x", "y"]);
        let a = Comm::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Comm::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// The metadata is the spec card's header (G0).
    #[test]
    fn the_meta_is_the_spec_card() {
        let m = &Comm::META;
        assert_eq!(m.name, "comm");
        assert_eq!(
            m.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml (the card's header is the initial one)",
        );
        assert_eq!(m.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            m.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(m.kind, AppletKind::Transform);
        assert_eq!(m.input, InputKind::Either);
        assert!(m.platforms.contains(PlatformSet::ALL));
        assert!(
            m.bounded_memory,
            "the merge keeps two lines, not the inputs"
        );
        let ports: Vec<&str> = m.inputs.iter().map(|p| p.name).collect();
        assert_eq!(ports, ["left", "right"]);
        let out: Vec<&str> = m.outputs.iter().map(|p| p.name).collect();
        assert_eq!(out, ["out", "err"]);
    }

    /// Two operands that are not there: the run reports the first and stops, as the reference
    /// does, with exit 1.
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Comm>(&["nope-a", "nope-b"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"comm: nope-a: No such file or directory\n",
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A usage error is the core's, with the reference's exit code (1, from its
    /// `usage (EXIT_FAILURE)`), not `USAGE_EXIT = 2`.
    #[test]
    fn usage_errors_keep_the_reference_exit_code() {
        assert_eq!(<Comm as AppletImpl>::USAGE_EXIT, 1);
        let out = gvnix_applet_api::testing::run::<Comm>(&["x"], b"");
        assert_eq!(out.code, 1);
        assert!(
            out.stderr
                .starts_with("comm: missing operand after ‘x’".as_bytes()),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
