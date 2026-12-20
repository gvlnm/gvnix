//! `shred`: Overwrite files in place with random data (and zeros with `-z`), optionally truncate and remove them (`-u`). The pass engine is a port of GNU coreutils 9.4 `src/shred.c` (`genpattern` over GNU's `patterns[]`, gnulib's `randint`/`randread` random source, `fillpattern`, `passname`, `incname`) — see `src/passes.rs` and UPSTREAM.md; the number parsers follow gnulib's `xnumtoumax`/`xdectoumax` over glibc's C23 `__isoc23_strtoumax` — see `src/size.rs`. Each pass opens the file with `ctx.fs().open_write` (the API has no positional I/O) and writes from offset 0, `sync_data` after each pass as GNU does. Goldens check the `-v` pass-name sequence (deterministic with a fixed `--random-source`), the sizes, the final zero pass, the messages and the removal — never the random bytes.
//!
//! Spec card: `docs/applets/shred.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod passes;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod size;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Shred;

impl AppletImpl for Shred {
    type Args = args::ShredArgs;

    /// GNU validates `-n`/`-s`/`--remove=` inside its option loop (`shred.c:1190`, `1214`,
    /// `1224`), so a bad value before a bad option is reported first (04 §2; the
    /// `applets/truncate/src/lib.rs` precedent).
    const OPTIONS_IN_ORDER: bool = true;

    const META: AppletMeta = AppletMeta {
        name: "shred",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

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

register_applet!(Shred);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Shred::manifest() {
            assert!(d.name.starts_with("shred."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["shred", "f"]);
        let c = ParseCtx {
            prog: "shred".into(),
            args: vec![OsString::from("f")],
            ..ParseCtx::default()
        };
        let a = Shred::parse(&m, &c).expect("parse");
        for act in Shred::actions(&a, &PlanCtx::default()) {
            assert!(
                Shred::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["shred", "f"]);
        let c = ParseCtx {
            prog: "shred".into(),
            args: vec![OsString::from("f")],
            ..ParseCtx::default()
        };
        let a = Shred::parse(&m, &c).expect("parse");
        assert!(Shred::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        // No operand would be a usage error (exit 1); --version needs no files.
        let out = gvnix_applet_api::testing::run::<Shred>(&["--version"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
