//! `mkdir`: Make directories.
//!
//! Spec card: `docs/applets/mkdir.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Mkdir;

impl AppletImpl for Mkdir {
    type Args = args::MkdirArgs;

    const META: AppletMeta = AppletMeta {
        name: "mkdir",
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

    /// `mkdir: created directory 'x'` for every directory made, as GNU's `announce_mkdir`
    /// prints it (04 §9). The formatter is built without the arguments because the line
    /// does not depend on them beyond being asked for at all.
    fn text_formatter(_: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::MkdirText))
    }
}

register_applet!(Mkdir);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Mkdir::manifest() {
            assert!(d.name.starts_with("mkdir."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::matches_for(&["d"]);
        let a = args::parse(&m, &args::ctx_for(&["d"])).expect("parse");
        for act in Mkdir::actions(&a, &PlanCtx::default()) {
            assert!(
                Mkdir::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::matches_for(&["d"]);
        let a = args::parse(&m, &args::ctx_for(&["d"])).expect("parse");
        let d = Mkdir::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.schema.id.to_string(), "coreutils.mkdir@1");
        assert!(Mkdir::text_formatter(&a, &d.schema).is_some());
    }

    /// A scratch directory of our own, so the operands are absolute and the test does not
    /// care what the process working directory is (as in `applets/tee/src/run.rs`), named
    /// with the process id like `applets/realpath/src/run.rs:220` — another test process
    /// must not delete this tree, or make a name in it, while we are using it.
    fn dir(name: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("gvnix-mkdir-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<Mkdir>(args, b"")
    }

    /// The whole applet end to end, in-process: a directory appears, nothing is printed
    /// without `-v`, and an existing one is an error.
    #[test]
    fn runs_in_process() {
        let d = dir("runs");
        let t = d.join("t");
        let o = r(&[t.to_str().expect("utf-8 path")]);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, b"");
        assert!(t.is_dir(), "the directory was made");
        // the same operand again: EEXIST, status 1
        let o = r(&[t.to_str().expect("utf-8 path")]);
        assert_eq!(o.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            format!(
                "mkdir: cannot create directory ‘{}’: File exists\n",
                t.display()
            )
        );
    }

    /// `-v` goes through the `TextFormatter` on the row path, exactly as on the text path
    /// (04 §9): the bytes are the same either way.
    #[test]
    fn the_rows_path_prints_the_same_bytes() {
        let d = dir("rows");
        let a = d.join("a/b");
        let o = r(&["-pv", a.to_str().expect("utf-8 path")]);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        let want = format!(
            "mkdir: created directory '{}'\nmkdir: created directory '{}'\n",
            d.join("a").display(),
            a.display()
        );
        assert_eq!(String::from_utf8_lossy(&o.stdout), want);
    }

    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Mkdir::META.name, "mkdir");
        assert_eq!(Mkdir::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(Mkdir::META.kind, AppletKind::Effect);
        assert_eq!(Mkdir::META.input, InputKind::None);
        assert_eq!(Mkdir::META.platforms, PlatformSet::ALL);
        let bounded = Mkdir::META.bounded_memory;
        assert!(bounded, "the card says bounded_memory: true");
        assert!(Mkdir::META.inputs.is_empty());
        assert_eq!(Mkdir::META.outputs, [PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            Mkdir::META.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml"
        );
    }
}
