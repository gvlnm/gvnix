use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, `Read`, with **no**
/// resources — `basename` never opens a file (spec card §7.4), so its NAME operands are
/// names to compute with, not paths to authorize.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "basename.compute",
    class: ActionClass::Read,
    doc: "strip directories and a suffix from the NAME operands and write the results",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `always` → `basename.compute`, whatever the flags are.
pub fn actions(_: &crate::args::BasenameArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("basename.compute")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::BasenameArgs {
        crate::args::parse(&crate::args::matches_for(a), &crate::args::ctx_for(a)).expect("parse")
    }

    /// G3 item 2, spec card §5 row 1: always exactly `basename.compute`, with no resources
    /// and no attributes — the operands are not file accesses.
    #[test]
    fn always_one_read_action_without_resources() {
        for a in [
            &["/usr/bin/sort"][..],
            &["include/stdio.h", ".h"][..],
            &["-a", "a/b", "c/d"][..],
            &["-s", ".h", "a.h", "b.h"][..],
            &["-z", "-a", "x/y"][..],
            &["/dev/null", "/etc/passwd"][..],
        ] {
            let acts = actions(&args_of(a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "basename.compute");
            assert!(acts[0].resources.is_empty(), "{a:?}");
            assert!(acts[0].attrs.is_empty(), "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "basename.compute");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.is_empty());
    }
}
