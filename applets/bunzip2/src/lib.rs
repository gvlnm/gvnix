//! `bunzip2`: Unpack files in place: `bzip2 -d`.
//!
//! The program is `gvnix_compress::bzip2`, shared by `bzip2`, `bunzip2` and
//! `bzcat`; this crate is
//! its name, its actions and its end-to-end tests.
//!
//! Spec card: `docs/applets/bunzip2.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Bunzip2;

impl AppletImpl for Bunzip2 {
    type Args = args::Bunzip2Args;

    const META: AppletMeta = AppletMeta {
        name: "bunzip2",
        version: "0.1.0",
        gnu_ref: "n/a in the reference image: bzip2 1.0.8 (Ubuntu 24.04, the host's), compared by hand",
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
        Some(gvnix_compress::bzip2::usage_hint("bunzip2"))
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
}

register_applet!(Bunzip2);

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;

    /// `hello\n`, packed by bzip2 1.0.8.
    const HELLO: [u8; 42] = [
        0x42, 0x5a, 0x68, 0x39, 0x31, 0x41, 0x59, 0x26, 0x53, 0x59, 0xc1, 0xc0, 0x80, 0xe2, 0x00,
        0x00, 0x01, 0x41, 0x00, 0x00, 0x10, 0x02, 0x44, 0xa0, 0x00, 0x30, 0xcd, 0x00, 0xc3, 0x46,
        0x29, 0x97, 0x17, 0x72, 0x45, 0x38, 0x50, 0x90, 0xc1, 0xc0, 0x80, 0xe2,
    ];

    fn parsed(args: &[&str]) -> args::Bunzip2Args {
        let m = args::command()
            .try_get_matches_from(std::iter::once("bunzip2").chain(args.iter().copied()))
            .expect("args");
        let c = ParseCtx {
            prog: "bunzip2".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        Bunzip2::parse(&m, &c).expect("parse")
    }

    fn acts(args: &[&str]) -> Vec<Action> {
        Bunzip2::actions(&parsed(args), &PlanCtx::default())
    }

    fn names(args: &[&str]) -> Vec<&'static str> {
        let v = acts(args);
        for x in &v {
            assert!(
                Bunzip2::manifest().iter().any(|d| d.name == x.name),
                "{}",
                x.name
            );
        }
        v.iter().map(|x| x.name).collect()
    }

    #[test]
    fn actions_are_those_of_the_card() {
        // rows 1 to 4 of card §5
        assert_eq!(names(&["-t", "a.bz2"]), ["bunzip2.read"]);
        assert_eq!(names(&["-c", "a.bz2"]), ["bunzip2.read"]);
        assert_eq!(names(&["-k", "a.bz2"]), ["bunzip2.read", "bunzip2.write"]);
        assert_eq!(
            names(&["a.bz2"]),
            ["bunzip2.read", "bunzip2.write", "bunzip2.remove_source"]
        );
        assert_eq!(
            names(&["-f", "a.bz2"]),
            [
                "bunzip2.read",
                "bunzip2.write",
                "bunzip2.remove_source",
                "bunzip2.overwrite"
            ]
        );
        let v = acts(&["a.bz2"]);
        assert_eq!(v[0].resources, [Resource::Path("a.bz2".into())]);
        assert_eq!(v[1].resources, [Resource::Path("a".into())]);
        assert_eq!(v[2].resources, [Resource::Path("a.bz2".into())]);
    }

    #[test]
    fn the_output_is_bytes() {
        let d = Bunzip2::describe(
            &parsed(&[]),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        );
        assert_eq!(
            d.expect("describe").schema.id.applet.to_string(),
            "gvnix.text"
        );
    }

    #[test]
    fn the_stage_input_is_unpacked() {
        let r = testing::run::<Bunzip2>(&[], &HELLO);
        assert_eq!((r.code, r.stdout.as_slice()), (0, &b"hello\n"[..]));
        assert!(r.stderr.is_empty());
    }

    #[test]
    fn messages_have_the_command_s_name() {
        let r = testing::run::<Bunzip2>(&[], b"plain text");
        assert_eq!(r.code, 2);
        assert_eq!(
            String::from_utf8_lossy(&r.stderr),
            "bunzip2: (stdin) is not a bzip2 file.\n"
        );
        let r = testing::run::<Bunzip2>(&[], &HELLO[..20]);
        assert_eq!(r.code, 2);
        assert!(
            r.stderr
                .starts_with(b"\nbunzip2: Compressed file ends unexpectedly;\n")
        );
    }
}
