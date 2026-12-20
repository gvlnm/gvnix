//! `stty`: Show and change a terminal's settings: the kernel's line settings for it (echo, line editing, what Ctrl-C does, what Enter sends) and its window size. The command that gets a user going again when a program that crashed left the terminal in raw mode (`stty sane`, typed blind and ended with Ctrl-J), and that scripts use to read a password without echo (`old=$(stty -g); stty -echo; read p; stty "$old"`).
//!
//! Spec card: `docs/applets/stty.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod settings;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Stty;

impl AppletImpl for Stty {
    type Args = args::SttyArgs;

    const META: AppletMeta = AppletMeta {
        name: "stty",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "fresh",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet::LINUX,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::SttyArgs::parse(m, c)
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

register_applet!(Stty);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Stty::manifest() {
            assert!(d.name.starts_with("stty."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["stty"]);
        let a = Stty::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Stty::actions(&a, &PlanCtx::default()) {
            assert!(
                Stty::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["stty"]);
        let a = Stty::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Stty::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        // No terminal on stdin: GNU's not-a-terminal error, exit 1 (`stty.c:1402`).
        let out = gvnix_applet_api::testing::run::<Stty>(&[], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            // GNU's `quotef` quotes the device ASCII-style whatever the locale (stty.c:1704).
            b"stty: 'standard input': Inappropriate ioctl for device\n"
        );
    }

    #[test]
    fn help_and_version_print_and_exit_zero() {
        let h = gvnix_applet_api::testing::run::<Stty>(&["--help"], b"");
        assert_eq!(h.code, 0);
        assert!(String::from_utf8_lossy(&h.stdout).starts_with("Usage: stty"));
        // The core's version text, never a hand-written one (api-0.137, 08 §2).
        let v = gvnix_applet_api::testing::run::<Stty>(&["--version"], b"");
        assert_eq!(v.code, 0);
        assert_eq!(v.stdout, args::version_text().as_bytes());
    }

    #[test]
    fn set_and_show_on_a_pty() {
        use gvnix_applet_api::testing::Pty;
        let p = Pty::new();
        // `-echo`: icanon off on the pty.
        let out =
            gvnix_applet_api::testing::run_env::<Stty>(&["-F", p.path(), "-echo"], b"", &[p.env()]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // `-echo` clears ECHO (GNU's `echo` mode, stty.c:321), not ICANON.
        let echo = gvnix_applet_api::term::term_flag("echo").unwrap().1;
        assert_eq!(p.settings().lflag & echo, 0);
        // `-a` shows the deviation.
        let out =
            gvnix_applet_api::testing::run_env::<Stty>(&["-F", p.path(), "-a"], b"", &[p.env()]);
        assert_eq!(out.code, 0);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("-echo"), "{text}");
        // `-g` is stty-readable and round-trips.
        let out =
            gvnix_applet_api::testing::run_env::<Stty>(&["-F", p.path(), "-g"], b"", &[p.env()]);
        assert_eq!(out.code, 0);
        let save = String::from_utf8_lossy(&out.stdout);
        assert!(save.trim().contains(':'));
    }

    #[test]
    fn rows_and_cols_on_a_pty() {
        use gvnix_applet_api::testing::Pty;
        let p = Pty::new();
        let out = gvnix_applet_api::testing::run_env::<Stty>(
            &["-F", p.path(), "rows", "50", "cols", "100"],
            b"",
            &[p.env()],
        );
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(p.size(), (50, 100));
        // `size` prints it.
        let out =
            gvnix_applet_api::testing::run_env::<Stty>(&["-F", p.path(), "size"], b"", &[p.env()]);
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"50 100\n");
    }
}
