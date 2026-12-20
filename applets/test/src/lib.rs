//! `test`: Evaluate a conditional expression and exit 0 (true), 1 (false) or 2 (error); print nothing. File tests (`-e -f -d -r -w -x -s -L -h -p -S -b -c -u -g -k -O -G -t -nt -ot -ef`) go through `ctx.fs()` metadata (and `ctx.sys()` for `-t FD`), so they are authorized and work in the sandbox. The `[` form (needs `]` as the last argument) needs a second applet name in the dispatcher, which the core does not have yet: build `test` only, and keep the `[` logic (a `bracket: bool` in the args) with unit tests, so `[` is a one-line registration later (NOTES.md). brush's `test` builtin is unaffected.
//!
//! Spec card: `docs/applets/test.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod parser;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Test;

impl AppletImpl for Test {
    type Args = args::TestArgs;

    const META: AppletMeta = AppletMeta {
        name: "test",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// test's arguments are data (spec card §2): `-eq`, `-f`, `(`, `]`, `--help` are all
    /// operands GNU parses itself, so the core removes nothing before `--gvnix`.
    const VERBATIM_ARGS: bool = true;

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

register_applet!(Test);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Test::manifest() {
            assert!(d.name.starts_with("test."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["test"]);
        let a = Test::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Test::actions(&a, &PlanCtx::default()) {
            assert!(
                Test::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["test"]);
        let a = Test::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Test::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        // No expression is false (GNU: exit 1), a non-empty word is true (exit 0),
        // and a syntax error is exit 2 (card §7).
        let out = gvnix_applet_api::testing::run::<Test>(&[], b"");
        assert_eq!(
            out.code,
            1,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = gvnix_applet_api::testing::run::<Test>(&["x"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = gvnix_applet_api::testing::run::<Test>(&["a", "b"], b"");
        assert_eq!(
            out.code,
            2,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stderr.starts_with(b"test: missing argument after"),
            "GNU's message: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
