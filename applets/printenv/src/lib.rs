//! `printenv`: Print the values of certain environment variables.
//!
//! Spec card: `docs/applets/printenv.md`. Contract: `docs/04-linkage-contract.md`.

pub mod actions;
pub mod args;
pub mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
pub mod run;
pub mod schema;
pub mod text;
/// upstream: `src/uu/printenv/src/printenv.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`, the
/// decision half of it (08 §1.1 approach 2). `pub` for `tests/upstream_contract.rs` (G7).
pub mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Printenv;

impl AppletImpl for Printenv {
    type Args = args::PrintenvArgs;

    const META: AppletMeta = AppletMeta {
        name: "printenv",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        // spec card §6: the environment is the session's, on every platform; only the name
        // comparison differs, and `platform/` holds that.
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// GNU's `usage (2)` for a bad option (measured: `printenv -Z`, `printenv --bogus`,
    /// `printenv -h` all exit 2 — where most coreutils exit 1).
    const USAGE_EXIT: u8 = 2;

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

    /// GNU's line: one entry per row, `NAME=value` or the bare value, ended with LF or NUL
    /// (04 §9). The formatter is built from the arguments, because which of the two forms an
    /// entry takes is decided by whether the names were given — not by the query.
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::PrintenvText::new(a)))
    }
}

register_applet!(Printenv);

#[cfg(test)]
mod tests {
    use super::*;

    /// G1's `command_is_valid`, with the shape of spec card §1's Syntax in the usage line.
    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    /// G3 item 4: the manifest names are `printenv.<verb>`, documented, and `Read` — this
    /// applet reads and never writes (§9).
    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Printenv::manifest() {
            assert!(d.name.starts_with("printenv."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
            assert_eq!(d.class, ActionClass::Read, "{}", d.name);
        }
        assert!(!Printenv::manifest().is_empty());
    }

    /// G3 item 2: the default actions are all in the manifest.
    #[test]
    fn default_actions_are_in_manifest() {
        for argv in [&[][..], &["-0"][..], &["HOME"][..], &["HOME", "PATH"][..]] {
            let a = parse_of(argv);
            for act in Printenv::actions(&a, &PlanCtx::default()) {
                assert!(
                    Printenv::manifest().iter().any(|d| d.name == act.name),
                    "{argv:?}: {}",
                    act.name
                );
            }
        }
    }

    /// G3 item 5: `describe` is ok, with no input schema, whatever the arguments (§5).
    #[test]
    fn describe_is_ok_with_defaults() {
        for argv in [
            &[][..],
            &["-0"][..],
            &["HOME"][..],
            &["HOME", "NOPE"][..],
            &["a=b"][..],
            &[""][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let a = parse_of(argv);
            let d = Printenv::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
                .unwrap_or_else(|e| panic!("{argv:?}: {e}"));
            // the rows of the schema, or the bytes of `--help`/`--version` (spec card §2)
            let display = argv
                .last()
                .is_some_and(|a| *a == "--help" || *a == "--version");
            // GNU prints its own text and exits for those two: bytes out, no schema of ours
            assert_eq!(
                d.output,
                if display {
                    OutputKind::Bytes
                } else {
                    OutputKind::Rows
                },
                "{argv:?}"
            );
            if !display {
                assert_eq!(d.schema.id.applet, "coreutils.printenv", "{argv:?}");
                assert_eq!(d.schema.id.version, "1", "{argv:?}");
                assert_eq!(d.schema.present_names(), vec!["name", "value"], "{argv:?}");
            }
        }
    }

    /// The whole chain in-process, on a pinned environment (§8): every case that is not a
    /// usage error or a help/version print exits as the card's §1 says.
    #[test]
    fn runs_in_process() {
        let env: &[(&str, &str)] = &[("KEY", "VALUE"), ("HOME", "/tmp")];
        for (argv, code) in [
            (&[][..], 0),
            (&["-0"][..], 0),
            (&["KEY"][..], 0),
            (&["-0", "KEY"][..], 0),
            (&["KEY", "KEY"][..], 0),
            (&["NOPE"][..], 1),
            (&["KEY", "NOPE"][..], 1),
            (&["a=b"][..], 1),
            (&[""][..], 1),
            (&["-"][..], 1),
            (&["--help"][..], 0),
            (&["--version"][..], 0),
            (&["--bogus"][..], 2),
            (&["-h"][..], 2),
            (&["-V"][..], 2),
        ] {
            let o = gvnix_applet_api::testing::run_env::<Printenv>(argv, b"", env);
            assert_eq!(
                o.code,
                code,
                "{argv:?}: exit {}, stderr {:?}",
                o.code,
                String::from_utf8_lossy(&o.stderr)
            );
        }
    }

    /// The text path is the formatter's, and the row path is `describe`'s (04 §9.1): a rows
    /// consumer sees `coreutils.printenv@1` rows, a text consumer these same rows rendered.
    #[test]
    fn describes_rows_and_provides_a_formatter() {
        let a = parse_of(&["-0", "KEY"]);
        let d = Printenv::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.output, OutputKind::Rows);
        assert!(Printenv::text_formatter(&a, &d.schema).is_some());
        // the card's §5/§6 rows, read through a binding so the check is on a value
        let meta = &Printenv::META;
        assert_eq!(meta.kind, AppletKind::Source, "spec card §5: a source");
        assert_eq!(meta.input, InputKind::None, "spec card §5: no input port");
        assert!(meta.bounded_memory, "spec card §5: bounded memory");
        assert_eq!(meta.platforms, PlatformSet::ALL, "spec card §6");
        assert_eq!(meta.name, "printenv");
        assert_eq!(meta.gnu_ref, "GNU coreutils 9.4");
        // the header of spec card §1: the pinned uutils commit (08 §1.1), same spelling as
        // every other source applet's META
        assert_eq!(
            meta.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(meta.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(meta.inputs, &[] as &[PortDef], "spec card: no input ports");
        assert_eq!(
            meta.outputs,
            &[PortDef::OUT, PortDef::ERR],
            "spec card: out, err"
        );
    }

    /// `parse` of `argv`, with the crate's own `ParseCtx`: the crate tests' shorthand.
    fn parse_of(argv: &[&str]) -> args::PrintenvArgs {
        Printenv::parse(&args::matches_for(argv), &args::ctx_for(argv)).expect("parse")
    }
}
