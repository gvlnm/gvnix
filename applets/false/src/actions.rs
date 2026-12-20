use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always, with no resources
/// — `false` opens nothing and its arguments are data, never paths (spec card §3).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "false.run",
    class: ActionClass::Read,
    doc: "do nothing and exit 1 (printing --help or --version text when asked)",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// the same single action whatever the arguments are, because nothing is read. The action is
/// `Read` even though the run fails: the class says what the run touches (nothing), not how it
/// ends.
pub fn actions(_: &crate::args::FalseArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("false.run")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::FalseArgs {
        let m = crate::args::matches_for(a);
        crate::args::parse(&m, &crate::args::ctx_for(a)).expect("parse")
    }

    /// G3 item 2, spec card §5 row 1: always exactly `false.run`, with no resources and no
    /// attrs, whatever the arguments are — even a word that spells a path.
    #[test]
    fn always_one_read_action_without_resources() {
        for a in [
            &[][..],
            &["a"][..],
            &["a", "--bogus", "-x"][..],
            &["--help"][..],
            &["--version"][..],
            &["/etc/passwd"][..],
            &["-x", "/tmp/f", "--"][..],
        ] {
            let acts = actions(&args_of(a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "false.run");
            assert!(acts[0].resources.is_empty(), "{a:?}");
            assert!(acts[0].attrs.is_empty(), "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "false.run");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.is_empty());
    }
}
