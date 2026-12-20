//! `expand`: Convert tabs in each FILE (or standard input) to spaces.
//!
//! Spec card: `docs/applets/expand.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Expand;

impl AppletImpl for Expand {
    type Args = args::ExpandArgs;

    // 04 §2 (api-0.45): expand's optstring spells every digit `N::` — the value of one of
    // these shorts is the rest of its own word — so the core hands clap `-N=rest` and its
    // option check stops the cluster at the digit (`expand -4x` is the tab list `4x`, which
    // `parse_tab_stops` refuses, not `invalid option -- 'x'`; measured against the
    // reference).
    const INLINE_SHORT_VALUES: &'static [char] = args::OBS_LETTERS;

    // api-0.80 (04 §2, "Value errors before a later getopt error"): `expand.c` refuses a
    // tab list inside its option loop (`case 't':` and the digit cases pass `optarg` to
    // `parse_tab_stops`, which `exit (EXIT_FAILURE)`s), and makes its other tab checks
    // only after the loop (`finalize_tab_stops`), so `expand -t x -Q` must report `‘x’`
    // and `expand -t 0 -Q` must report the invalid option. `parse` answers GNU's loop;
    // see `args::parse` for the division and NOTES.md for the measurements.
    const OPTIONS_IN_ORDER: bool = true;

    const META: AppletMeta = AppletMeta {
        name: "expand",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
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

register_applet!(Expand);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Expand::manifest() {
            assert!(d.name.starts_with("expand."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["expand"]);
        let a = Expand::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Expand::actions(&a, &PlanCtx::default()) {
            assert!(
                Expand::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["expand"]);
        let a = Expand::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Expand::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Expand>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// What the reference writes for the tab list, through the registry rather than
    /// `args.rs`'s hand-built cut: the value `parse_tab_stops` dies on inside the loop is
    /// what reaches the user, and `finalize_tab_stops`'s check after the loop stays behind
    /// getopt's error. Fails if `OPTIONS_IN_ORDER` is dropped.
    #[test]
    fn tab_values_reach_the_user_in_gnus_order() {
        let run = |argv: &[&str]| -> (String, u8) {
            let o = gvnix_applet_api::testing::run::<Expand>(argv, b"");
            (String::from_utf8_lossy(&o.stderr[..]).to_string(), o.code)
        };
        for (argv, want) in [
            (
                vec!["-t", "x", "-t"],
                "expand: tab size contains invalid character(s): ‘x’\n",
            ),
            (
                vec!["-t", "x", "-Q"],
                "expand: tab size contains invalid character(s): ‘x’\n",
            ),
            (
                vec!["-t", "5/6/7", "--bogus"],
                "expand: '/' specifier not at start of number: ‘/6/7’\n\
                 expand: '/' specifier not at start of number: ‘/7’\n",
            ),
            (
                vec!["-4x", "-Q"],
                "expand: tab size contains invalid character(s): ‘x’\n",
            ),
        ] {
            let (err, code) = run(&argv);
            assert_eq!(err, want, "{argv:?}: the reference's lines, no Try line");
            assert_eq!(code, 1, "{argv:?}");
        }
        // After the loop: `-t 0` would be refused there, but getopt's error comes first
        // (golden `expand-order-getopt-wins`).
        let (err, code) = run(&["-t", "0", "-Q"]);
        assert_eq!(
            err,
            "expand: invalid option -- 'Q'\nTry 'expand --help' for more information.\n"
        );
        assert_eq!(code, 1);
        // …and it is reported on its own when nothing cuts the loop.
        let (err, code) = run(&["-t", "0"]);
        assert_eq!(err, "expand: tab size cannot be 0\n");
        assert_eq!(code, 1);
    }
}
