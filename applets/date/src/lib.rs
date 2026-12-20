//! `date`: Print or set the system date and time. **The canonical action example**:
//! `date` is Read, `date -s` is Admin.
//!
//! Spec card: `docs/applets/date.md`. Contract: `docs/04-linkage-contract.md`.
//!
//! The two hard parts of `date` are in the core, and using them is the whole design:
//! `gnu::parse_gnu_date_zoned` reads every `-d`/`-f`/`-s` string in the run's zone,
//! `gnu::format_gnu_time` is the gnulib `nstrftime` with GNU's flags and widths, and
//! `ctx.tz()` is the zone `TZ`, `TZDIR` and `/etc/localtime` give, read as glibc 2.39 reads
//! them (api-0.92), `-u` replacing it with UTC as date.c's `TZ=UTC0` does. What this applet
//! adds is GNU's own command line — the
//! option loop of date.c:420-503, its `argmatch` for the two `FMT` values, its
//! `adjust_resolution` for `%-N`, and its `[MMDDhhmm[[CC]YY][.ss]]` second usage line —
//! and the rows of `coreutils.date@1` that carry both the instant and its text.

mod actions;
mod args;
/// The byte↔text mapping a `+FORMAT` that is not valid UTF-8 needs (never lossy).
mod bytes;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
/// GNU's text for the rows of `coreutils.date@1` (04 §9).
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Date;

impl AppletImpl for Date {
    type Args = args::DateArgs;

    const META: AppletMeta = AppletMeta {
        name: "date",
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

    /// `-I[FMT]`'s optional value is the rest of its cluster (`-Iseconds`), as glibc's
    /// `I::` optstring says; the core rewrites such clusters only for the options listed
    /// here (api-0.45).
    const INLINE_SHORT_VALUES: &'static [char] = &['I'];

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

    /// One row of `coreutils.date@1` is one line of GNU's output, and its `text` field is
    /// already that line's bytes: the formatter writes them and ends the line (04 §9).
    /// `--help` and `--version` print text that is not a row, and keep passing through.
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        match a {
            args::DateArgs::Display(_) => None,
            _ => Some(Box::new(text::DateText::new())),
        }
    }

    /// GNU's `usage (EXIT_FAILURE)` is status 1, not 2: `error (0, 0, …)` followed by
    /// `usage (EXIT_FAILURE)` at date.c:512-550. Measured with
    /// `cargo xtask gnu-run date -- -q` (exit 1).
    const USAGE_EXIT: u8 = 1;
}

register_applet!(Date);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Date::manifest() {
            assert!(d.name.starts_with("date."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let a = args::parse(&args::matches_for(&[]), &args::ctx_for(&[])).expect("parse");
        for act in Date::actions(&a, &PlanCtx::default()) {
            assert!(
                Date::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let a = args::parse(&args::matches_for(&[]), &args::ctx_for(&[])).expect("parse");
        assert!(Date::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Date>(&["-u"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // The test clock is 2026-01-01T00:00:00Z (06 §2), and so is GNU's in the
        // reference container (faketime), which is what makes the goldens comparable.
        assert_eq!(out.stdout, b"Thu Jan  1 00:00:00 UTC 2026\n");
    }

    /// `AppletMeta` matches the spec card header (G0).
    #[test]
    fn meta_matches_the_spec_card() {
        let m = Date::META;
        assert_eq!(m.name, "date");
        assert_eq!(m.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(m.gnu_ref, "GNU coreutils 9.4");
        assert!(m.upstream.starts_with("uutils/coreutils@dc1efd89"));
        assert_eq!(m.kind, AppletKind::Source);
        assert_eq!(m.input, InputKind::None);
        assert_eq!(m.platforms, PlatformSet::ALL);
        assert!(m.bounded_memory);
        assert!(m.inputs.is_empty());
        assert_eq!(m.outputs.len(), 2);
    }
}
