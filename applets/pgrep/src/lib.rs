//! `pgrep`: list the processes whose name (or command line, `-f`) matches an extended
//! regular expression, in the order of their pids.
//!
//! Spec card: `docs/applets/pgrep.md`. Contract: `docs/04-linkage-contract.md`.
//!
//! The matcher lives in [`matcher`] and is public to this crate only: `pkill` builds the
//! same [`matcher::Query`] and signals what it matches (docs/applets/pkill.md §1), as
//! upstream shares one `process_matcher.rs` between them.

mod actions;
mod args;
pub mod matcher;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Pgrep;

impl AppletImpl for Pgrep {
    type Args = args::PgrepArgs;

    const META: AppletMeta = AppletMeta {
        name: "pgrep",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "procps-ng 4.0.4",
        upstream: "uutils/procps@7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet(1 | 2 | 4),
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // procps's `EXIT_USAGE` (2), not `EXIT_FAILURE`: every bad option, bad value or bad
    // pattern leaves pgrep with 2 (pgrep.c:1109, 1111, and `xerrx (EXIT_USAGE, …)`).
    const USAGE_EXIT: u8 = 2;
    // procps's `EXIT_FATAL` (3): what `xerrx (EXIT_FATAL, …)` exits with — here, the
    // process table being unreadable (spec card §6).
    const FAILURE_EXIT: u8 = 3;
    // procps checks the values of its options inside its option loop (`conv_uid`,
    // `conv_num`, `split_list`), so an error there comes before a later getopt error.
    const OPTIONS_IN_ORDER: bool = true;

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
    }

    /// pgrep's `usage ('?')`: after a usage error its whole usage text follows, and a usage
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

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::PgText::new(
            text_kind(a),
            a.delimiter.as_deref().unwrap_or("\n").as_bytes(),
        )))
    }
}

/// Which text a run prints (spec card §2: `-c`, `-l`, `-a`; the default is the pids).
///
/// `-a` wins over `-l` however they are ordered: procps keeps the two flags apart
/// (`opt_long`, `opt_longlong`) but chooses the printed string in one place only —
/// `select_procs`' `if (opt_longlong) cmdoutput = CMDLINE else cmdoutput = CMD` — so
/// `-l -a` and `-a -l` both print the command line (review 0.1.1, finding 2).
fn text_kind(a: &args::PgrepArgs) -> text::Kind {
    if a.count {
        text::Kind::Count
    } else if a.list_full {
        text::Kind::Full
    } else if a.list_name {
        text::Kind::Name
    } else {
        text::Kind::Pids
    }
}

register_applet!(Pgrep);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Pgrep::manifest() {
            assert!(d.name.starts_with("pgrep."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn the_actions_of_a_run_are_in_the_manifest() {
        let a = args::parse_words(&["-c", "sleep"]);
        for act in Pgrep::actions(&a, &PlanCtx::default()) {
            assert!(
                Pgrep::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_for_a_run() {
        let a = args::parse_words(&["sleep"]);
        assert!(Pgrep::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
        let a = args::parse_words(&["--help"]);
        assert!(Pgrep::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn the_usage_exit_and_usage_text_are_procps() {
        assert_eq!(Pgrep::USAGE_EXIT, 2);
        assert_eq!(Pgrep::FAILURE_EXIT, 3);
        let e = args::usage_error(&[]);
        assert!(
            args::usage_message(&e).starts_with("no matching criteria specified"),
            "{}",
            args::usage_message(&e)
        );
        assert!(Pgrep::usage_hint().unwrap().starts_with("\nUsage:\n pgrep"));
    }
}
