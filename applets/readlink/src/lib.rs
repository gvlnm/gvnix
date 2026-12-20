//! `readlink`: Print the value of a symbolic link, or with `-f`/`-e`/`-m` the canonical
//! file name.
//!
//! Spec card: `docs/applets/readlink.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Readlink;

impl AppletImpl for Readlink {
    type Args = args::ReadlinkArgs;

    const META: AppletMeta = AppletMeta {
        name: "readlink",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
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

register_applet!(Readlink);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Readlink::manifest() {
            assert!(d.name.starts_with("readlink."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        // `readlink` needs at least one FILE (GNU's "missing operand"), so the default
        // invocation under test has one
        let a = args::parse(
            &args::matches_for(&["-z", "a/b", "c"]),
            &args::ctx_for(&["-z", "a/b", "c"]),
        )
        .expect("parse");
        for act in Readlink::actions(&a, &PlanCtx::default()) {
            assert!(
                Readlink::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse(&args::matches_for(&["x"]), &args::ctx_for(&["x"])).expect("parse");
        assert!(Readlink::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Readlink::META.name, "readlink");
        assert_eq!(Readlink::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Readlink::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Readlink::META.kind, AppletKind::Source);
        assert_eq!(Readlink::META.input, InputKind::None);
        assert_eq!(Readlink::META.platforms, PlatformSet::ALL);
        // a `const` field would constant-fold, so read it through a reference
        let bounded = &Readlink::META.bounded_memory;
        assert!(*bounded, "the card says bounded_memory: true");
        assert!(Readlink::META.inputs.is_empty());
        assert_eq!(Readlink::META.outputs, [PortDef::OUT, PortDef::ERR]);
        // G11: one version, and it comes from Cargo.toml
        assert_eq!(Readlink::META.version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn no_operand_is_gnus_missing_operand_with_exit_1() {
        let out = gvnix_applet_api::testing::run::<Readlink>(&[], b"");
        assert_eq!(out.code, 1, "GNU's usage (EXIT_FAILURE) is 1");
        assert!(out.stdout.is_empty());
        assert_eq!(
            out.stderr,
            b"readlink: missing operand\nTry 'readlink --help' for more information.\n"
        );
    }

    #[test]
    fn runs_in_process() {
        // `/usr/bin/sed` is not a symlink anywhere GNU runs, so the answer is silence and 1:
        // the run went through the whole pipeline without panicking
        let out = gvnix_applet_api::testing::run::<Readlink>(&["/usr/bin/sed"], b"");
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty());
        assert!(
            out.stderr.is_empty(),
            "quiet is the default (§7.1 pitfall 2)"
        );
        // and with `-v`, the same run reports the `EINVAL`
        let out = gvnix_applet_api::testing::run::<Readlink>(&["-v", "/usr/bin/sed"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "readlink: /usr/bin/sed: Invalid argument\n"
        );
    }
}
