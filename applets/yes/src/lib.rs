//! `yes`: Repeatedly output a line with all the STRING arguments separated by spaces, or `y`, until the output is closed. Its use is in pipelines (`yes | cmd`), so stopping cleanly when the consumer stops is the point.
//!
//! Spec card: `docs/applets/yes.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

/// How many bytes of the repeated line `run()` hands over at a time. Upstream's portable
/// value (`src/uu/yes/src/yes.rs`: `const BUF_SIZE: usize = 16 * 1024`); its Linux one is the
/// pipe's size (`MAX_ROOTLESS_PIPE_SIZE`), which gvnix cannot set here because the core owns
/// the writer, and a 128 MiB block would break `bounded_memory` (04 §5, G7.3).
pub(crate) const BUF_SIZE: usize = 16 * 1024;

pub struct Yes;

impl AppletImpl for Yes {
    type Args = args::YesArgs;

    const META: AppletMeta = AppletMeta {
        name: "yes",
        version: "0.1.0",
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

    /// 04 §5: the line repeats forever, so nothing may wait for the output to end. Only the
    /// `--help`/`--version` texts, which glibc prints and leaves, are a finite output.
    fn unbounded(a: &Self::Args) -> bool {
        a.display().is_none()
    }
}

register_applet!(Yes);

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §2: a source, no input port, `out` and `err` only, every platform, and a
    /// fixed amount of memory whatever it prints (`BUF_SIZE` of it, in `run.rs`).
    #[test]
    fn meta_is_what_the_spec_card_declares() {
        let m = Yes::META;
        assert_eq!(m.name, "yes");
        assert_eq!(m.kind, AppletKind::Source);
        assert_eq!(m.input, InputKind::None);
        assert_eq!(m.platforms, PlatformSet::ALL);
        assert!(m.bounded_memory, "one buffer, refilled: §2");
        assert!(m.inputs.is_empty(), "a source reads no port");
        assert_eq!(m.outputs, &[PortDef::OUT, PortDef::ERR]);
        assert_eq!(m.gnu_ref, "GNU coreutils 9.4");
    }

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    /// G11: the two options GNU has, each documented, and nothing else.
    #[test]
    fn command_declares_only_help_and_version() {
        let c = args::command();
        let longs: Vec<String> = c
            .get_arguments()
            .filter(|a| !a.is_positional())
            .filter_map(|a| a.get_long().map(str::to_string))
            .collect();
        assert_eq!(longs, vec!["help", "version"], "spec card §3");
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Yes::manifest() {
            assert!(d.name.starts_with("yes."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let a = args::YesArgs::parse_of(&[]);
        for act in Yes::actions(&a, &PlanCtx::default()) {
            assert!(
                Yes::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::YesArgs::parse_of(&[]);
        assert!(Yes::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// 04 §5: the output never ends with these arguments, so the core refuses a whole-input
    /// operation in the stage's `--sql`. The two that print one text and leave are the
    /// exception.
    #[test]
    fn the_line_is_unbounded_the_texts_are_not() {
        for a in [&[][..], &["a", "b"][..], &[""][..], &["--", "-n"][..]] {
            assert!(Yes::unbounded(&args::YesArgs::parse_of(a)), "{a:?}");
        }
        for a in [&["--help"][..], &["--version"][..]] {
            assert!(!Yes::unbounded(&args::YesArgs::parse_of(a)), "{a:?}");
        }
    }

    /// The repeating run itself is bounded by a test of its own output, which the in-process
    /// harness cannot do for `yes` (see `run::tests::drive`); this is the one invocation that
    /// ends by itself.
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Yes>(&["--help"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
