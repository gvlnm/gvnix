//! `mknod`: Make block or character special files, or FIFOs.
//!
//! Spec card: `docs/applets/mknod.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Mknod;

impl AppletImpl for Mknod {
    type Args = args::MknodArgs;

    const META: AppletMeta = AppletMeta {
        name: "mknod",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::UNIX,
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

register_applet!(Mknod);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Mknod::manifest() {
            assert!(d.name.starts_with("mknod."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::matches_for(&["f", "p"]);
        let a = args::parse(&m, &args::ctx_for(&["f", "p"])).expect("parse");
        for act in Mknod::actions(&a, &PlanCtx::default()) {
            assert!(
                Mknod::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::matches_for(&["f", "p"]);
        let a = args::parse(&m, &args::ctx_for(&["f", "p"])).expect("parse");
        let d = Mknod::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.schema.id.to_string(), "gvnix.text@1");
    }

    /// A scratch directory of our own, so the operands are absolute and the test does not
    /// care what the process working directory is (as in `applets/mkfifo/src/lib.rs`),
    /// named with the process id like `applets/realpath/src/run.rs:220` — another test
    /// process must not delete this tree, or make a name in it, while we are using it.
    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("gvnix-mknod-lib-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<Mknod>(args, b"")
    }

    /// The whole applet end to end, in-process: a FIFO is made, nothing is printed, and
    /// the same operand again is an error (as in `applets/mkfifo/src/lib.rs`).
    #[test]
    fn runs_in_process() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            let d = dir("runs");
            let t = d.join("t");
            let t = t.to_str().expect("utf-8 path").to_owned();
            let o = r(&[t.as_str(), "p"]);
            assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
            assert_eq!(o.stdout, b"");
            assert!(
                std::fs::symlink_metadata(&t)
                    .expect("stat")
                    .file_type()
                    .is_fifo(),
                "the FIFO was made"
            );
            // the same operand again: EEXIST, status 1, the name bare (card §7 pitfall 2)
            let o = r(&[t.as_str(), "p"]);
            assert_eq!(o.code, 1);
            assert_eq!(
                String::from_utf8_lossy(&o.stderr),
                format!("mknod: {t}: File exists\n")
            );
        }
    }

    /// No operand is GNU's `missing operand` with the Try line, exit 1.
    #[test]
    fn no_operand_is_a_usage_error() {
        let o = r(&[]);
        assert_eq!(o.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "mknod: missing operand\nTry 'mknod --help' for more information.\n"
        );
    }

    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Mknod::META.name, "mknod");
        assert_eq!(Mknod::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(Mknod::META.kind, AppletKind::Effect);
        assert_eq!(Mknod::META.input, InputKind::None);
        assert_eq!(Mknod::META.platforms, PlatformSet::UNIX);
        let bounded = Mknod::META.bounded_memory;
        assert!(bounded, "the card says bounded_memory: true");
        assert!(Mknod::META.inputs.is_empty());
        assert_eq!(Mknod::META.outputs, [PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            Mknod::META.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml"
        );
    }
}
