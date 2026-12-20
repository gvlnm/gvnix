//! `groups`: Print the groups of each USERNAME, or of the current process. The same data as `id -Gn`:
//! `applets/id` (merged) is the template and has both paths GNU takes — the process's
//! `getgroups()` (no operand) and the group database for a named user (`getgrouplist`);
//! the reuse record is `UPSTREAM.md`.
//!
//! Spec card: `docs/applets/groups.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Groups;

impl AppletImpl for Groups {
    type Args = args::GroupsArgs;

    const META: AppletMeta = AppletMeta {
        name: "groups",
        // Cargo.toml is the one place the version lives (`applets/cut`, `applets/ls`):
        // `gvnix groups --version` and what `--gvnix-introspect` reports say it.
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

    /// GNU's one line per subject (04 §9): the names of the group list, space-separated,
    /// with the `USERNAME : ` prefix the operand branch writes. Every case is run through
    /// this as well as through the rows path (04 §9.1), which is what pins the two against
    /// each other.
    fn text_formatter(_a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::GroupsText::new()))
    }
}

register_applet!(Groups);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Groups::manifest() {
            assert!(d.name.starts_with("groups."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["groups"]);
        let a = Groups::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Groups::actions(&a, &PlanCtx::default()) {
            assert!(
                Groups::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["groups"]);
        let a = Groups::parse(&m, &ParseCtx::default()).expect("parse");
        let d = Groups::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.schema.id.to_string(), "coreutils.groups@1");
        assert!(Groups::text_formatter(&a, &d.schema).is_some());
    }

    /// G0: `AppletMeta` as the spec card's header says (`gnu_ref` GNU coreutils 9.4,
    /// upstream the pinned uutils, Source, no input port, `bounded_memory: true`, outputs
    /// out/err); the version is `Cargo.toml`'s (0.1.1 from the G12 polish).
    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Groups::META.name, "groups");
        assert_eq!(Groups::META.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.1");
        assert_eq!(Groups::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Groups::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Groups::META.kind, AppletKind::Source);
        assert_eq!(Groups::META.input, InputKind::None);
        assert_eq!(Groups::META.platforms, PlatformSet::UNIX);
        let bounded = Groups::META.bounded_memory;
        assert!(bounded, "the card says bounded_memory: true");
        assert!(Groups::META.inputs.is_empty(), "the card: no input ports");
        assert_eq!(Groups::META.outputs, [PortDef::OUT, PortDef::ERR]);
    }

    /// The in-scope surface runs through the same path on any system: no operand, one
    /// operand, two operands, `--` (04 §9.1).
    #[test]
    fn runs_in_process() {
        for args in [
            vec![],
            vec!["--"],
            vec!["root"],
            vec!["nosuchuser"],
            vec!["root", "nosuchuser", "ubuntu"],
        ] {
            let out = gvnix_applet_api::testing::run::<Groups>(&args, b"");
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
            // (`--emit` and the row path are not reachable through `testing::run`: the core
            // splits those options, the harness does not. The golden `structured` suite
            // runs them against the binary, and `run::tests::the_rows_and_the_mask` checks
            // the same values at the point they are handed to the port.)
        }
    }
}
