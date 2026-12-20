//! `ln`: Make links between files.
//!
//! Spec card: `docs/applets/ln.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod pathsplit;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Ln;

impl AppletImpl for Ln {
    type Args = args::LnArgs;

    const META: AppletMeta = AppletMeta {
        name: "ln",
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

    // api-0.80 (04 §2, "Value errors before a later getopt error"): `ln.c` checks the
    // only valued option it has inside its option loop — the `while ((c = getopt_long
    // (…)) != -1)` of `ln.c:491-560`, `case 't':` at `ln.c:529-543`, whose first
    // statement refuses a second `-t` (`ln.c:530-531`) — so `ln -t d -t d2 -Q` must
    // report `multiple target directories specified`, not `invalid option -- 'Q'`.
    // `args::parse` splits its checks where the reference does; NOTES.md, "In-loop
    // and post-loop checks", is the list.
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

    /// The `-v` line (`text::LnText`); nothing else `ln` writes.
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::LnText::new(a)))
    }

    /// GNU `ln`'s `usage (EXIT_FAILURE)` is 1, not 2 (`ln.c:565-569, 574-579`); that is
    /// the trait's default, named here because the spec card asks for the check.
    const USAGE_EXIT: u8 = 1;
}

register_applet!(Ln);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Ln::manifest() {
            assert!(d.name.starts_with("ln."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    /// G8: every action `actions()` can return is in `manifest()`.
    #[test]
    fn every_emitted_action_is_in_the_manifest() {
        for argv in [
            &["a", "b"][..],
            &["-s", "a", "b"][..],
            &["-f", "a", "b"][..],
            &["-f", "-t", "d", "a", "b"][..],
            &["-T", "a", "b"][..],
            &["a"][..],
        ] {
            let a = args::parse(&args::matches_for(argv), &args::ctx_for(argv)).expect("parse");
            for act in Ln::actions(&a, &PlanCtx::default()) {
                assert!(
                    Ln::manifest().iter().any(|d| d.name == act.name),
                    "{} not in manifest ({argv:?})",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse(&args::matches_for(&["a", "b"]), &args::ctx_for(&["a", "b"]))
            .expect("parse");
        assert!(Ln::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    /// G0: `AppletMeta` is the spec card's header.
    #[test]
    fn meta_matches_the_spec_card_header() {
        assert_eq!(Ln::META.name, "ln");
        assert_eq!(Ln::META.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(
            Ln::META.upstream,
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(Ln::META.kind, AppletKind::Effect);
        assert_eq!(Ln::META.input, InputKind::None);
        assert_eq!(Ln::META.platforms, PlatformSet::ALL);
        // a `const` field would constant-fold, so read it through a reference
        let bounded = &Ln::META.bounded_memory;
        assert!(*bounded, "the card says bounded_memory: true");
        assert!(Ln::META.inputs.is_empty(), "the card lists no input ports");
        assert_eq!(Ln::META.outputs, [PortDef::OUT, PortDef::ERR]);
        // G11: one version, and it comes from Cargo.toml
        assert_eq!(Ln::META.version, env!("CARGO_PKG_VERSION"));
    }

    /// The core's usage path: no operands is GNU's message, exit 1 (not 2).
    #[test]
    fn no_operand_is_gnu_s_usage_error_with_exit_1() {
        let out = gvnix_applet_api::testing::run::<Ln>(&[], b"");
        assert_eq!(out.code, 1, "GNU's usage (EXIT_FAILURE) is 1");
        assert!(out.stdout.is_empty());
        assert_eq!(
            out.stderr,
            b"ln: missing file operand\nTry 'ln --help' for more information.\n"
        );
    }

    /// A run that makes a link writes nothing without `-v`; with it, the one line of
    /// spec card §7.1 (`'l' -> 'a'`), and the link itself is made either way.
    #[test]
    fn a_link_makes_no_output_without_verbose() {
        let dir = scratch("silent");
        std::fs::write(dir.join("a"), b"x").expect("write a");
        let a = dir.join("a");
        let l = dir.join("l");
        let out = gvnix_applet_api::testing::run::<Ln>(
            &["-s", a.to_str().expect("utf-8"), l.to_str().expect("utf-8")],
            b"",
        );
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        assert!(out.stdout.is_empty(), "GNU prints nothing without -v");
        assert_eq!(std::fs::read_link(&l).expect("l is a link"), a);
        let l2 = dir.join("l2");
        let out = gvnix_applet_api::testing::run::<Ln>(
            &[
                "-sv",
                a.to_str().expect("utf-8"),
                l2.to_str().expect("utf-8"),
            ],
            b"",
        );
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(
            String::from_utf8(out.stdout).unwrap_or_default(),
            format!(
                "'{}' -> '{}'\n",
                l2.to_str().expect("utf-8"),
                a.to_str().expect("utf-8")
            ),
            "the -v line of spec card §7.1",
        );
        assert_eq!(std::fs::read_link(&l2).expect("l2 is a link"), a);
    }

    /// A scratch directory, one per test (`cargo test` runs them in parallel), with a
    /// `Drop` guard: 08 §4 step 9.3 asks that a test which makes files removes them when
    /// it ends, pass or fail, so `xtask`'s `note: tests left N entries in TMPDIR (removed)`
    /// never names `ln` (`applets/rm/src/run.rs`'s `Scratch` is the model).
    struct Scratch(std::path::PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;
        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(tag: &str) -> Scratch {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("gvnix-ln-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("mkdir");
        Scratch(d)
    }
}
