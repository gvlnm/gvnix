//! `rm`: Remove files or directories.
//!
//! Spec card: `docs/applets/rm.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Rm;

impl AppletImpl for Rm {
    type Args = args::RmArgs;

    const META: AppletMeta = AppletMeta {
        name: "rm",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Effect,
        // The stage reads one thing: the answers to the prompts of `-i`, `-I` and
        // `--interactive` (card §2, GNU's `yesno()` reads its own stdin). Nothing else
        // is taken from it.
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
    }

    /// `Try 'rm ./-x' to remove the file '-x'.` between an option error and the "Try
    /// --help" line (api-0.53), as `diagnose_leading_hyphen` does (src/rm.c:101-122).
    fn usage_note(args: &[OsString], ctx: &ParseCtx) -> Option<String> {
        args::usage_note(args, ctx)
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

    /// `removed 'x'` / `removed directory 'd'` for every removal `-v` reports (no
    /// program-name prefix: GNU prints these with `printf`, not with `error`).
    /// as GNU's `excise` prints it (04 §9). The formatter does not need the arguments:
    /// being asked at all is what `-v` decided, and the line depends only on the row.
    fn text_formatter(_: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::RmText))
    }
}

register_applet!(Rm);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Rm::manifest() {
            assert!(d.name.starts_with("rm."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
        assert_eq!(Rm::manifest().len(), 2, "spec card §5 has two rows");
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for args in [
            &["f"][..],
            &["-r", "d"][..],
            &["-f", "nope"][..],
            &["--no-preserve-root", "/"][..],
        ] {
            let a = args::p(args);
            for act in Rm::actions(&a, &PlanCtx::default()) {
                assert!(
                    Rm::manifest().iter().any(|d| d.name == act.name),
                    "{args:?}: {} is not in the manifest",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::p(&["d"]);
        let d =
            Rm::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
        assert_eq!(d.schema.id.to_string(), "coreutils.rm@1");
        // without -v nothing is emitted, so no formatter is asked for; with it, there is
        // one, and it is the same for every argument set (04 §9).
        let a = args::p(&["-v", "d"]);
        let d =
            Rm::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
        assert!(Rm::text_formatter(&a, &d.schema).is_some());
    }

    /// G0/G11: `AppletMeta` is the spec card's header, and the version comes from
    /// `Cargo.toml` (05 §G11: one version).
    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Rm::META.name, "rm");
        assert_eq!(Rm::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Rm::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Rm::META.kind, AppletKind::Effect);
        // Card header: "Input | Bytes: answers to prompts only", "Input ports | `in`".
        assert_eq!(Rm::META.input, InputKind::Bytes);
        assert_eq!(Rm::META.inputs, &[PortDef::IN]);
        assert_eq!(Rm::META.platforms, PlatformSet::ALL);
        let bounded = Rm::META.bounded_memory;
        assert!(bounded, "the card says bounded_memory: true");
        assert_eq!(Rm::META.outputs, [PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            Rm::META.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml"
        );
        assert_eq!(Rm::USAGE_EXIT, 1, "rm's usage errors exit 1 (measured)");
    }

    /// The whole applet end to end, in the process: a tree comes down, `-v` reports it,
    /// and the errors are GNU's. The golden suite compares the same against the
    /// reference; this is the smoke test that the pieces are wired together.
    #[test]
    fn runs_in_process() {
        // The same guard the `run` tests use, so a failure here leaves nothing in /tmp.
        let d = crate::run::tests::dir("lib");
        std::fs::create_dir_all(d.join("t/e")).expect("tree");
        std::fs::write(d.join("t/f"), b"1").expect("write");
        std::fs::write(d.join("t/e/g"), b"2").expect("write");
        let t = d.join("t").to_str().expect("path").to_owned();
        let o = gvnix_applet_api::testing::run::<Rm>(&["-rv", &t], b"");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            String::from_utf8_lossy(&o.stdout).lines().count(),
            4,
            "{}",
            String::from_utf8_lossy(&o.stdout)
        );
        assert!(!d.join("t").exists());
    }
}
