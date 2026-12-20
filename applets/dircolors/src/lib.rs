//! `dircolors`: print the shell commands that set `LS_COLORS`, from GNU's built-in
//! database or from a config file operand.
//!
//! Spec card: `docs/applets/dircolors.md`. Contract: `docs/04-linkage-contract.md`.
//! The built-in database (`src/gnu_db.txt`) and the `--help` text (`src/gnu_help.txt`)
//! are recorded from GNU coreutils 9.4; the parser (`src/parse.rs`) is derived from its
//! `src/dircolors.c` (GPL-3.0-or-later, header on the file), the TERM matcher
//! (`src/glob.rs`) is an iterative backtracker of `fnmatch` semantics, and `--version`
//! prints gvnix's own text (08 §2). `UPSTREAM.md` records where uutils differs and
//! which behaviour the reference container picked.

mod actions;
mod args;
/// The TERM/COLORTERM glob matcher: an iterative backtracker, `fnmatch` semantics.
mod glob;
/// GNU's `parse_line`/`dc_parse_stream`, on bytes.
mod parse;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
/// The text rendering: the shell prefix/suffix, the entry escaping, the display lines.
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Dircolors;

impl AppletImpl for Dircolors {
    type Args = args::DircolorsArgs;

    const META: AppletMeta = AppletMeta {
        name: "dircolors",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        // Lines are read lazily, diagnostics go out as their line is read, and the
        // applied entries live in one `key=value` blob with spans (as GNU's single
        // growing `LS_COLORS` string does), so a large config costs what GNU's does —
        // the entry growth is GNU's own, and only that.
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

    /// The text rendering (04 §9): the shell prefix/suffix and entry escaping in shell
    /// syntax, the escaped display lines under `--print-ls-colors`.
    fn text_formatter(
        a: &Self::Args,
        _s: &Arc<Schema>,
    ) -> Option<Box<dyn gvnix_applet_api::TextFormatter>> {
        // `-p` prints raw database bytes and `--print-ls-colors`/help/version have no
        // rows: no text rendering in those modes.
        if a.print_database || a.display.is_some() {
            return None;
        }
        Some(Box::new(text::DircolorsText::new(a)))
    }
}

register_applet!(Dircolors);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Dircolors::manifest() {
            assert!(d.name.starts_with("dircolors."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let a = args::parse_of(&[]);
        for act in Dircolors::actions(&a, &PlanCtx::default()) {
            assert!(
                Dircolors::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse_of(&["-b"]);
        assert!(
            Dircolors::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok()
        );
    }

    /// The whole run in-process: the built-in database with a matching `TERM`, in
    /// Bourne syntax.
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run_env::<Dircolors>(
            &["-b"],
            b"",
            &[("SHELL", "/bin/bash"), ("TERM", "xterm-256color")],
        );
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.starts_with("LS_COLORS='"), "{}", text);
        assert!(text.ends_with("';\nexport LS_COLORS\n"), "{}", text);
    }

    /// `--help` prints GNU's text verbatim and `--version` gvnix's own (08 §2: the
    /// licence line is gvnix's and the text never claims to be GNU's), both exit 0.
    #[test]
    fn help_and_version_exit_zero_with_their_texts() {
        let out = gvnix_applet_api::testing::run::<Dircolors>(&["--help"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, include_str!("gnu_help.txt").as_bytes());
        assert!(out.stderr.is_empty());

        let out = gvnix_applet_api::testing::run::<Dircolors>(&["--version"], b"");
        assert_eq!(out.code, 0);
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            text.starts_with("dircolors (gvnix, GNU coreutils compatible) 9.4\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>."
            ),
            "{text}"
        );
        assert!(!text.contains("GNU coreutils)"), "not GNU's text: {text}");
        assert!(out.stderr.is_empty());
    }

    /// `-p` prints the built-in database verbatim (spec card §8 `dircolors-print-db`).
    #[test]
    fn print_database_is_the_verbatim_db() {
        let out = gvnix_applet_api::testing::run::<Dircolors>(&["-p"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, run::GNU_DB);
    }
}
