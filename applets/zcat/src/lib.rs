//! `zcat`: Unpack files to the standard output: `gzip -cd`.
//!
//! The program is `gvnix_compress::gzip`, shared by `gzip`, `gunzip` and `zcat`; this crate is
//! its name, its actions and its end-to-end tests.
//!
//! Spec card: `docs/applets/zcat.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Zcat;

impl AppletImpl for Zcat {
    type Args = args::ZcatArgs;

    const META: AppletMeta = AppletMeta {
        name: "zcat",
        version: "0.1.0",
        gnu_ref: "GNU gzip 1.12",
        upstream: "fresh",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// gzip's value errors come from inside its option loop.
    const OPTIONS_IN_ORDER: bool = true;

    fn usage_hint() -> Option<String> {
        Some(gvnix_compress::gzip::usage_hint())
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
        gvnix_compress::gzip::formatter(a)
    }
}

register_applet!(Zcat);

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;

    /// `hello\n`, packed by gzip 1.12.
    const HELLO: [u8; 26] = [
        0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0xe7, 2, 0, 0x20, 0x30,
        0x3a, 0x36, 6, 0, 0, 0,
    ];

    fn parsed(args: &[&str]) -> args::ZcatArgs {
        let m = args::command()
            .try_get_matches_from(std::iter::once("zcat").chain(args.iter().copied()))
            .expect("args");
        let c = ParseCtx {
            prog: "zcat".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        Zcat::parse(&m, &c).expect("parse")
    }

    fn acts(args: &[&str]) -> Vec<Action> {
        Zcat::actions(&parsed(args), &PlanCtx::default())
    }

    fn names(args: &[&str]) -> Vec<&'static str> {
        let v = acts(args);
        for x in &v {
            assert!(
                Zcat::manifest().iter().any(|d| d.name == x.name),
                "{}",
                x.name
            );
        }
        v.iter().map(|x| x.name).collect()
    }

    #[test]
    fn actions_are_those_of_the_card() {
        // card §5 has one row: whatever the options, files are only read
        for args in [&["a.gz"][..], &["-f", "a.gz"], &["-k", "-t", "a.gz"]] {
            assert_eq!(names(args), ["zcat.read"]);
        }
        let r = acts(&["a.gz", "-", "b"]).remove(0).resources;
        assert!(
            r.contains(&Resource::Path("a.gz".into())) && r.contains(&Resource::Path("b".into()))
        );
    }

    #[test]
    fn rows_for_a_list_and_bytes_otherwise() {
        let d = |args: &[&str]| {
            Zcat::describe(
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
        assert_eq!(d(&["-l", "a.gz"]), "gvnix.packed");
        assert_eq!(d(&["a.gz"]), "gvnix.text");
        assert!(Zcat::text_formatter(&parsed(&["-l"]), &Schema::text()).is_some());
        assert!(Zcat::text_formatter(&parsed(&[]), &Schema::text()).is_none());
    }

    #[test]
    fn the_stage_input_is_unpacked() {
        let r = testing::run::<Zcat>(&[], &HELLO);
        assert_eq!((r.code, r.stdout.as_slice()), (0, &b"hello\n"[..]));
        assert!(r.stderr.is_empty());
    }

    #[test]
    fn messages_are_gzip_s_under_every_name() {
        let r = testing::run::<Zcat>(&[], &HELLO[..20]);
        assert_eq!(r.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&r.stderr),
            "\ngzip: stdin: unexpected end of file\n"
        );
        let r = testing::run::<Zcat>(&["-b", "x"], b"");
        assert_eq!(r.code, 1);
        assert!(r.stderr.starts_with(b"gzip: -b operand is not an integer"));
    }
}
