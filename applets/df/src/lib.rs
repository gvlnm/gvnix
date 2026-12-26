//! `df`: Report file-system disk space usage.
//!
//! Spec card: `docs/applets/df.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod units;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Df;

impl AppletImpl for Df {
    type Args = args::DfArgs;

    const META: AppletMeta = AppletMeta {
        name: "df",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet(1 | 2 | 4),
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // `df.c:1626-1633` and `df.c:1713-1715` check an option value *inside* the option loop
    // (`df.c:1613-1728`), and `df.c:1634-1641`/`1661-1676`/`1697-1712` the mutually
    // exclusive pairs: `df -B x -Q` says `invalid -B argument 'x'` and never reaches `-Q`
    // (measured, and recorded from GNU as the `df-err-order-*` cases in
    // tests/golden/errors.yaml). NOTES.md, "In-loop and post-loop checks", is the list
    // `src/args.rs` follows. See docs/04 §2 (api-0.80) and its `test-inorder` applet in
    // `crates/gvnix-applet-api/tests/contract.rs:981-1050`.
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

    /// The rows are GNU's table: the formatter prints it byte for byte (04 §9).
    fn text_formatter(a: &Self::Args, s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::DfText::new(a, s)))
    }
}

register_applet!(Df);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Df::manifest() {
            assert!(d.name.starts_with("df."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["df"]);
        let a = Df::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Df::actions(&a, &PlanCtx::default()) {
            assert!(
                Df::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["df"]);
        let a = Df::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Df::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Df>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The opt-in itself, through the core: `src/args.rs`'s own tests build the cut by hand
    /// and so pass whatever `OPTIONS_IN_ORDER` says. This runs the registry
    /// (`crates/gvnix-applet-api/src/registry.rs:217-234`), so it fails if the constant is
    /// dropped: the value `df.c` refuses inside its option loop is what reaches the user,
    /// and what it checks after the loop (`df.c:1749-1770`) stays behind getopt's error.
    #[test]
    fn option_values_reach_the_user_in_gnus_order() {
        let run = |argv: &[&str]| -> (String, u8) {
            let o = gvnix_applet_api::testing::run::<Df>(argv, b"");
            (String::from_utf8_lossy(&o.stderr[..]).into_owned(), o.code)
        };
        // In the loop, and `xstrtol_fatal` ends it: one line, exit 1, no `Try` line
        // (`df.c:1626-1633`, lib/xstrtol-error.c:86/:96-97).
        for (argv, want) in [
            (vec!["-B", "x", "-Q"], "df: invalid -B argument 'x'\n"),
            (
                vec!["-B", "1fb", "--bogus"],
                "df: invalid suffix in -B argument '1fb'\n",
            ),
            // A value that starts with a dash is still the value (glibc's `B:`): this reaches
            // `xstrtol_fatal`, and does not become getopt's `invalid option -- '1'`.
            (vec!["-B", "-1", "/"], "df: invalid -B argument '-1'\n"),
            (vec!["-B", "-1", "-Q"], "df: invalid -B argument '-1'\n"),
        ] {
            let (err, code) = run(&argv);
            assert_eq!(err, want, "{argv:?}");
            assert_eq!(code, 1, "{argv:?}");
        }
        // In the loop, through `usage (EXIT_FAILURE)`: the message, the `Try` line, exit
        // 1 (`df.c:1713-1715` + `df.c:456-466`, and the pairs at `df.c:1634-1641`).
        for (argv, want) in [
            (
                vec!["--output=bad", "-Q"],
                "df: option --output: field \u{2018}bad\u{2019} unknown\nTry 'df --help' for more information.\n",
            ),
            (
                vec!["-i", "--output=source", "-Q"],
                "df: options -i and --output are mutually exclusive\nTry 'df --help' for more information.\n",
            ),
        ] {
            let (err, code) = run(&argv);
            assert_eq!(err, want, "{argv:?}");
            assert_eq!(code, 1, "{argv:?}");
        }
        // After the loop (`df.c:1749-1770`): the option check wins, and the refusal of
        // the type is not printed at all; `df` reads no mount table either.
        for (argv, want) in [
            (
                vec!["-t", "ext4", "-x", "ext4", "-Q"],
                "df: invalid option -- 'Q'\n",
            ),
            (vec!["--sync", "-Q"], "df: invalid option -- 'Q'\n"),
        ] {
            let (err, code) = run(&argv);
            assert!(err.starts_with(want), "{argv:?}: {err}");
            assert!(
                !err.contains("both selected and excluded"),
                "{argv:?}: {err}"
            );
            assert!(!err.contains("not supported by gvnix"), "{argv:?}: {err}");
            assert_eq!(code, 1, "{argv:?}");
        }
    }
}
