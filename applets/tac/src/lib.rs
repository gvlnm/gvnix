//! `tac` — concatenate and print files in reverse.
//!
//! Spec card: `docs/applets/tac.md`. Contract: `docs/04-linkage-contract.md`. The module
//! split is `docs/08-qwen-applet-playbook.md` §4: `args.rs` GNU's option table, `run.rs`
//! the reference's reverse walk, `plan.rs`/`schema.rs` the contract's rows, `text.rs` the
//! text rendering the separator makes the applet own, `upstream/` the copied scan,
//! `platform/` the one OS call.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Tac;

impl AppletImpl for Tac {
    type Args = args::TacArgs;

    const META: AppletMeta = AppletMeta {
        name: "tac",
        version: "0.1.1",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        // False: a run holds at most a block plus the record being cut — a regular file is
        // walked from its end in blocks, a pipe spooled to a temporary file first (`run`) —
        // so only a single record longer than the read buffer grows memory, held whole to be
        // reversed as GNU's does (the card's `bounded_memory` row; NOTES.md "Memory").
        bounded_memory: false,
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

    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        // The rows carry the records without their separators, so wherever a row becomes
        // text the separator has to go back on the side the input had it (04 §9). The
        // core's default ends a text row with `\\n`, which is right only for the default
        // separator without `-b`; the formatter is that same rule for every case, so the
        // byte path in `run` and the row path cannot drift apart.
        Some(Box::new(text::Rows::new(a.separator(), a.before)))
    }
}

register_applet!(Tac);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn meta_names_the_real_command_and_the_card_s_answers() {
        let m = <Tac as AppletImpl>::META;
        assert_eq!(m.name, "tac");
        assert_eq!(m.gnu_ref, "GNU coreutils 9.4");
        assert_eq!(m.kind, AppletKind::Transform);
        assert_eq!(m.input, InputKind::Either);
        assert_eq!(m.platforms, PlatformSet::ALL);
        // The card's §2: records are reversed from the end of the input.
        assert!(!m.bounded_memory);
        assert_eq!(
            m.inputs.iter().map(|p| p.name).collect::<Vec<_>>(),
            vec!["in"]
        );
        assert_eq!(
            m.outputs.iter().map(|p| p.name).collect::<Vec<_>>(),
            vec!["out", "err"]
        );
    }

    #[test]
    fn help_lists_every_option_in_our_scope() {
        // 08 §2: an in-scope flag missing from `--help` is a G11 failure. `-r` is listed
        // although `parse` refuses it (step 1), because the reference lists it.
        let h = args::help_text();
        for flag in [
            "-b, --before",
            "-r, --regex",
            "-s, --separator",
            "--help",
            "--version",
        ] {
            assert!(h.contains(flag), "missing from --help:\n{h}");
        }
        assert!(h.starts_with("Usage: tac "), "usage line:\n{h}");
        // Card §3 (out of scope) is empty for tac: no other option may be advertised.
        let shorts: Vec<&str> = h
            .lines()
            .filter_map(|l| l.trim_start().strip_prefix("-"))
            .filter_map(|l| l.split([',', ' ', '=']).next())
            .filter(|w| w.chars().count() == 1)
            .collect();
        assert_eq!(shorts, ["b", "r", "s"], "{h}");
        // What the command does, in the reference's words (its description line).
        assert!(h.contains("last record first"), "description:\n{h}");
    }

    #[test]
    fn version_is_the_applet_s_own_text() {
        let v = args::version_text();
        assert!(
            v.starts_with("tac (gvnix, GNU coreutils compatible) 9.4\n"),
            "{v}"
        );
        assert!(v.contains("GNU coreutils 9.4"), "{v}");
    }

    #[test]
    fn a_text_formatter_is_declared_for_every_argument_set() {
        // 04 §9: the rows carry no separator, so the formatter must put it back — for the
        // default separator too, which is the same rule the core's default applies.
        for argv in [
            &[][..],
            &["-b"][..],
            &["-s", ","][..],
            &["-b", "-s", ""][..],
            &["a.txt"][..],
        ] {
            let a = args::parse(&args::matches_for(argv), &args::ctx_for(argv)).expect("parses");
            let s = schema::schema().expect("schema");
            assert!(
                <Tac as AppletImpl>::text_formatter(&a, &s).is_some(),
                "{argv:?}"
            );
        }
    }

    #[test]
    fn the_describe_answer_is_the_card_s() {
        // §4.1, §4.2, §4.3 through the trait surface the core calls.
        let a = args::parse(
            &args::matches_for(&["-b", "-s", ","]),
            &args::ctx_for(&["-b", "-s", ","]),
        )
        .unwrap();
        let d = <Tac as AppletImpl>::describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describes");
        assert_eq!(d.schema.id.applet, "gvnix.text");
        assert_eq!(d.schema.present_names(), vec!["line"]);
        assert_eq!(d.lowering, PlanFragment::Opaque);
        assert_eq!(d.supports, Supports::default());
        assert_eq!(d.output, OutputKind::Rows);
    }

    #[test]
    fn usage_errors_exit_1_like_the_reference_s() {
        // `tac.c:146` + `usage (EXIT_FAILURE)`: a bad option is status 1, and the
        // reference's `error (EXIT_FAILURE, ...)` for `-r` without support is gvnix's
        // unsupported-option message. No option of tac's exits 2 on a usage error.
        assert_eq!(<Tac as AppletImpl>::USAGE_EXIT, 1);
    }
}
