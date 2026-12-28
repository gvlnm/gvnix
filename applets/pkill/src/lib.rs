//! `pkill`: send a signal (default `TERM`) to the processes `pgrep` would list.
//!
//! The matcher is `pgrep`'s: this crate depends on `applets/pgrep` and calls
//! [`applet_pgrep::matcher`], exactly as upstream shares `uu_pgrep`'s `process_matcher`
//! between `pgrep`, `pkill` and `pidwait`. What `pkill` adds is the signal options and the
//! sending — and the sending is where the safety lives: a target is opened with
//! `ctx.open_process` (which pins the pid), the matcher runs *again* on the pinned process,
//! and only then goes `ctx.signal` through the pin, so a pid that was reused by a process
//! which does not match is never signalled (`cargo xtask proc-race` is the proof).
//!
//! Spec card: `docs/applets/pkill.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
/// procps' `signal_name_to_number` and `signal_number_to_name`, which the core's table is not.
pub mod signal;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Pkill;

impl AppletImpl for Pkill {
    type Args = args::PkillArgs;

    const META: AppletMeta = AppletMeta {
        name: "pkill",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "procps-ng 4.0.4",
        upstream: "uutils/procps@7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet(1 | 2 | 4),
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // procps's `EXIT_USAGE` (2): every bad option, bad value or bad pattern leaves pkill
    // with 2; `usage ('?')` prints the whole usage text and exits with it too (pgrep.c:207).
    const USAGE_EXIT: u8 = 2;
    // procps's `EXIT_FATAL` (3): what `xerrx (EXIT_FATAL, …)` exits with — here, the process
    // table being unreadable, or the platform not answering (spec card §6).
    const FAILURE_EXIT: u8 = 3;
    // procps checks option values inside its option loop, so an error there comes before a
    // later getopt error; `-v` also checks `-n`/`-o`, which the core's cluster check does.
    const OPTIONS_IN_ORDER: bool = true;

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
    }

    /// procps's `usage ('?')`: after a usage error its whole usage text follows, and a usage
    /// error with no message is that text alone (pgrep.c:148-208).
    fn usage_hint() -> Option<String> {
        args::usage_hint()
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

    /// The text of a run: `-e` one line per signal sent, `-c` the count of matched targets,
    /// both or neither (procps' `main`, pgrep.c:1141-1163, and spec card §2).
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::PkText::new(text::Kind {
            echo: a.echo,
            count: a.count,
        })))
    }
}

register_applet!(Pkill);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Pkill::manifest() {
            assert!(d.name.starts_with("pkill."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        // §5: one row whatever the criteria are, so one sample line is enough here; G8
        // checks every flag against the manifest over the whole golden matrix.
        let a = args::parse_words(&["-9", "-e", "sh"]);
        for act in Pkill::actions(&a, &PlanCtx::default()) {
            assert!(
                Pkill::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse_words(&["sh"]);
        assert!(Pkill::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// The exit codes of the spec card §7.1: usage 2, a fatal error (here: no process
    /// table) 3.
    #[test]
    fn the_usage_and_fatal_exits_are_procps() {
        assert_eq!(Pkill::USAGE_EXIT, 2);
        assert_eq!(Pkill::FAILURE_EXIT, 3);
        let e = args::usage_error(&[]);
        assert_eq!(
            args::usage_message(&e),
            "no matching criteria specified\nTry `pkill --help' for more information."
        );
        assert!(Pkill::usage_hint().unwrap().starts_with("\nUsage:\n pkill"));
    }

    #[test]
    fn usage_names_pkill_and_pgrep() {
        assert!(args::USAGE_TEXT.contains("pkill [options] <pattern>"));
        assert!(args::USAGE_TEXT.contains("pgrep(1)"));
    }

    /// Spec card §6, §7.1: a process table that cannot be read is the fatal error, exit 3,
    /// and never an empty result, which would read as "nothing matched" (exit 1). Every run
    /// of this applet in the tests aims at `GVNIX_TEST_PROC`; here it aims at a tree that is
    /// not there, which is also the guard that no test of a program that sends signals ever
    /// aims at the machine's own process table.
    // Not gated on the platform: the point is a tree the stage cannot read, which the test
    // hook answers the same way wherever `GVNIX_TEST_PROC` is honoured, and 04 §6 keeps
    // `target_os` out of this file.
    #[test]
    fn an_unreadable_process_table_is_a_fatal_error() {
        let out = gvnix_applet_api::testing::run_env::<Pkill>(
            &["nosuchprocess"],
            b"" as &[u8],
            &[("GVNIX_TEST_PROC", "nosuchtree")],
        );
        assert_eq!(out.code, Pkill::FAILURE_EXIT);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.starts_with("pkill: ") && err.lines().count() == 1,
            "the core's one fatal line: {err}"
        );
        assert_eq!(out.stdout, b"", "a run that read no process emits no row");
    }
}
