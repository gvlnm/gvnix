//! `truncate`: Shrink or extend each FILE to a size; a file that does not exist is created (unless `-c`).
//!
//! Spec card: `docs/applets/truncate.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Truncate;

impl AppletImpl for Truncate {
    type Args = args::TruncateArgs;

    const META: AppletMeta = AppletMeta {
        name: "truncate",
        version: "0.1.0",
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

    /// `truncate.c:265` reads `-s SIZE` inside its option loop, where `Invalid number: ‘X’`,
    /// `multiple relative modifiers specified` and `division by zero` end the run — so a
    /// refused size is the answer even when the same command line carries an unknown option
    /// later (`truncate -s abc -Q`, measured), which is GNU and not what the core's own check
    /// would print (04 §2).
    const OPTIONS_IN_ORDER: bool = true;
}

register_applet!(Truncate);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Truncate::manifest() {
            assert!(d.name.starts_with("truncate."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    /// The metadata the card's §1 asks for, as the registry will publish it.
    #[test]
    fn meta_is_the_cards() {
        let m = Truncate::META;
        assert_eq!(m.name, "truncate");
        assert_eq!(m.version, "0.1.0");
        assert_eq!(m.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(m.kind, AppletKind::Effect);
        assert_eq!(m.input, InputKind::None);
        assert!(m.bounded_memory);
        assert_eq!(m.platforms, PlatformSet::ALL);
        assert_eq!(m.outputs, &[PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            m.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let a = parse(&["-r", "ref", "-s", "+1", "f"]);
        for act in Truncate::actions(&a, &PlanCtx::default()) {
            assert!(
                Truncate::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = parse(&["-s", "5", "f"]);
        assert!(Truncate::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// `parse` on text arguments, the way the registry calls it: clap for the shape, then
    /// the typed view over the arguments as typed (`args::parse`).
    pub(crate) fn parse(argv: &[&str]) -> args::TruncateArgs {
        let argv: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = args::command()
            .try_get_matches_from(std::iter::once(OsString::from("truncate")).chain(argv.clone()))
            .unwrap_or_else(|e| panic!("{argv:?}: {}", e.render()));
        Truncate::parse(
            &m,
            &ParseCtx {
                prog: "truncate".into(),
                args: argv,
                ..Default::default()
            },
        )
        .expect("parse")
    }

    /// A run inside the process, which is what `testing::run` does in the process's own
    /// directory: only cases that write nothing are asked of it (`run::tests` owns the file
    /// system, in a scratch directory of its own).
    #[test]
    fn runs_in_process() {
        for (argv, want) in [(vec!["--version"], 0u8), (vec!["--help"], 0)] {
            let out = gvnix_applet_api::testing::run::<Truncate>(&argv, b"");
            assert_eq!(
                out.code,
                want,
                "stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                out.stdout.starts_with(if argv[0] == "--help" {
                    b"Usage: truncate" as &[u8]
                } else {
                    b"truncate (gvnix, GNU coreutils compatible) 9.4\n"
                }),
                "stdout: {}",
                String::from_utf8_lossy(&out.stdout)
            );
            assert_eq!(String::from_utf8_lossy(&out.stderr), "");
        }
        // No size and no reference: the reference's own usage error, exit 1, with the Try
        // line (measured; the card's §7 says 2 — NOTES.md).
        let out = gvnix_applet_api::testing::run::<Truncate>(&[], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "truncate: you must specify either ‘--size’ or ‘--reference’\n\
             Try 'truncate --help' for more information.\n"
        );
        assert_eq!(out.stdout, b"");
    }

    /// The opt-in itself, through the core: `args::tests` builds a cut `ParseCtx` by hand,
    /// which passes whatever `OPTIONS_IN_ORDER` says. This goes through the registry, so it
    /// fails if the constant is dropped: the size refusal is what the user sees, and the
    /// unknown option after it never reaches the message.
    #[test]
    fn option_values_reach_the_user_in_gnus_order() {
        for (argv, want) in [
            (vec!["-s", "abc", "-Q"], "Invalid number: ‘abc’"),
            (vec!["-s", "x", "--nope"], "Invalid number: ‘x’"),
            (vec!["-s", "%0", "-Q"], "division by zero"),
        ] {
            let out = gvnix_applet_api::testing::run::<Truncate>(&argv, b"");
            assert_eq!(
                String::from_utf8_lossy(&out.stderr),
                format!("truncate: {want}\n"),
                "{argv:?}: one line, no Try line"
            );
            assert_eq!(out.code, 1, "{argv:?}");
        }
        // A check GNU makes *after* its loop has no answer there: getopt's own error stands.
        let out = gvnix_applet_api::testing::run::<Truncate>(&["-r", "ref", "-s", "5", "-Q"], b"");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "truncate: invalid option -- 'Q'\nTry 'truncate --help' for more information.\n"
        );
        assert_eq!(out.code, 1);
    }
}
