//! `tar`: Put files into one archive, list it, unpack it.
//!
//! The program is `gvnix_archive::tar`; this crate is its name, its actions and its end-to-end
//! tests.
//!
//! Spec card: `docs/applets/tar.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Tar;

impl AppletImpl for Tar {
    type Args = args::TarArgs;

    const META: AppletMeta = AppletMeta {
        name: "tar",
        version: "0.1.0",
        gnu_ref: "GNU tar 1.35",
        upstream: "fresh",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// argp's: an option that does not exist.
    const USAGE_EXIT: u8 = 64;
    const FAILURE_EXIT: u8 = 2;

    /// tar's value errors come from inside its option loop.
    const OPTIONS_IN_ORDER: bool = true;

    fn usage_hint() -> Option<String> {
        Some(gvnix_archive::tar::usage_hint())
    }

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

    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        gvnix_archive::tar::formatter(a)
    }
}

register_applet!(Tar);

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;

    /// Made by GNU tar 1.35.
    const ARCHIVE: &[u8] = include_bytes!("../tests/fixtures/tar/gnu.tar");

    fn parsed(args: &[&str]) -> args::TarArgs {
        let m = args::command()
            .try_get_matches_from(std::iter::once("tar").chain(args.iter().copied()))
            .expect("args");
        let c = ParseCtx {
            prog: "tar".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        Tar::parse(&m, &c).expect("parse")
    }

    fn names(args: &[&str]) -> Vec<&'static str> {
        let v = Tar::actions(&parsed(args), &PlanCtx::default());
        for x in &v {
            assert!(
                Tar::manifest().iter().any(|d| d.name == x.name),
                "{}",
                x.name
            );
        }
        v.iter().map(|x| x.name).collect()
    }

    #[test]
    fn actions_are_those_of_the_card() {
        // rows 1 to 5 of card §5
        assert_eq!(names(&["-tf", "a"]), ["tar.read"]);
        assert_eq!(names(&["-xOf", "a"]), ["tar.read"]);
        assert_eq!(names(&["-cf", "a", "b"]), ["tar.read", "tar.write"]);
        assert_eq!(names(&["-rf", "a", "b"]), ["tar.read", "tar.write"]);
        assert_eq!(names(&["-uf", "a", "b"]), ["tar.read", "tar.write"]);
        let x = ["tar.read", "tar.extract", "tar.overwrite", "tar.set_owner"];
        assert_eq!(names(&["-xkf", "a", "--no-same-owner"]), x[..2]);
        assert_eq!(names(&["-xf", "a", "--no-same-owner"]), x[..3]);
        assert_eq!(names(&["-xf", "a", "--same-owner"]), x);
        let v = Tar::actions(
            &parsed(&["-xf", "a", "x", "-C", "d", "y"]),
            &PlanCtx::default(),
        );
        assert_eq!(v[0].resources, [Resource::Path("a".into())]);
        assert_eq!(
            v[1].resources,
            [Resource::Path(".".into()), Resource::Path("d".into())]
        );
    }

    #[test]
    fn rows_for_a_list_and_bytes_otherwise() {
        let d = |args: &[&str]| {
            Tar::describe(
                &parsed(args),
                &[],
                &Requirements::default(),
                &PlanCtx::default(),
            )
            .expect("describe")
            .schema
            .id
            .applet
            .to_string()
        };
        assert_eq!(d(&["-tf", "a"]), "gvnix.tar");
        assert_eq!(d(&["-cf", "a", "b"]), "gvnix.text");
        assert!(Tar::text_formatter(&parsed(&["-t"]), &Schema::text()).is_some());
    }

    #[test]
    fn the_stage_input_is_an_archive() {
        let r = testing::run::<Tar>(&["-xO", "top"], ARCHIVE);
        assert_eq!((r.code, r.stdout.as_slice()), (0, &b"top\n"[..]));
        let r = testing::run::<Tar>(&["t", "--no-recursion", "d", "top"], ARCHIVE);
        assert_eq!((r.code, r.stdout.as_slice()), (0, &b"d/\ntop\n"[..]));
        let r = testing::run::<Tar>(&["t"], b"not an archive");
        assert_eq!(r.code, 2);
    }

    #[test]
    fn statuses_of_usage_errors() {
        // argp's for what does not exist, tar's own for what does not fit together
        assert_eq!(testing::run::<Tar>(&["--nope"], b"").code, 64);
        assert_eq!(testing::run::<Tar>(&["-ct"], b"").code, 2);
        assert_eq!(testing::run::<Tar>(&["-d"], b"").code, 2);
    }
}
