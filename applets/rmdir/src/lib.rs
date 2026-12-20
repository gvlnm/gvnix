//! `rmdir`: Remove empty directories. `applets/mkdir` (merged) is the template for
//! arguments, `-p` and `-v`; `applets/rm` for removing through the core's fs API.
//!
//! Spec card: `docs/applets/rmdir.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Rmdir;

impl AppletImpl for Rmdir {
    type Args = args::RmdirArgs;

    const META: AppletMeta = AppletMeta {
        name: "rmdir",
        version: env!("CARGO_PKG_VERSION"),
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

    /// `rmdir: removing directory, 'x'` for every directory `-v` reports, as GNU's verbose
    /// line prints it (04 §9). The formatter is built without the arguments because the
    /// line does not depend on them beyond being asked for at all.
    fn text_formatter(_: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::RmdirText))
    }
}

register_applet!(Rmdir);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Rmdir::manifest() {
            assert!(d.name.starts_with("rmdir."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::matches_for(&["d"]);
        let a = args::parse(&m, &args::ctx_for(&["d"])).expect("parse");
        for act in Rmdir::actions(&a, &PlanCtx::default()) {
            assert!(
                Rmdir::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::matches_for(&["d"]);
        let a = args::parse(&m, &args::ctx_for(&["d"])).expect("parse");
        let d = Rmdir::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.schema.id.to_string(), "coreutils.rmdir@1");
        assert!(Rmdir::text_formatter(&a, &d.schema).is_some());
    }

    /// A scratch directory of our own, so the operands are absolute and the test does not
    /// care what the process working directory is, named with the process id (as
    /// `applets/mkdir/src/lib.rs` does): another test process must not remove this tree.
    fn dir(name: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("gvnix-rmdir-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<Rmdir>(args, b"")
    }

    /// The whole applet end to end, in-process: an empty directory is removed, nothing is
    /// printed without `-v`.
    #[test]
    fn runs_in_process() {
        let d = dir("runs");
        let t = d.join("t");
        std::fs::create_dir(&t).expect("mkdir");
        let o = r(&[t.to_str().expect("utf-8 path")]);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, b"");
        assert!(!t.exists(), "the directory was removed");
    }

    /// The deep-run fuzz (fuzz/fuzz_targets/fuzz_input.rs) feeds arbitrary bytes as a
    /// directory name. A space, a single quote and a non-ASCII component must survive
    /// rmdir's path handling and the removal unchanged.
    #[test]
    fn awkward_directory_names_are_removed() {
        let d = dir("awkward");
        for name in ["a b", "q'uote", "ünïcodé"] {
            let t = d.join(name);
            std::fs::create_dir(&t).expect("mkdir");
            let o = r(&[t.to_str().expect("utf-8 path")]);
            assert_eq!(
                o.code,
                0,
                "{name:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            assert!(!t.exists(), "{name:?} was removed");
        }
    }

    /// `-v` goes through the `TextFormatter` on the row path, exactly as on the text path
    /// (04 §9): the bytes are the same either way.
    #[test]
    fn verbose_goes_through_the_formatter() {
        let d = dir("verbose");
        let t = d.join("t");
        std::fs::create_dir(&t).expect("mkdir");
        let o = r(&["-v", t.to_str().expect("utf-8 path")]);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            format!("rmdir: removing directory, '{}'\n", t.display())
        );
    }
}
