//! `ls`: List directory contents. **Reference structured applet**: full schema, field activation, projection pushdown, text formatter.
//!
//! Spec card: `docs/applets/ls.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod colors;
mod icons;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod quote;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Ls;

impl AppletImpl for Ls {
    type Args = args::LsArgs;

    const META: AppletMeta = AppletMeta {
        name: "ls",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // api-0.80: `ls.c` checks most option values *inside* its `getopt_long` loop (ls.c:2023
    // `case 'w':`, ls.c:2102 `case 'T':`, the `XARGMATCH` calls at ls.c:2055-2193), so a bad
    // value comes before a getopt error the core finds at a later argument (04 §2). The
    // `--time-style` check (ls.c:2393-2452) and the pilot's out-of-scope refusals are not
    // loop checks; `args::parse` answers `Ok` for those when `ctx.options_cut` is set.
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

    fn text_formatter(a: &Self::Args, s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::LsText::new(a, s)))
    }

    /// `ls`: 2 for a usage error (spec card), GNU's `LS_FAILURE`.
    const USAGE_EXIT: u8 = 2;
}

register_applet!(Ls);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Ls::manifest() {
            assert!(d.name.starts_with("ls."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["ls"]);
        let a = Ls::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Ls::actions(&a, &PlanCtx::default()) {
            assert!(
                Ls::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["ls"]);
        let a = Ls::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Ls::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Ls>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The opt-in itself, through the core: `args::tests::core_parse` builds the cut by
    /// hand, so it passes whatever `OPTIONS_IN_ORDER` says. This one goes through the
    /// registry (`crates/gvnix-applet-api/src/registry.rs:217-234`), so it fails when the
    /// constant is dropped: what the user sees is `parse()`'s answer for the arguments
    /// before the option glibc failed on, and the post-loop `--time-style` check stays
    /// behind getopt's error.
    #[test]
    fn option_values_reach_the_user_in_gnus_order() {
        let run = |argv: &[&str]| -> (String, u8) {
            let o = gvnix_applet_api::testing::run::<Ls>(argv, b"");
            (String::from_utf8_lossy(&o.stderr[..]).to_string(), o.code)
        };
        // In the loop: `-w` at ls.c:2023-2027 and `-T` at ls.c:2102-2104 end the program
        // themselves (`error (LS_FAILURE, …)`) — one line, no `Try`, status 2 — so glibc
        // never reaches the tail.
        let (err, code) = run(&["-w", "x", "-T"]);
        assert_eq!(err, "ls: invalid line width: ‘x’\n", "{err:?}");
        assert_eq!(code, 2);
        let (err, code) = run(&["-T", "x", "-y"]);
        assert_eq!(err, "ls: invalid tab size: ‘x’\n", "{err:?}");
        assert_eq!(code, 2);
        // An `XARGMATCH` in the loop keeps its `Try` line and exits 1 (ls.c:2143
        // `case TIME_OPTION:` → lib/argmatch.h `argmatch_die` → `usage (EXIT_FAILURE)`).
        let (err, code) = run(&["--time=x", "--bogus"]);
        assert!(
            err.starts_with("ls: invalid argument ‘x’ for ‘--time’\nValid arguments are:"),
            "{err:?}"
        );
        assert_eq!(code, 1);
        // After the loop (`if (format == long_format)` at ls.c:2393, the table at ls.c:2435
        // → `usage (LS_FAILURE)` at ls.c:2448): glibc reaches `-I` first, so the answer is
        // getopt's message with the `Try` line, as `ls-err-usage-short` shows for a bare
        // unknown option.
        let (err, code) = run(&["-l", "--time-style=x", "-I"]);
        assert_eq!(
            err, "ls: option requires an argument -- 'I'\nTry 'ls --help' for more information.\n",
            "{err:?}"
        );
        assert_eq!(code, 2);
        // The pilot's out-of-scope refusal is not a check of the loop either (ls.c:2030
        // `case 'x'` accepts it): with glibc's error after it, that is what the user sees.
        let (err, code) = run(&["-x", "-T"]);
        assert_eq!(
            err, "ls: option requires an argument -- 'T'\nTry 'ls --help' for more information.\n",
            "{err:?}"
        );
        assert_eq!(code, 2);
    }
}
