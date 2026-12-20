//! `printf`: Format and print data.
//!
//! Spec card: `docs/applets/printf.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod big;
mod engine;
mod flt;
mod numfmt;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod quoting;
mod run;
mod schema;
mod spec;
mod upstream;
mod value;

use gvnix_applet_api::prelude::*;

pub struct Printf;

impl AppletImpl for Printf {
    type Args = args::PrintfArgs;

    const META: AppletMeta = AppletMeta {
        name: "printf",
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

    /// printf's arguments are data (spec card §6.1): the core removes nothing before
    /// `--gvnix`, so `printf '%s' --sql` prints `--sql`.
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

register_applet!(Printf);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Printf::manifest() {
            assert!(d.name.starts_with("printf."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn actions_are_in_manifest() {
        let m = args::matches_for(&["%s", "hi"]);
        let a = Printf::parse(&m, &args::ctx_for(&["%s", "hi"])).expect("parse with an operand");
        for act in actions::actions(&a, &PlanCtx::default()) {
            assert!(
                Printf::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::matches_for(&["%s"]);
        let a = Printf::parse(&m, &args::ctx_for(&["%s"])).expect("parse");
        assert!(Printf::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// Review follow-up 1, point 7: a `\c` exits 0 whatever was reported before it —
    /// GNU's `'c'` case is `exit (EXIT_SUCCESS)` (src/printf.c:220-222) — through `%b`
    /// as well, and without a `\c` the same diagnostic leaves status 1.
    #[test]
    fn a_c_stop_exits_zero() {
        let out = gvnix_applet_api::testing::run::<Printf>(&["%d\\c", "x"], b"");
        assert_eq!(out.stdout, b"0");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("expected a numeric value"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.code, 0, "the reference exits 0 here");

        let out = gvnix_applet_api::testing::run::<Printf>(&["%d%b", "x", "\\c"], b"");
        assert_eq!(out.code, 0, "the same through `%b`");

        let out = gvnix_applet_api::testing::run::<Printf>(&["%d", "x"], b"");
        assert_eq!(out.code, 1, "without the `\\c` the status is 1");
    }

    /// Ruled by Claude's third review round (2026-11-10): gvnix reads no locale. Project-wide
    /// an applet behaves as the pinned C.UTF-8 whatever `LC_ALL`/`LC_CTYPE`/`LANG` say — the
    /// same ruling recorded for wc (applets/wc/NOTES.md:240-245) and applied in cut and tr.
    /// Here that is the `'c` character constant, which coreutils 9.4 reads after asking
    /// `MB_CUR_MAX > 1` (src/printf.c:173): under `LC_ALL=C` the reference gives 195 and the
    /// "character(s) following character constant" warning, and gvnix gives the whole
    /// character, 233, with no warning — which is also exactly what the reference does under
    /// C.UTF-8, the locale every golden here was recorded from.
    #[test]
    fn a_character_constant_ignores_the_locale() {
        for locale in [("LC_ALL", "C"), ("LANG", "C"), ("LC_CTYPE", "POSIX")] {
            let out =
                gvnix_applet_api::testing::run_env::<Printf>(&["%d\n", "'\u{e9}"], b"", &[locale]);
            assert_eq!(
                out.stdout,
                b"233\n",
                "{}: {}",
                locale.0,
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(
                out.code, 0,
                "{}: no warning, the character was taken whole",
                locale.0
            );
            assert!(
                !String::from_utf8_lossy(&out.stderr).contains("character(s) following"),
                "{}: {}",
                locale.0,
                String::from_utf8_lossy(&out.stderr)
            );
        }
        // POSIXLY_CORRECT is not a locale: it still suppresses that warning and nothing else
        let out = gvnix_applet_api::testing::run_env::<Printf>(
            &["%d\n", "'AB"],
            b"",
            &[("POSIXLY_CORRECT", "1")],
        );
        assert_eq!(out.stdout, b"65\n");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("character(s) following"));
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Printf>(&["%s\n", "hi"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"hi\n");
    }
}
