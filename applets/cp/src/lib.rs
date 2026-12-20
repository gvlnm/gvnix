//! `cp`: Copy files and directories.
//!
//! Spec card: `docs/applets/cp.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod paths;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Cp;

impl AppletImpl for Cp {
    type Args = args::CpArgs;

    const META: AppletMeta = AppletMeta {
        name: "cp",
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

    // api-0.80 (04 §2, "Value errors before a later getopt error"): `cp.c` checks option
    // values inside its option loop -- `--preserve`/`--no-preserve` through
    // `decode_preserve_arg`'s `XARGMATCH` (cp.c:915, called at 1078/1088), `--update`
    // (cp.c:1139), `--sparse` (cp.c:999), `--reflink` (cp.c:1007), and the second `-t`
    // (cp.c:1123-1125) -- so such an error is what the user sees, and the getopt error
    // at the later argument is never reached. `args::parse` splits its checks at the
    // same place; see NOTES.md, "In-loop and post-loop checks".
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

    /// The `-v` lines, exactly as GNU's `emit_verbose` and its two siblings print them
    /// (04 §9): `'src' -> 'dst'`, `removed 'dst'`, and — for a directory `--parents` made
    /// — the two names unquoted.
    fn text_formatter(_: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::CpText))
    }
}

register_applet!(Cp);

/// One in-process test run at a time — test-only, and no applet code takes it.
///
/// `Sys::umask` asks the kernel for the run's mask the only way there is: set it and read
/// the old value back (`libc::umask(0o022)` and restore, `crates/gvnix-sys/src/unix.rs`).
/// The mask belongs to the *process*, so while one run is asking, every other thread
/// creates its files under `0o022`. The mode tests in `run.rs` take their reference point
/// from a run of their own for exactly that reason ("not a value the test computes from
/// its own process mask"), and that holds only while no other run is in flight: measured
/// on this tip, `cargo test -p applet-cp --lib` failed one of `r_reproduces_a_tree_...`,
/// `no_preserve_mode_keeps_a_new_directorys_sticky_bit` and
/// `a_new_file_gets_the_source_mode_less_the_umask` in 2 of 12 runs, and none in 8 runs
/// with `--test-threads=1`. A real process runs one applet at a time, as GNU does.
#[cfg(test)]
pub(crate) static TEST_RUNS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Cp::manifest() {
            assert!(d.name.starts_with("cp."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for args in [
            &["s", "d"][..],
            &["-rfp", "s", "d"][..],
            &["-t", "dir", "s"][..],
        ] {
            let m = args::command()
                .try_get_matches_from(std::iter::once("cp").chain(args.iter().copied()))
                .unwrap();
            let a = Cp::parse(&m, &args::ctx_for(args)).expect("parse");
            for act in Cp::actions(&a, &PlanCtx::default()) {
                assert!(
                    Cp::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_valid_arguments() {
        let m = args::command()
            .try_get_matches_from(["cp", "-v", "s", "d"])
            .unwrap();
        let a = Cp::parse(&m, &args::ctx_for(&["-v", "s", "d"])).expect("parse");
        assert!(Cp::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// A copy with no arguments is `cp`'s own usage error, not a panic: exit 1, GNU's
    /// message, and no file touched.
    #[test]
    fn runs_in_process() {
        let _one_run_at_a_time = TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
        let out = gvnix_applet_api::testing::run::<Cp>(&["a"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "cp: missing destination file operand after 'a'\nTry 'cp --help' for more information.\n"
        );
    }

    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Cp::META.name, "cp");
        assert_eq!(Cp::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(Cp::META.kind, AppletKind::Effect);
        assert_eq!(Cp::META.input, InputKind::None);
        assert_eq!(Cp::META.platforms, PlatformSet::ALL);
        // `bounded_memory: true` is checked against the card by the gate itself
        // (`xtask/src/gate.rs`), and held to by the 1 GiB copy in the pipeline suite and by
        // `a_file_larger_than_the_chunk_comes_out_whole` in `run.rs`.
        assert!(Cp::META.inputs.is_empty());
        assert_eq!(Cp::META.outputs, [PortDef::OUT, PortDef::ERR]);
        assert_eq!(
            Cp::META.version,
            env!("CARGO_PKG_VERSION"),
            "G11: one version, from Cargo.toml"
        );
        assert_eq!(
            Cp::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
    }

    /// The opt-in itself, through the core: `args.rs` builds the cut by hand, so it passes
    /// whatever `OPTIONS_IN_ORDER` says. This runs the registry (`registry.rs:217-234`),
    /// so it fails if the constant is dropped: a value the reference's option loop checked
    /// must reach the user before the core's getopt message, and a check the reference runs
    /// after its loop must stay behind it.
    #[test]
    fn option_values_reach_the_user_in_gnus_order() {
        let _one_run_at_a_time = TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
        let run = |argv: &[&str]| -> (String, u8) {
            let o = gvnix_applet_api::testing::run::<Cp>(argv, b"");
            (String::from_utf8_lossy(&o.stderr[..]).to_string(), o.code)
        };
        // In the loop (cp.c:999, 1007, 1078/1088 via `decode_preserve_arg`, 1123-1125,
        // 1139): the bad value's own message, exactly as the goldens `cp-order-*` record
        // it from the reference.
        let want = concat!(
            "cp: invalid argument ‘bogus’ for ‘--update’\n",
            "Valid arguments are:\n",
            "  - ‘all’\n  - ‘none’\n  - ‘older’\n",
            "Try 'cp --help' for more information.\n",
        );
        let (err, code) = run(&["--update=bogus", "-Q"]);
        assert_eq!(err, want, "{err}");
        assert_eq!(code, 1, "{err}");
        // In the loop and fatal (cp.c:1123-1125): one line, no Try line.
        let (err, code) = run(&["-t", "d", "-t", "d2", "-Q"]);
        assert_eq!(err, "cp: multiple target directories specified\n", "{err}");
        assert_eq!(code, 1, "{err}");
        // After the loop (cp.c:1213-1214): the reference's loop accepted both, so the
        // core's message stands.
        let (err, code) = run(&["-l", "-s", "-Q"]);
        assert_eq!(
            err, "cp: invalid option -- 'Q'\nTry 'cp --help' for more information.\n",
            "{err}"
        );
        assert_eq!(code, 1, "{err}");
    }
}
