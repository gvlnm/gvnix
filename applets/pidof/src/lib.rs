//! `pidof`: print the ids of the running processes that a `PROGRAM` names.
//!
//! The reference is what Ubuntu 24.04 ships as `/usr/bin/pidof`: sysvinit-utils 3.08's
//! `killall5` running under that name (`/usr/bin/pidof -> ../sbin/killall5`), whose `main`
//! branches on `argv[0]` (killall5.c:1149-1157). Not procps' `pidof`, which Ubuntu does not
//! install and which matches differently (docs/applets/pidof.md §1). Every rule here comes
//! from `src/killall5.c` of sysvinit 3.08 or from measuring that binary in the reference
//! container; [`matcher`] carries the line-by-line correspondence.
//!
//! Spec card: `docs/applets/pidof.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod matcher;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;

use gvnix_applet_api::prelude::*;

pub struct Pidof;

impl AppletImpl for Pidof {
    type Args = args::PidofArgs;

    const META: AppletMeta = AppletMeta {
        name: "pidof",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "sysvinit-utils 3.08",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::None,
        // The card's "Linux and Android in the pilot"; `PlatformSet` has no Android bit, and
        // this is how `ps` and `pgrep` spell the same row of their cards.
        platforms: PlatformSet(1 | 2 | 4),
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // killall5.c:958, `exit (1)` for an invalid option, and 1085, `exit (first ? 1 : 0)` for
    // a run that matched nothing: pidof has one failure code, and usage is part of it
    // (docs/applets/pidof.md §7.1).
    const USAGE_EXIT: u8 = 1;
    // The same 1: `pidof` never distinguishes its own failures (a process table it cannot
    // read, spec card §6) from a run that found nothing.
    const FAILURE_EXIT: u8 = 1;
    // glibc's `getopt` decides each option as it reads it, and pidof acts on some of them
    // from inside that loop: `-h` prints and exits there (killall5.c:963-966), and an
    // illegal `-o` value is reported while the next argument is still unread
    // (killall5.c:977-989). So an error at `-h` or `-o` comes before a later bad option.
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

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        if a.display.is_some() {
            // `-h` writes bytes of its own; there are no rows to render.
            return None;
        }
        Some(Box::new(text::PdText::new(a.separator, a.quiet)))
    }
}

register_applet!(Pidof);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Pidof::manifest() {
            assert!(d.name.starts_with("pidof."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn the_actions_of_a_run_are_in_the_manifest() {
        for w in [&["sleep"][..], &["-s", "/usr/bin/sleep"], &["-h"]] {
            for act in Pidof::actions(&args::parse_words(w), &PlanCtx::default()) {
                assert!(
                    Pidof::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_for_a_run() {
        for w in [&["sleep"][..], &["-h"][..], &["-q", "-x", "sh"][..]] {
            let a = args::parse_words(w);
            assert!(
                Pidof::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok(),
                "{w:?}"
            );
        }
    }

    #[test]
    fn pidof_has_one_failure_code() {
        assert_eq!(Pidof::USAGE_EXIT, 1);
        assert_eq!(Pidof::FAILURE_EXIT, 1);
    }

    #[test]
    fn the_help_option_is_the_only_way_to_get_the_usage_text() {
        // sysvinit has no `--help`; gvnix answers one anyway, and the gate (G11) reads it.
        let a = args::parse_words(&["--help"]);
        assert_eq!(a.display, Some(args::Display::Help));
        assert!(args::USAGE.contains("pidof usage: [options] <program-name>"));
    }
}
