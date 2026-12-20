//! `head`: Output the first part of files.
//!
//! Spec card: `docs/applets/head.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Head;

impl AppletImpl for Head {
    type Args = args::HeadArgs;

    const META: AppletMeta = AppletMeta {
        name: "head",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // api-0.80: `head.c` checks `-c`/`-n` values inside its option loop (head.c:1034-1039,
    // head.c:1042-1047), so a bad value comes before a getopt error that follows it (04 §2).
    const OPTIONS_IN_ORDER: bool = true;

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

register_applet!(Head);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Head::manifest() {
            assert!(d.name.starts_with("head."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["head"]);
        let a = Head::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Head::actions(&a, &PlanCtx::default()) {
            assert!(
                Head::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["head"]);
        let a = Head::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Head::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Head>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The opt-in itself, through the core: `args::parse` is tested with a hand-built cut,
    /// which passes whatever `OPTIONS_IN_ORDER` says. This goes through the registry
    /// (`registry.rs:217-234`), so it fails if the constant is dropped: the cut answer is
    /// what the user sees, and the post-loop limit stays behind getopt's error.
    #[test]
    fn option_values_reach_the_user_in_gnus_order() {
        let run = |argv: &[&str]| -> (String, u8) {
            let o = gvnix_applet_api::testing::run::<Head>(argv, b"");
            (String::from_utf8_lossy(&o.stderr[..]).to_string(), o.code)
        };
        // In the loop (head.c:1034-1039, head.c:1042-1047): the count, not `-c`'s value.
        for (argv, want) in [
            (
                vec!["-n", "x", "-c"],
                "head: invalid number of lines: ‘x’\n",
            ),
            (
                vec!["-n", "x", "-Q"],
                "head: invalid number of lines: ‘x’\n",
            ),
            (
                vec!["-c", "x", "--bogus"],
                "head: invalid number of bytes: ‘x’\n",
            ),
        ] {
            let (err, code) = run(&argv);
            assert_eq!(err, want, "{argv:?}: one line, no Try line");
            assert_eq!(code, 1, "{argv:?}");
        }
        // After the loop (head.c:1077-1081): getopt reaches `-Q` first.
        let (err, code) = run(&["-c", "-9223372036854775808", "-Q"]);
        assert_eq!(
            err,
            "head: invalid option -- 'Q'\nTry 'head --help' for more information.\n"
        );
        assert_eq!(code, 1);
    }
}
