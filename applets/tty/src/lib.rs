//! `tty`: Print the file name of the terminal on standard input. The name comes from `RunCtx::stdin_tty_name(stdin_tty)` (api-0.122): pass `ParseCtx::stdin_tty` (carry it from `parse()` into the args), so a stage that reads a pipe or a `<` file is not on a terminal even when the process's stdin is one. Test hook `GVNIX_TEST_TTY=NAME` (empty: not a terminal). `applets/whoami` (merged) is the template.
//!
//! Spec card: `docs/applets/tty.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Tty;

impl AppletImpl for Tty {
    type Args = args::TtyArgs;

    const META: AppletMeta = AppletMeta {
        name: "tty",
        version: "0.1.1",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// GNU's `tty.c` refuses with `usage (TTY_FAILURE)` — status **2**, not the usual
    /// 1 (spec card §7 pitfall 4, measured in the reference image): the extra-operand
    /// refusal from `parse()` and the core's glibc-model option errors both take it.
    const USAGE_EXIT: u8 = 2;

    /// GNU's `tty.c` exits **3** on a failed write (measured, `tty > /dev/full` in the
    /// reference image: `tty: write error: No space left on device`, status 3 — the same
    /// 3 upstream's `test_write_error`/`test_stdout_fail` expect). The core reports a
    /// write error GNU-style and takes this code; a broken pipe stays the core's 141
    /// (SIGPIPE), which is what GNU dies of there too.
    const FAILURE_EXIT: u8 = 3;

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

register_applet!(Tty);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Tty::manifest() {
            assert!(d.name.starts_with("tty."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["tty"]);
        let a = Tty::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Tty::actions(&a, &PlanCtx::default()) {
            assert!(
                Tty::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["tty"]);
        let a = Tty::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Tty::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        // The test harness pipes stdin, so the stage reads no terminal: GNU's
        // `not a tty` on stdout and status 1 (spec card §7 pitfall 2).
        let out = gvnix_applet_api::testing::run::<Tty>(&[], b"");
        assert_eq!(
            out.code,
            1,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"not a tty\n");
        assert!(out.stderr.is_empty());
    }
}
