//! `zip`: Put files into a zip archive, or change what is in one.
//!
//! The program is `gvnix_archive::zip`; this crate is its name, its actions and its end-to-end
//! tests.
//!
//! Spec card: `docs/applets/zip.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Zip;

impl AppletImpl for Zip {
    type Args = args::ZipArgs;

    const META: AppletMeta = AppletMeta {
        name: "zip",
        version: "0.1.0",
        gnu_ref: "n/a in the reference image: Info-ZIP zip 3.0 (Ubuntu 24.04, the host's), compared by hand",
        upstream: "fresh",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: false,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    const USAGE_EXIT: u8 = 16;
    const FAILURE_EXIT: u8 = 14;

    /// zip's own `--store` is `-0`.
    const CLAIMED_OPTIONS: &'static [&'static str] = &["store"];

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
}

register_applet!(Zip);

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;

    fn parsed(args: &[&str]) -> args::ZipArgs {
        let m = args::command()
            .try_get_matches_from(std::iter::once("zip").chain(args.iter().copied()))
            .expect("args");
        let c = ParseCtx {
            prog: "zip".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        Zip::parse(&m, &c).expect("parse")
    }

    fn actions(args: &[&str]) -> Vec<Action> {
        let v = Zip::actions(&parsed(args), &PlanCtx::default());
        for x in &v {
            assert!(
                Zip::manifest().iter().any(|d| d.name == x.name),
                "{}",
                x.name
            );
        }
        v
    }

    fn names(args: &[&str]) -> Vec<&'static str> {
        actions(args).iter().map(|x| x.name).collect()
    }

    #[test]
    fn actions_are_those_of_the_card() {
        // rows 1 to 3 of card §5
        assert_eq!(names(&["x", "a"]), ["zip.read", "zip.write"]);
        assert_eq!(names(&["-d", "x", "a"]), ["zip.read", "zip.write"]);
        assert_eq!(
            names(&["-m", "x", "a"]),
            ["zip.read", "zip.write", "zip.remove"]
        );
        assert!(names(&["-v"]).is_empty() && names(&["-h"]).is_empty());
        let p = |s: &str| Resource::Path(s.into());
        let v = actions(&["-m", "x", "a", "b", "-x@l"]);
        assert_eq!(v[0].resources, [p("x.zip"), p("a"), p("b"), p("l")]);
        assert_eq!(v[1].resources, [p("x.zip")]);
        assert_eq!(v[2].resources, [p("a"), p("b")]);
        // the names of -d are no files, and `-` is the input or the output
        assert_eq!(actions(&["-d", "x", "a"])[0].resources, [p("x.zip")]);
        let v = actions(&["-", "-"]);
        assert!(v[0].resources.is_empty() && v[1].resources.is_empty());
    }

    #[test]
    fn the_output_is_bytes() {
        let d = Zip::describe(
            &parsed(&["x", "a"]),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe");
        assert_eq!(&*d.schema.id.applet, "gvnix.text");
    }

    #[test]
    fn the_stage_input_is_a_member() {
        let r = testing::run::<Zip>(&["-q", "-", "-"], b"hello\n");
        assert_eq!(r.code, 0);
        assert!(r.stdout.starts_with(b"PK\x03\x04"));
        assert!(r.stdout.windows(6).any(|w| w == b"hello\n"));
    }

    #[test]
    fn statuses() {
        assert_eq!(testing::run::<Zip>(&["--nope"], b"").code, 16);
        assert_eq!(testing::run::<Zip>(&["-e", "-", "-"], b"").code, 16);
        assert_eq!(testing::run::<Zip>(&["-q", "-", "-@"], b"").code, 12);
    }
}
