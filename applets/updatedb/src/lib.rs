//! `updatedb`: Build a `locate` database: walk a tree (default `/`) and store every path with its stat
//!
//! Spec card: `docs/applets/updatedb.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod conf;
mod db;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod prune;
mod run;
mod schema;
mod text;
mod upstream;
mod walk;

use gvnix_applet_api::prelude::*;

pub struct Updatedb;

impl AppletImpl for Updatedb {
    type Args = args::UpdatedbArgs;

    const META: AppletMeta = AppletMeta {
        name: "updatedb",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "plocate 1.1.19",
        upstream: "fresh",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::LINUX,
        bounded_memory: false,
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

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        // §4: nothing per stored path, unless -v says the path (`text.rs`).
        Some(text::formatter(a.verbose))
    }

    fn run(a: &Self::Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        run::run(a, ctx, io)
    }
}

register_applet!(Updatedb);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Updatedb::manifest() {
            assert!(d.name.starts_with("updatedb."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["updatedb"]);
        let a = Updatedb::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Updatedb::actions(&a, &PlanCtx::default()) {
            assert!(
                Updatedb::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["updatedb"]);
        let a = Updatedb::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Updatedb::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// A whole run through the core: a small tree, an explicit `-o`, and the rows read
    /// back through the core's snapshot reader.
    #[test]
    fn runs_in_process() {
        let d = std::env::temp_dir().join(format!("gvnix-updatedb-inproc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("t")).unwrap();
        std::fs::write(d.join("t/a"), b"").unwrap();
        let out = gvnix_applet_api::testing::run_env::<Updatedb>(
            &[
                "-U",
                &d.join("t").display().to_string(),
                "-o",
                &d.join("out.db").display().to_string(),
            ],
            b"",
            &[],
        );
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let db = gvnix_applet_api::snapshot::read(&d.join("out.db")).expect("snapshot");
        assert_eq!(db.rows.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
