//! `unzip`: List, test and unpack the members of a zip archive.
//!
//! The program is `gvnix_archive::zip`; this crate is its name, its actions and its end-to-end
//! tests.
//!
//! Spec card: `docs/applets/unzip.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Unzip;

impl AppletImpl for Unzip {
    type Args = args::UnzipArgs;

    const META: AppletMeta = AppletMeta {
        name: "unzip",
        version: "0.1.0",
        gnu_ref: "n/a in the reference image: Info-ZIP unzip 6.0 (Ubuntu 24.04, the host's), compared by hand",
        upstream: "fresh",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: false,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    const USAGE_EXIT: u8 = 10;
    const FAILURE_EXIT: u8 = 3;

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
        gvnix_archive::zip::formatter(a)
    }
}

register_applet!(Unzip);

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;

    /// Made by Info-ZIP zip 3.0.
    const ARCHIVE: &[u8] = include_bytes!("../tests/fixtures/zip/plain.zip");

    fn parsed(args: &[&str]) -> args::UnzipArgs {
        let m = args::command()
            .try_get_matches_from(std::iter::once("unzip").chain(args.iter().copied()))
            .expect("args");
        let c = ParseCtx {
            prog: "unzip".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        Unzip::parse(&m, &c).expect("parse")
    }

    fn actions(args: &[&str]) -> Vec<Action> {
        let v = Unzip::actions(&parsed(args), &PlanCtx::default());
        for x in &v {
            assert!(
                Unzip::manifest().iter().any(|d| d.name == x.name),
                "{}",
                x.name
            );
        }
        v
    }

    #[test]
    fn actions_are_those_of_the_card() {
        let names = |args: &[&str]| actions(args).iter().map(|x| x.name).collect::<Vec<_>>();
        // rows 1 to 4 of card §5
        let all = [
            "unzip.read",
            "unzip.extract",
            "unzip.overwrite",
            "unzip.set_owner",
        ];
        for read in ["-l", "-v", "-Z", "-t", "-p", "-c", "-z"] {
            assert_eq!(names(&[read, "a"]), all[..1], "{read}");
        }
        assert_eq!(names(&["-n", "a"]), all[..2]);
        assert_eq!(names(&["a"]), all[..3]);
        assert_eq!(names(&["-X", "a"]), all);
        assert!(names(&["-v"]).is_empty() && names(&["-h"]).is_empty());
        let v = actions(&["a", "-d", "o"]);
        assert_eq!(v[0].resources, [Resource::Path("a".into())]);
        assert_eq!(v[1].resources, [Resource::Path("o".into())]);
        assert!(actions(&["-l", "-"])[0].resources.is_empty());
    }

    #[test]
    fn rows_for_a_list_and_bytes_otherwise() {
        let d = |args: &[&str]| {
            Unzip::describe(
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
        assert_eq!(d(&["-l", "a"]), "gvnix.zip");
        assert_eq!(d(&["-Z1", "a"]), "gvnix.zip");
        assert_eq!(d(&["-p", "a"]), "gvnix.text");
        assert!(Unzip::text_formatter(&parsed(&["-l", "a"]), &Schema::text()).is_some());
        assert!(Unzip::text_formatter(&parsed(&["a"]), &Schema::text()).is_none());
    }

    #[test]
    fn the_stage_input_is_an_archive() {
        let r = testing::run::<Unzip>(&["-p", "-", "d/a"], ARCHIVE);
        assert_eq!((r.code, r.stdout.as_slice()), (0, &b"aa\n"[..]));
        let r = testing::run::<Unzip>(&["-tq", "-"], ARCHIVE);
        assert_eq!(r.code, 0);
        assert_eq!(testing::run::<Unzip>(&["-l", "-"], b"no archive").code, 9);
    }

    #[test]
    fn statuses_of_usage_errors() {
        assert_eq!(testing::run::<Unzip>(&["--nope"], b"").code, 10);
        assert_eq!(testing::run::<Unzip>(&["-a", "x"], b"").code, 10);
        assert_eq!(testing::run::<Unzip>(&["-l"], b"").code, 10);
    }
}
