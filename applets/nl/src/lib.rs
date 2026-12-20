//! `nl`: Number lines of files.
//!
//! Spec card: `docs/applets/nl.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
/// A POSIX basic regular expression, for `-b/-h/-f pBRE` (spec card §7.3).
mod bre;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Nl;

impl AppletImpl for Nl {
    type Args = args::NlArgs;

    const META: AppletMeta = AppletMeta {
        name: "nl",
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

    /// GNU `nl` uses `usage (EXIT_FAILURE)` — exit 1, not 2. Measured:
    /// `cargo xtask gnu-run nl -- --definitely-invalid` and `nl -x` both exit 1.
    const USAGE_EXIT: u8 = 1;

    /// 04 §2 (api-0.80): `nl.c` checks its option values *inside* the `getopt_long`
    /// loop (nl.c:492-576), so when the core's getopt check fails at an argument,
    /// the values before it are the user's error: `nl -w x -s` must say
    /// `invalid line number field width: ‘x’`, not `option requires an argument
    /// -- 's'`. `args::parse` answers that with `ctx.options_cut` set (NOTES.md,
    /// "In-loop and post-loop checks").
    const OPTIONS_IN_ORDER: bool = true;

    /// 04 §2 (api-0.81): `nl.c`'s switch also has `default: ok = false;` (nl.c:572-574),
    /// so its loop goes on after glibc's own option error and reports *every* bad option
    /// in order, one `Try` line after the loop (`nl -Q -W`, nl.c:578-579). The core then
    /// finds the getopt errors with `OptTable::check_all` and calls `parse()` with
    /// `options_cut` on what the loop read before each one and after the last, printing
    /// its own messages between ours — which needs `args::parse` to return its value
    /// errors as a whole `UsageError::chain` of `deferred`/`fatal` entries.
    const GETOPT_CONTINUES: bool = true;
}

register_applet!(Nl);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    /// G11, one version: `AppletMeta.version` is the package version, so a release bump
    /// cannot leave `--version`, `--gvnix-introspect` and CHANGELOG.md naming different
    /// numbers.
    #[test]
    fn the_version_is_the_packages() {
        assert_eq!(Nl::META.version, env!("CARGO_PKG_VERSION"));
        assert!(!Nl::META.version.is_empty());
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Nl::manifest() {
            assert!(d.name.starts_with("nl."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["nl"]);
        let a = Nl::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Nl::actions(&a, &PlanCtx::default()) {
            assert!(
                Nl::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["nl"]);
        let a = Nl::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Nl::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Nl>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The opt-ins themselves, through the core (`registry.rs:277-336`): the `args.rs`
    /// tests build the cut by hand, so they pass whatever `OPTIONS_IN_ORDER` and
    /// `GETOPT_CONTINUES` say. These go through the registry and fail if either constant
    /// is dropped: a value refused inside `nl.c`'s loop reaches the user where its loop
    /// reaches it — before a core getopt error, in place of it where the reference exits
    /// there, after it where the reference only sets `ok` (api-0.80, api-0.81).
    #[test]
    fn option_values_reach_the_user_in_gnus_order() {
        let run = |argv: &[&str]| -> (String, u8) {
            let o = gvnix_applet_api::testing::run::<Nl>(argv, b"");
            (String::from_utf8_lossy(&o.stderr[..]).to_string(), o.code)
        };
        // In the loop and fatal there (nl.c:542-544, 523-525, 528-530, 535-537 →        // lib/xdectoint.c:70; a `pBRE` that does not compile: nl.c:268 from nl.c:499, 507,
        // 515): the reference exits at once, so its one line is all the user gets — no
        // `Try` line, and nothing about the option the core's check failed on (the
        // `nl -w x -s` case of 04 §2).
        for (argv, want) in [
            (
                vec!["-w", "x", "-s"],
                "nl: invalid line number field width: ‘x’\n",
            ),
            (
                vec!["-v", "x", "-Q"],
                "nl: invalid starting line number: ‘x’\n",
            ),
            (vec!["-bp[", "--bogus"], "nl: Invalid regular expression\n"),
            // a fatal check *after* a print-and-continue one (nl.c:501-503, then nl.c-
            // 542-544): both lines in that order, still no `Try` line
            (
                vec!["-b", "x", "-w", "0"],
                concat!(
                    "nl: invalid body numbering style: ‘x’\n",
                    "nl: invalid line number field width: ‘0’: Numerical result out of range\n",
                ),
            ),
        ] {
            let (err, code) = run(&argv);
            assert_eq!(err, want, "{argv:?}: in GNU's order, no Try line");
            assert_eq!(code, 1, "{argv:?}");
        }
        // In the loop but print-and-continue (nl.c:501-503, 509-511, 517-519, 553-556) and
        // a loop that goes on after glibc's own error (`default: ok = false;`, nl.c:572-
        // 574): every message in the order the loop met it, then the one `Try` line nl.c-
        // 578-579 prints — the reference's lines exactly (all three shapes measured).
        for (argv, want) in [
            // a deferred value error, then the getopt error it was read before
            (
                vec!["-b", "x", "-s"],
                concat!(
                    "nl: invalid body numbering style: ‘x’\n",
                    "nl: option requires an argument -- 's'\n",
                    "Try 'nl --help' for more information.\n",
                ),
            ),
            (
                vec!["-b", "x", "-Q"],
                concat!(
                    "nl: invalid body numbering style: ‘x’\n",
                    "nl: invalid option -- 'Q'\n",
                    "Try 'nl --help' for more information.\n",
                ),
            ),
            // every getopt error of the loop, in order, one `Try` line
            (
                vec!["-Q", "-W"],
                concat!(
                    "nl: invalid option -- 'Q'\n",
                    "nl: invalid option -- 'W'\n",
                    "Try 'nl --help' for more information.\n",
                ),
            ),
            // a bad character inside a cluster: glibc skips it and reads the rest of it
            (
                vec!["-pQb", "x"],
                concat!(
                    "nl: invalid option -- 'Q'\n",
                    "nl: invalid body numbering style: ‘x’\n",
                    "Try 'nl --help' for more information.\n",
                ),
            ),
            // two of the applet's own, with no getopt error at all
            (
                vec!["-b", "x", "-n", "y"],
                concat!(
                    "nl: invalid body numbering style: ‘x’\n",
                    "nl: invalid line numbering format: ‘y’\n",
                    "Try 'nl --help' for more information.\n",
                ),
            ),
            // the getopt error first, then the applet's value error behind it
            (
                vec!["-Q", "-b", "x"],
                concat!(
                    "nl: invalid option -- 'Q'\n",
                    "nl: invalid body numbering style: ‘x’\n",
                    "Try 'nl --help' for more information.\n",
                ),
            ),
            // a fatal value error behind a getopt error ends the loop there (nl.c:542-
            // 544): no `Try` line
            (
                vec!["-Q", "-w", "x"],
                concat!(
                    "nl: invalid option -- 'Q'\n",
                    "nl: invalid line number field width: ‘x’\n",
                ),
            ),
        ] {
            let (err, code) = run(&argv);
            assert_eq!(err, want, "{argv:?}");
            assert_eq!(code, 1, "{argv:?}");
        }
        // A `--help`/`--version` after them: glibc's loop reaches it, prints the text on
        // stdout and exits 0; what it printed while reading the options goes to stderr
        // first (`ParseFailure::DisplayAfter`, api-0.81). The text is ours (NOTES.md,
        // "Deliberate deviations" 1).
        for (argv, want, text) in [
            (
                vec!["-b", "x", "--help"],
                "nl: invalid body numbering style: ‘x’\n",
                "Number lines of files.\n\nUsage: nl",
            ),
            (
                vec!["-Q", "--help"],
                "nl: invalid option -- 'Q'\n",
                "Number lines of files.",
            ),
            (
                vec!["-Q", "-b", "x", "--version"],
                concat!(
                    "nl: invalid option -- 'Q'\n",
                    "nl: invalid body numbering style: ‘x’\n",
                ),
                "nl (gvnix, GNU coreutils compatible) 9.4\n",
            ),
        ] {
            let o = gvnix_applet_api::testing::run::<Nl>(&argv, b"");
            let err = String::from_utf8_lossy(&o.stderr[..]).to_string();
            assert_eq!(err, want, "{argv:?}: the messages, in GNU's order");
            assert_eq!(o.code, 0, "{argv:?}: the reference exits 0 there");
            let out = String::from_utf8_lossy(&o.stdout[..]);
            assert!(out.starts_with(text), "{argv:?}: then the text, on stdout");
            assert!(
                out.len() > 100,
                "{argv:?}: a real help/version text, not one line"
            );
        }
    }

    /// A `-bp` line the matcher cannot answer inside its bounds stops the run the way the
    /// line-number overflow does: what has been written is written, `nl.c`'s own message
    /// for a failed `re_search`, exit 1 (../NOTES.md, "Styles and POSIX BRE"). The golden
    /// case `nl-err-regex-search-budget` is the same run end to end.
    #[test]
    fn a_search_out_of_bounds_reports_the_reference_error() {
        let pattern = format!(
            "^{}{}$",
            r"\(.*\)".repeat(8),
            (1..=8).map(|k| format!("\\{k}")).collect::<String>()
        );
        let out = gvnix_applet_api::testing::run::<Nl>(
            &[&format!("-bp{pattern}")],
            b"first line\naaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
        );
        assert_eq!(
            out.code,
            1,
            "stdout: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "       first line\n",
            "the line before the bad one is printed"
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "nl: error in regular expression search\n"
        );
    }
}
