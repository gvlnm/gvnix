//! `basenc`: Encode or decode data in one of several text encodings: GNU's eight, plus the
//! binary-to-text encodings GNU lacks (Ascii85, RFC 1924 base85, base58, base36, basE91).
//!
//! Spec card: `docs/applets/basenc.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
// The codecs, each with its provenance in its own header: the RFC 4648 family (`rfc`), the
// base-85 family (`pos85`), base58/base36 (`bignum`) and basE91 (`base91`) are fresh code
// (08 §1.1 approach 4 — no streaming upstream code exists for them), so they live beside the
// rest of the applet's logic; only the uutils-derived stream shape is in `upstream/`.
mod base91;
mod bignum;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod pos85;
mod rfc;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Basenc;

impl AppletImpl for Basenc {
    type Args = args::BasencArgs;

    const META: AppletMeta = AppletMeta {
        name: "basenc",
        version: "0.1.0",
        gnu_ref: "GNU coreutils 9.4 (the GNU encodings); gvnix-native extras (§2.1, owner 2026-12-05)",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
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

register_applet!(Basenc);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Basenc::manifest() {
            assert!(d.name.starts_with("basenc."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        // A bare `basenc` is `missing encoding type` (spec card §7.1), so the scaffold's
        // invocations carry one type; `parse()` reads it off `ParseCtx.args` the way glibc
        // reads it (last wins), hence `ctx_for` rather than a default context.
        let m = args::command().get_matches_from(["basenc", "--base64"]);
        let a = Basenc::parse(&m, &args::ctx_for(&["--base64"])).expect("parse");
        for act in Basenc::actions(&a, &PlanCtx::default()) {
            assert!(
                Basenc::manifest().iter().any(|d| d.name == act.name),
                "{}",
                act.name
            );
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        let m = args::command().get_matches_from(["basenc", "--base64"]);
        let a = Basenc::parse(&m, &args::ctx_for(&["--base64"])).expect("parse");
        assert!(Basenc::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }

    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Basenc>(&["--base64"], b"hi?");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"aGk/\n");
    }
}
