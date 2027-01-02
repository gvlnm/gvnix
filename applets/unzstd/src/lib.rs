//! `unzstd`: Unpack .zst files: `zstd -d`.
//!
//! The program is `gvnix_compress::zstd`, shared by `zstd`, `unzstd` and
//! `zstdcat`; this crate is
//! its name, its actions and its end-to-end tests.
//!
//! Spec card: `docs/applets/unzstd.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Unzstd;

impl AppletImpl for Unzstd {
    type Args = args::UnzstdArgs;

    const META: AppletMeta = AppletMeta {
        name: "unzstd",
        version: "0.1.0",
        gnu_ref: "n/a in the reference image: zstd 1.5.5 (Ubuntu 24.04, the host's), compared by hand",
        upstream: "fresh",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// The program's own errors come from inside its option loop.
    const OPTIONS_IN_ORDER: bool = true;

    fn usage_hint() -> Option<String> {
        Some(gvnix_compress::zstd::usage_hint("unzstd"))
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
        gvnix_compress::zstd::formatter(a)
    }
}

register_applet!(Unzstd);

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;

    /// `hello\n`, packed by zstd 1.5.5.
    const HELLO: [u8; 19] = [
        0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0x31, 0x00, 0x00, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x0a,
        0x53, 0x88, 0xbd, 0x91,
    ];

    fn parsed(args: &[&str]) -> args::UnzstdArgs {
        let m = args::command()
            .try_get_matches_from(std::iter::once("unzstd").chain(args.iter().copied()))
            .expect("args");
        let c = ParseCtx {
            prog: "unzstd".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        Unzstd::parse(&m, &c).expect("parse")
    }

    fn acts(args: &[&str]) -> Vec<Action> {
        Unzstd::actions(&parsed(args), &PlanCtx::default())
    }

    fn names(args: &[&str]) -> Vec<&'static str> {
        let v = acts(args);
        for x in &v {
            assert!(
                Unzstd::manifest().iter().any(|d| d.name == x.name),
                "{}",
                x.name
            );
        }
        v.iter().map(|x| x.name).collect()
    }

    #[test]
    fn actions_are_those_of_the_card() {
        // rows 1 to 4 of card §5
        assert_eq!(names(&["-t", "a.zst"]), ["unzstd.read"]);
        assert_eq!(names(&["-c", "a.zst"]), ["unzstd.read"]);
        assert_eq!(names(&["-l", "a.zst"]), ["unzstd.read"]);
        assert_eq!(names(&["a.zst"]), ["unzstd.read", "unzstd.write"]);
        assert_eq!(
            names(&["--rm", "a.zst"]),
            ["unzstd.read", "unzstd.write", "unzstd.remove_source"]
        );
        assert_eq!(
            names(&["-f", "--rm", "a.zst"]),
            [
                "unzstd.read",
                "unzstd.write",
                "unzstd.remove_source",
                "unzstd.overwrite"
            ]
        );
        assert_eq!(names(&["--rm", "-c", "a.zst"]), ["unzstd.read"]);
        let v = acts(&["--rm", "a.zst"]);
        assert_eq!(v[0].resources, [Resource::Path("a.zst".into())]);
        assert_eq!(v[1].resources, [Resource::Path("a".into())]);
        assert_eq!(v[2].resources, [Resource::Path("a.zst".into())]);
        // one output for all: nothing is removed
        let v = acts(&["--rm", "-o", "x", "a.zst", "b.zst"]);
        assert_eq!(
            v.iter().map(|x| x.name).collect::<Vec<_>>(),
            ["unzstd.read", "unzstd.write"]
        );
        assert_eq!(v[1].resources, [Resource::Path("x".into())]);
    }

    #[test]
    fn rows_for_a_list_and_bytes_otherwise() {
        let d = |args: &[&str]| {
            Unzstd::describe(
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
        assert_eq!(d(&["-l", "a"]), "gvnix.packed");
        assert_eq!(d(&["a"]), "gvnix.text");
        assert!(Unzstd::text_formatter(&parsed(&["-l"]), &Schema::text()).is_some());
        assert!(Unzstd::text_formatter(&parsed(&[]), &Schema::text()).is_none());
    }

    #[test]
    fn the_stage_input_is_unpacked() {
        let r = testing::run::<Unzstd>(&[], &HELLO);
        assert_eq!((r.code, r.stdout.as_slice()), (0, &b"hello\n"[..]));
        assert!(r.stderr.is_empty());
    }

    #[test]
    fn messages_are_the_original_s() {
        let r = testing::run::<Unzstd>(&[], b"plain text");
        assert_eq!(r.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&r.stderr),
            "zstd: /*stdin*\\: unsupported format \n"
        );
        let r = testing::run::<Unzstd>(&[], &HELLO[..12]);
        assert_eq!(r.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&r.stderr),
            "/*stdin*\\ : Read error (39) : premature end \n"
        );
    }
}
