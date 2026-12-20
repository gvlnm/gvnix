//! `id`: Print real and effective user and group IDs.
//!
//! Spec card: `docs/applets/id.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Id;

impl AppletImpl for Id {
    type Args = args::IdArgs;

    const META: AppletMeta = AppletMeta {
        name: "id",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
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

    /// The default format of `print_full_info` and the one-value lines of `-u`/`-g`/`-G`
    /// (04 §9). Every case is run through this as well as through the rows path (04 §9.1),
    /// which is what pins the two against each other.
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::IdText::new(a)))
    }
}

register_applet!(Id);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Id::manifest() {
            assert!(d.name.starts_with("id."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let a = args::parse_args(&[]);
        for act in Id::actions(&a, &PlanCtx::default()) {
            assert!(
                Id::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse_args(&[]);
        let d =
            Id::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
        assert_eq!(d.schema.id.to_string(), "coreutils.id@1");
        assert!(Id::text_formatter(&a, &d.schema).is_some());
    }

    /// G0: `AppletMeta` as the spec card's header says.
    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Id::META.name, "id");
        assert_eq!(Id::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Id::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Id::META.kind, AppletKind::Source);
        assert_eq!(Id::META.input, InputKind::None);
        assert_eq!(Id::META.platforms, PlatformSet::UNIX);
        let bounded = Id::META.bounded_memory;
        assert!(bounded, "the card says bounded_memory: true");
        assert!(Id::META.inputs.is_empty(), "the card: no input ports");
        assert_eq!(Id::META.outputs, [PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            Id::META.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml"
        );
    }

    /// An in-process run on the real system, whatever that is: one row, and no error.
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Id>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let line = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(line.starts_with("uid="), "{line}");
        assert!(line.contains(" gid="), "{line}");
        assert!(line.ends_with('\n'), "{line}");
        // (`--emit` and the row path are not reachable through `testing::run`: the core
        // splits those options, the harness does not. The golden `structured` suite runs
        // them against the binary, and `run::tests::the_rows_and_the_mask` checks the same
        // values at the point they are handed to the port.)
    }

    /// Every flag combination that is in scope answers through the same path.
    #[test]
    fn the_in_scope_combinations_run() {
        for args in [
            vec!["-u"],
            vec!["-g"],
            vec!["-G"],
            vec!["-un"],
            vec!["-gn"],
            vec!["-Gn"],
            vec!["-ur"],
            vec!["-gr"],
            vec!["-Gr"],
            vec!["-uz"],
            vec!["-gz"],
            vec!["-Gz"],
            vec!["-a", "-u"],
            vec!["root"],
            vec!["-G", "root"],
            vec!["--", "no-such-user"],
        ] {
            let out = gvnix_applet_api::testing::run::<Id>(&args, b"");
            assert!(
                out.code == 0 || out.code == 1,
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            if out.code == 1 {
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains("no such user"),
                    "{args:?}: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }
        }
    }
}
