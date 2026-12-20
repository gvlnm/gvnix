use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, no resources — the words of
/// the line are data, not paths, and `yes` reads nothing and opens nothing.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "yes.print",
    class: ActionClass::Read,
    doc: "write the repeated line to the output until it closes",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them: one,
/// always — even for `--help`, which writes text and does not repeat it (the action is what
/// the run does with the output, and both write to it).
pub fn actions(_: &crate::args::YesArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("yes.print")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::YesArgs {
        let m = crate::args::matches_for(a);
        crate::args::parse(&m, &crate::args::ctx_for(a)).expect("parse")
    }

    /// G3 item 2, spec card §5 row 1: always exactly one `yes.print`, with no resources and
    /// no attributes, whatever the arguments are.
    #[test]
    fn always_one_read_action_without_resources() {
        for a in [
            &[][..],
            &["a", "b"][..],
            &[""][..],
            &["--", "-n"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let acts = actions(&args_of(a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "yes.print");
            assert!(acts[0].resources.is_empty(), "{a:?}");
            assert!(acts[0].attrs.is_empty(), "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "yes.print");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.is_empty());
    }
}
