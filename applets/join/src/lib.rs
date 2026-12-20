//! `join`: Join lines of two **sorted** files on a common field. With structured inputs, `-j name` joins on a field name (gvnix extension).
//!
//! Spec card: `docs/applets/join.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Join;

impl AppletImpl for Join {
    type Args = args::JoinArgs;

    const META: AppletMeta = AppletMeta {
        name: "join",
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
                doc: "FILE1: the first input of the join",
                variadic: false,
            },
            PortDef {
                name: "right",
                doc: "FILE2: the second input of the join",
                variadic: false,
            },
        ],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // api-0.80 (04 §2, "Value errors before a later getopt error"): the reference checks
    // every option value inside its `while ((optc = getopt_long (…)) != -1)` loop
    // (`src/join.c:1016-1136`: `invalid field number` at `:1033-1034`, `:849`, `invalid
    // field specifier`/`invalid file number in field spec` at `:868`, `:877`, `:883-884`,
    // `conflicting empty-field replacement strings` at `:1044-1045`, `multi-character
    // tab`/`incompatible tabs` at `:1097-1098`, `:1101`, `incompatible join fields`
    // at `:917-918`, `extra operand` at `:957-958`), so such a message comes before a
    // getopt error the core finds at a later argument: `join p -j x -a` must say
    // `invalid field number: ‘x’`, not `option requires an argument -- 'a'`. `args::walk`
    // splits its checks at the same place; see the two lists in NOTES.md.
    const OPTIONS_IN_ORDER: bool = true;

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

register_applet!(Join);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Join::manifest() {
            assert!(d.name.starts_with("join."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let (m, c) = args::matches_for(&["x.txt", "y.txt"]);
        let a = Join::parse(&m, &c).expect("parse");
        for act in Join::actions(&a, &PlanCtx::default()) {
            assert!(
                Join::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        // The text schema needs no input description: `join` has no fields of its own.
        let (m, c) = args::matches_for(&["x.txt", "y.txt"]);
        let a = Join::parse(&m, &c).expect("parse");
        assert!(Join::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// The metadata is the spec card's header (G0).
    #[test]
    fn the_meta_is_the_spec_card() {
        let m = &Join::META;
        assert_eq!(m.name, "join");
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
            "one equal-key group per side is all the merge ever holds (card §7.2)"
        );
        let ports: Vec<&str> = m.inputs.iter().map(|p| p.name).collect();
        assert_eq!(ports, ["left", "right"]);
        let out: Vec<&str> = m.outputs.iter().map(|p| p.name).collect();
        assert_eq!(out, ["out", "err"]);
    }

    #[test]
    fn two_missing_files_report_the_first() {
        // The reference opens FILE1, reads its first line, and only then reaches
        // FILE2 (`src/join.c:1020-1031`): the first failure ends the run, with
        // exit 1 and the name as given.
        let out = gvnix_applet_api::testing::run::<Join>(&["nope-a", "nope-b"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(out.stderr, b"join: nope-a: No such file or directory\n");
    }

    #[test]
    fn the_usage_form_matches_the_reference() {
        let out = gvnix_applet_api::testing::run::<Join>(&[], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"join: missing operand\nTry 'join --help' for more information.\n",
        );
    }
}
