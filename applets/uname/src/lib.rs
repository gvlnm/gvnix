//! `uname`: Print system information.
//!
//! Spec card: `docs/applets/uname.md`. Contract: `docs/04-linkage-contract.md`.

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

pub struct Uname;

impl AppletImpl for Uname {
    type Args = args::UnameArgs;

    const META: AppletMeta = AppletMeta {
        name: "uname",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet(1 | 2 | 4),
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

    /// GNU's line: the fields in the fixed order, blank separated (04 §9). The formatter
    /// is built from the arguments, because it prints the fields the flags select and not
    /// the extra ones a query made present (spec card §4.3).
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(text::UnameText::new(a)))
    }
}

register_applet!(Uname);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Uname::manifest() {
            assert!(d.name.starts_with("uname."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::matches_for(&[]);
        let a = Uname::parse(&m, &args::ctx_for(&[])).expect("parse");
        for act in Uname::actions(&a, &PlanCtx::default()) {
            assert!(
                Uname::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        for args in [
            &[][..],
            &["-a"][..],
            &["-mrs"][..],
            &["-p"][..],
            &["-i"][..],
            &["--help"][..],
        ] {
            let a = Uname::parse(&args::matches_for(args), &args::ctx_for(args)).expect("parse");
            assert!(
                Uname::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok(),
                "{args:?}"
            );
        }
    }

    /// Every in-scope flag, end to end in-process: the whole chain (option check, parse,
    /// describe, row, formatter) runs and prints one line.
    #[test]
    fn runs_in_process() {
        for args in [
            &[][..],
            &["-a"][..],
            &["-s"][..],
            &["-n"][..],
            &["-r"][..],
            &["-v"][..],
            &["-m"][..],
            &["-p"][..],
            &["-i"][..],
            &["-o"][..],
            &["-mrs"][..],
        ] {
            let out = gvnix_applet_api::testing::run::<Uname>(args, b"");
            assert_eq!(
                out.code,
                0,
                "{args:?}: stderr {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).lines().count(),
                1,
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stdout)
            );
        }
    }

    /// The row path and the text path are the same renderer (04 §9.1): `describe()` says
    /// rows, and the text is what our formatter prints.
    #[test]
    fn describes_rows_and_provides_a_formatter() {
        let a = Uname::parse(&args::matches_for(&["-a"]), &args::ctx_for(&["-a"])).expect("parse");
        let d = Uname::describe(&a, &[], &Requirements::default(), &PlanCtx::default())
            .expect("describe");
        assert_eq!(d.output, OutputKind::Rows);
        assert!(Uname::text_formatter(&a, &d.schema).is_some());
    }
}
