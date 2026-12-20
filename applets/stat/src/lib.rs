//! `stat`: Display file or file-system status.
//!
//! Spec card: `docs/applets/stat.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod quote;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Stat;

impl AppletImpl for Stat {
    type Args = args::StatArgs;

    const META: AppletMeta = AppletMeta {
        name: "stat",
        version: env!("CARGO_PKG_VERSION"),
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

    /// Every mode but `-f` is rows, and GNU's text is this formatter's (`docs/04 §9`).
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::StatText::new(a)))
    }
}

register_applet!(Stat);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Stat::manifest() {
            assert!(d.name.starts_with("stat."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["stat", "f"]);
        let a = Stat::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Stat::actions(&a, &PlanCtx::default()) {
            assert!(
                Stat::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["stat", "f"]);
        let a = Stat::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Stat::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    fn run(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<Stat>(args, b"")
    }

    /// The default multi-line format, card §7 pitfall 1. `/` always exists on the
    /// platforms the tests run on; its numbers are the machine's, so its shape is checked.
    #[test]
    fn the_default_format_has_gnus_lines() {
        let out = run(&["/"]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).expect("utf-8 output");
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(lines[0], "  File: /");
        assert!(lines[1].starts_with("  Size: "), "{}", lines[1]);
        assert!(lines[1].contains("\tBlocks: "), "{}", lines[1]);
        assert!(lines[1].contains(" IO Block: "), "{}", lines[1]);
        assert!(lines[1].ends_with(" directory"), "{}", lines[1]);
        assert!(lines[2].starts_with("Device: "), "{}", lines[2]);
        assert!(lines[2].contains("\tInode: "), "{}", lines[2]);
        assert!(lines[2].contains("  Links: "), "{}", lines[2]);
        assert!(!lines[2].contains("Device type:"), "a directory has none");
        assert!(lines[3].starts_with("Access: ("), "{}", lines[3]);
        assert!(lines[3].contains(")  Uid: ("), "{}", lines[3]);
        assert!(lines[3].contains(")   Gid: ("), "{}", lines[3]);
        for (i, word) in [(4, "Access: "), (5, "Modify: "), (6, "Change: ")] {
            assert!(lines[i].starts_with(word), "{}", lines[i]);
            assert!(lines[i].contains('.'), "a nanosecond clock: {}", lines[i]);
            assert!(lines[i].contains(" +"), "the zone: {}", lines[i]);
        }
        assert!(lines[7].starts_with(" Birth: "), "{}", lines[7]);
        assert_eq!(lines[8], "", "one trailing newline: {text:?}");
    }

    /// The second built-in format: a block or character device gets the `Device type:`
    /// line, which is why `rdev` is a field.
    #[test]
    fn a_device_gets_the_device_type_line() {
        let out = run(&["/dev/null"]);
        assert_eq!(out.code, 0);
        let text = String::from_utf8(out.stdout).expect("utf-8");
        let lines: Vec<&str> = text.split('\n').collect();
        assert!(
            lines[1].ends_with(" character special file"),
            "{}",
            lines[1]
        );
        assert!(lines[2].starts_with("Device: "), "{}", lines[2]);
        assert!(lines[2].contains("\tInode: "), "{}", lines[2]);
        assert!(lines[2].contains("Device type: 1,3"), "{}", lines[2]);
    }

    /// Card §7 pitfall 4: the `-t` field order is fixed.
    #[test]
    fn terse_prints_the_fixed_field_order() {
        let out = run(&["-t", "/"]);
        assert_eq!(out.code, 0);
        let text = String::from_utf8(out.stdout).expect("utf-8");
        assert_eq!(text.lines().count(), 1);
        assert_eq!(text.trim_end().split(' ').count(), 16, "{text}");
        assert!(text.starts_with("/ "), "{text}");
    }

    #[test]
    fn a_format_prints_only_what_it_names() {
        let out = run(&["-c", "%n %F", "/"]);
        let text = String::from_utf8(out.stdout).expect("utf-8");
        assert_eq!(text, "/ directory\n");
        // `--printf` keeps the newline out and the name raw
        let out = run(&["--printf", "%n|", "/"]);
        assert_eq!(out.stdout, b"/|");
        // `-t` and a format: the format wins (measured GNU: `stat -c '%n' -t f`)
        let out = run(&["-c", "%n", "-t", "/"]);
        assert_eq!(out.stdout, b"/\n");
    }

    #[test]
    fn a_missing_operand_is_reported_and_the_run_continues() {
        let out = run(&["nope", "/"]);
        assert_eq!(out.code, 1);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("cannot statx 'nope': No such file or directory"),
            "{err}"
        );
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("  File: /\n"), "{text}");
    }

    /// `--help`/`--version` are answered from inside GNU's option loop (stat.c:1944-1946):
    /// nothing else of the command line is looked at — not an operand, not an unknown
    /// option after them, not an out-of-scope directive — and no file is read. The text is
    /// gvnix's (as in `uname`, `cat`); G11 asks that every in-scope option of the card §2
    /// is listed.
    #[test]
    fn help_and_version_print_gvnix_text_and_end_the_run() {
        let out = run(&["--help"]);
        assert_eq!(out.code, 0);
        assert_eq!(out.stderr, b"");
        let h = String::from_utf8_lossy(&out.stdout);
        assert!(h.contains("Usage: stat [OPTION]... FILE..."), "{h}");
        for row in [
            "-L, --dereference",
            "-f, --file-system",
            "--format",
            "--printf",
            "-t, --terse",
            "--cached",
            "--help",
            "--version",
        ] {
            assert!(h.contains(row), "the help does not list `{row}`:\n{h}");
        }

        let out = run(&["--version"]);
        assert_eq!(out.code, 0);
        assert!(
            String::from_utf8_lossy(&out.stdout).starts_with(&String::from(
                "stat (gvnix, GNU coreutils compatible) 9.4\n"
            )),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );

        for argv in [
            vec!["f", "--help", "--bogus"],
            vec!["--help", "nope"],
            vec!["-c", "%C", "--help", "f"],
            vec!["--cached", "never", "--version", "f"],
        ] {
            let out = run(&argv);
            assert_eq!(
                out.code,
                0,
                "{argv:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let want = if argv.contains(&"--version") {
                "stat (gvnix, GNU coreutils compatible) 9.4\n"
            } else {
                "Usage: stat"
            };
            assert!(
                String::from_utf8_lossy(&out.stdout).contains(want),
                "{argv:?}"
            );
        }
    }

    /// GNU stat.c:1272-1277.
    #[test]
    fn dash_is_not_a_file_system() {
        let out = run(&["-f", "-"]);
        assert_eq!(out.code, 1);
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("using '-' to denote standard input does not work in file system mode")
        );
    }

    #[test]
    fn a_bad_directive_prints_the_text_before_it() {
        let out = run(&["-c", "a%-", "/"]);
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"a");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("‘%-’: invalid directive"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn file_system_mode_prints_gnus_block() {
        let out = run(&["-f", "/"]);
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8(out.stdout).expect("utf-8");
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(lines[0], "  File: \"/\"");
        assert!(lines[1].starts_with("    ID: "), "{}", lines[1]);
        assert!(lines[1].contains(" Namelen: "), "{}", lines[1]);
        assert!(lines[1].contains(" Type: "), "{}", lines[1]);
        // the three values the core could not carry before api-0.65 are the file system's
        // own now, not the zeroes and the mount table's name this branch printed
        // (measured on `/`: GNU `ID: 85ba4feb18ffb119 Namelen: 255 Type: ext2/ext3`)
        assert!(
            !lines[1].contains("ID: 0 ") && !lines[1].ends_with("ID: 0"),
            "{}",
            lines[1]
        );
        assert!(lines[2].starts_with("Block size: "), "{}", lines[2]);
        assert!(
            lines[2].contains(" Fundamental block size: "),
            "{}",
            lines[2]
        );
        assert!(lines[3].starts_with("Blocks: Total: "), "{}", lines[3]);
        assert!(lines[3].contains(" Free: ") && lines[3].contains(" Available: "));
        assert!(lines[4].starts_with("Inodes: Total: "), "{}", lines[4]);
    }

    /// Card §4.0: with `-f` the fields are the file system's own, not the zeroes and the
    /// mount table's name this branch printed before api-0.65. Pinned on procfs, whose
    /// answers are the same here, in the reference container and in the CI container
    /// (`stat -f -c '%l %t %T %s %S %b %f %a %c %d' /proc` -> `255 9fa0 proc 4096 4096
    /// 0 0 0 0 0` on both, measured twice). Only `%i`, the file system's id, is the
    /// machine's: the golden case `stat-jsonl-fs` leaves it out for that reason, and
    /// `tests/gnu-diff.yaml` compares it exactly on one file system.
    #[test]
    fn the_file_system_fields_are_the_file_systems_own() {
        let out = run(&["-f", "-c", "%l %t %T %s %S %b %f %a %c %d", "/proc"]);
        assert_eq!(
            out.stdout,
            b"255 9fa0 proc 4096 4096 0 0 0 0 0\n",
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        // `%T` comes from the magic, so it is GNU's name for THIS file system's magic
        // and never the mount table's spelling: measured here, `-f -c '%T %t' /` answers
        // `ext2/ext3 ef53`.
        let out = run(&["-f", "-c", "%T %t", "/"]);
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        let printed = String::from_utf8(out.stdout).expect("utf-8");
        let text = printed.trim_end();
        assert!(!text.is_empty(), "the type name is not empty: {text}");
        assert!(
            !text.starts_with("unknown"),
            "not the mount table's: {text}"
        );
        if text.contains("ef53") {
            assert!(
                text.starts_with("ext2/ext3 "),
                "`/` is ext4, so GNU's human_fstype says ext2/ext3: {text}"
            );
        }
    }
}
