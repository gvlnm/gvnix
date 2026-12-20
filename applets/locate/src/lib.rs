//! `locate`: Find paths in a database `updatedb` built (01 M5.7, N5). The reference is plocate 1.1.19,
//!
//! Spec card: `docs/applets/locate.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod glob;
mod needle;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Locate;

impl AppletImpl for Locate {
    type Args = args::LocateArgs;

    const META: AppletMeta = AppletMeta {
        name: "locate",
        version: "0.1.1",
        gnu_ref: "plocate 1.1.19",
        upstream: "fresh",
        kind: AppletKind::Source,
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

    fn run(a: &Self::Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        run::run(a, ctx, io)
    }

    /// §7.3: the matches are the `path` column with `-0`'s terminator and plocate's terminal
    /// quoting; `-c` renders the one number instead.
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(text::formatter(a))
    }
}

register_applet!(Locate);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Locate::manifest() {
            assert!(d.name.starts_with("locate."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    /// §5: the actions a run of this shape asks the policy for are all in the table.
    #[test]
    fn default_actions_are_in_manifest() {
        for argv in [["locate", "src"].as_slice(), &["locate", "-c", "src"][..]] {
            let a = parse_of(argv);
            for act in Locate::actions(&a, &PlanCtx::default()) {
                assert!(
                    Locate::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    /// §4: both output shapes describe cleanly, with and without `-c`.
    #[test]
    fn describe_is_ok_with_defaults() {
        for argv in [["locate", "src"].as_slice(), &["locate", "-c", "src"][..]] {
            let a = parse_of(argv);
            assert!(
                Locate::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok()
            );
        }
    }

    /// §7.1: no pattern is plocate's error and status 1 — a run with no arguments is not a
    /// successful one.
    #[test]
    fn no_pattern_is_an_error() {
        let out = gvnix_applet_api::testing::run::<Locate>(&[], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "locate: no pattern to search for specified\n"
        );
    }

    /// §7.1: plocate's own `-h`, and plocate's own words for an option it never had.
    #[test]
    fn help_and_an_unknown_option_are_plocate_s() {
        let out = gvnix_applet_api::testing::run::<Locate>(&["-h"], b"");
        assert_eq!(out.code, 0);
        assert!(
            String::from_utf8_lossy(&out.stdout)
                .starts_with("Usage: locate [OPTION]... PATTERN...\n"),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(!String::from_utf8_lossy(&out.stdout).contains("--serve"));
        let out = gvnix_applet_api::testing::run::<Locate>(&["-Z", "x"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "locate: invalid option -- 'Z'\n"
        );
    }

    fn parse_of(argv: &[&str]) -> args::LocateArgs {
        let m = args::command()
            .try_get_matches_from(argv.iter().map(OsString::from).collect::<Vec<_>>())
            .expect("clap accepts every word here");
        Locate::parse(
            &m,
            &ParseCtx {
                prog: "locate".into(),
                args: argv[1..].iter().map(OsString::from).collect(),
                ..ParseCtx::default()
            },
        )
        .expect("parse")
    }
}
