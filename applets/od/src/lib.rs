//! `od`: Dump files in octal, hexadecimal, decimal, floating point or characters, with offsets. Reads the concatenation of its operands (stdin for none or `-`) through the stage's inputs, streams (memory bounded by `-w` × the number of types), and matches GNU byte for byte, including the `*` lines for repeated blocks.
//!
//! Spec card: `docs/applets/od.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod bignum;
mod numbers;
mod odfmt;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Od;

impl AppletImpl for Od {
    type Args = args::OdArgs;

    const META: AppletMeta = AppletMeta {
        name: "od",
        version: "0.1.1",
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// `-S` and `-w` take their value glued to the letter (`-S3`): the core rewrites
    /// those clusters to `-S=3` for clap (registry.rs:324); GNU never takes the next
    /// token as their value (measured: `od -w 32 f` reads `32` as a file).
    const INLINE_SHORT_VALUES: &'static [char] = &['S', 'w'];

    /// The option walk reports value errors in GNU's order (`OPTIONS_IN_ORDER`): a `-t`
    /// error before a later getopt error (measured: `-tq1 -Q` prints the `-t` error
    /// first), and each error prints where it occurs (the walk stops at it).
    const OPTIONS_IN_ORDER: bool = true;

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
    }

    fn text_formatter(_a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        // od's text is exactly its rows' `line` fields (spec card §4): the rows path and
        // the bytes path agree byte for byte (04 §9.1).
        Some(Box::new(crate::text::OdText))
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

register_applet!(Od);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Od::manifest() {
            assert!(d.name.starts_with("od."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["od"]);
        let a = Od::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Od::actions(&a, &PlanCtx::default()) {
            assert!(
                Od::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["od"]);
        let a = Od::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Od::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Od>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
