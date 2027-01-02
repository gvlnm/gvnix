//! `curl`: HTTP/1.1 and HTTPS transfers, curl-compatible for the options of the spec card
//! (release 0.1 preview, owner 2026-12-07). Connections through `RunCtx::net_connect`, TLS by
//! `gvnix-http`, credentials by `@cred:NAME` only (docs/13-curl.md §5).
//!
//! Spec card: `docs/applets/curl.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;
use gvnix_http::url;

use gvnix_applet_api::prelude::*;

pub struct Curl;

impl AppletImpl for Curl {
    type Args = args::CurlArgs;

    const META: AppletMeta = AppletMeta {
        name: "curl",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "n/a in the reference image: curl 8.5.0 (Ubuntu 24.04, the host's), compared by hand",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::Bytes,
        platforms: PlatformSet(1 | 2 | 4),
        bounded_memory: true,
        inputs: &[PortDef::IN],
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
}

register_applet!(Curl);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Curl::manifest() {
            assert!(d.name.starts_with("curl."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        let m = args::command().get_matches_from(["curl", "http://h/"]); // curl needs a URL
        let a = Curl::parse(&m, &ParseCtx::default()).expect("parse");
        for act in Curl::actions(&a, &PlanCtx::default()) {
            assert!(
                Curl::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn actions_name_hosts_files_and_secrets() {
        let m = args::command().get_matches_from([
            "curl",
            "-o",
            "a.out",
            "-O",
            "-d",
            "@d.txt",
            "--cacert",
            "ca.pem",
            "-w",
            "@w.txt",
            "-u",
            "@cred:svc",
            "http://one.example/x",
            "https://two.example:8443/dir/file.bin",
        ]);
        let a = Curl::parse(&m, &ParseCtx::default()).expect("parse");
        let acts = Curl::actions(&a, &PlanCtx::default());
        let names: Vec<&str> = acts.iter().map(|x| x.name).collect();
        assert_eq!(
            names,
            [
                "curl.connect",
                "curl.connect",
                "curl.write",
                "curl.read",
                "curl.secret"
            ]
        );
        let dbg = format!("{acts:?}");
        for p in [
            "one.example",
            "two.example",
            "a.out",
            "file.bin",
            "d.txt",
            "ca.pem",
            "w.txt",
        ] {
            assert!(dbg.contains(p), "{p} in {dbg}");
        }
        let m = args::command().get_matches_from(["curl", "-o", "-", "http://h/"]);
        let a = Curl::parse(&m, &ParseCtx::default()).expect("parse");
        assert_eq!(
            Curl::actions(&a, &PlanCtx::default()).len(),
            1,
            "stdout is no file"
        );
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["curl", "http://h/"]); // curl needs a URL
        let a = Curl::parse(&m, &ParseCtx::default()).expect("parse");
        assert!(Curl::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        // -V is the one run that needs no URL and no network
        let out = gvnix_applet_api::testing::run::<Curl>(&["-V"], b"");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.starts_with(
                "curl 8.5.0 (gvnix, curl compatible)\nTested against curl 8.5.0; gvnix's own version: curl --gvnix-version\nProtocols: http https\nFeatures: SSL\nCopyright"
            ),
            "{text}"
        );
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
