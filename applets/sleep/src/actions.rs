use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, `sleep.wait`, class Read,
/// with no resources and no attributes — `sleep` opens no file and touches no port; its
/// effect is the delay itself, which is why the class is Read (the policy question is
/// "may this invocation wait", not "may it touch the system").
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "sleep.wait",
    class: ActionClass::Read,
    doc: "wait for the sum of the NUMBER[SUFFIX] operands",
}];

/// The actions of this invocation, exactly as the spec card maps them: `always` →
/// `sleep.wait`, whatever the operands are. No flag changes what the applet does to the
/// system, and the operand values are not resources (they name a duration, not a path).
pub fn actions(_: &crate::args::SleepArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("sleep.wait")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::SleepArgs {
        crate::args::parse(&crate::args::matches_for(a), &crate::args::ctx_for(a)).expect("parse")
    }

    /// G3 item 2, spec card §5 row 1: always exactly `sleep.wait`, class Read, no
    /// resources, no attributes.
    #[test]
    fn always_one_read_action_without_resources() {
        for a in [
            &["0"][..],
            &["0.01"][..],
            &["1h", "2m"][..],
            &["inf"][..],
            &["--", "-0"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let acts = actions(&args_of(a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "sleep.wait");
            assert!(acts[0].resources.is_empty(), "{a:?}");
            assert!(acts[0].attrs.is_empty(), "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "sleep.wait");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.is_empty());
    }
}
