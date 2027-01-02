//! `xzcat`: Unpack files to the standard output: `xz -cd`.
//!
//! The program is `gvnix_compress::xz`, shared by `xz`, `unxz` and
//! `xzcat`; this crate is
//! its name, its actions and its end-to-end tests.
//!
//! Spec card: `docs/applets/xzcat.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Xzcat;

impl AppletImpl for Xzcat {
    type Args = args::XzcatArgs;

    const META: AppletMeta = AppletMeta {
        name: "xzcat",
        version: "0.1.0",
        gnu_ref: "n/a in the reference image: xz 5.4.5 (Ubuntu 24.04, the host's), compared by hand",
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
        Some(gvnix_compress::xz::usage_hint("xzcat"))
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
        gvnix_compress::xz::formatter(a)
    }
}

register_applet!(Xzcat);

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;

    /// `hello\n`, packed by xz 5.4.5.
    const HELLO: [u8; 64] = [
        0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00, 0x00, 0x04, 0xe6, 0xd6, 0xb4, 0x46, 0x02, 0x00, 0x21,
        0x01, 0x0c, 0x00, 0x00, 0x00, 0x8f, 0x98, 0x41, 0x9c, 0x01, 0x00, 0x05, 0x68, 0x65, 0x6c,
        0x6c, 0x6f, 0x0a, 0x00, 0x00, 0x00, 0xa5, 0x60, 0x97, 0xf1, 0x94, 0xf6, 0xfd, 0xe0, 0x00,
        0x01, 0x1e, 0x06, 0xc1, 0x2f, 0xa4, 0x1d, 0x1f, 0xb6, 0xf3, 0x7d, 0x01, 0x00, 0x00, 0x00,
        0x00, 0x04, 0x59, 0x5a,
    ];

    fn parsed(args: &[&str]) -> args::XzcatArgs {
        let m = args::command()
            .try_get_matches_from(std::iter::once("xzcat").chain(args.iter().copied()))
            .expect("args");
        let c = ParseCtx {
            prog: "xzcat".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        Xzcat::parse(&m, &c).expect("parse")
    }

    fn acts(args: &[&str]) -> Vec<Action> {
        Xzcat::actions(&parsed(args), &PlanCtx::default())
    }

    fn names(args: &[&str]) -> Vec<&'static str> {
        let v = acts(args);
        for x in &v {
            assert!(
                Xzcat::manifest().iter().any(|d| d.name == x.name),
                "{}",
                x.name
            );
        }
        v.iter().map(|x| x.name).collect()
    }

    #[test]
    fn it_only_reads() {
        // the only row of card §5
        for args in [&["a.xz"][..], &["-k", "a.xz"], &["-f", "a.xz"]] {
            assert_eq!(names(args), ["xzcat.read"]);
        }
        assert_eq!(
            acts(&["a.xz"])[0].resources,
            [Resource::Path("a.xz".into())]
        );
    }

    #[test]
    fn rows_for_a_list_and_bytes_otherwise() {
        let d = |args: &[&str]| {
            Xzcat::describe(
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
        assert!(Xzcat::text_formatter(&parsed(&["-l"]), &Schema::text()).is_some());
        assert!(Xzcat::text_formatter(&parsed(&[]), &Schema::text()).is_none());
    }

    #[test]
    fn the_stage_input_is_unpacked() {
        let r = testing::run::<Xzcat>(&[], &HELLO);
        assert_eq!((r.code, r.stdout.as_slice()), (0, &b"hello\n"[..]));
        assert!(r.stderr.is_empty());
    }

    #[test]
    fn messages_have_the_command_s_name() {
        let r = testing::run::<Xzcat>(&[], b"plain text");
        assert_eq!(r.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&r.stderr),
            "xzcat: (stdin): File format not recognized\n"
        );
        let r = testing::run::<Xzcat>(&[], &HELLO[..20]);
        assert_eq!(r.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&r.stderr),
            "xzcat: (stdin): Unexpected end of input\n"
        );
    }
}
