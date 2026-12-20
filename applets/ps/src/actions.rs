use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always. `ps` reads the
/// system's process table, which is not a resource the policy names.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "ps.read",
    class: ActionClass::Read,
    doc: "read the process table and print the selected processes",
}];

/// `always` → `ps.read`, whatever the options are.
pub fn actions(_: &crate::args::PsArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("ps.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_one_read_action_without_resources() {
        for w in [
            &[][..],
            &["-ef"][..],
            &["aux"][..],
            &["-p", "1"][..],
            &["--help"][..],
        ] {
            let acts = actions(&crate::args::parse_words(w), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{w:?}");
            assert_eq!(acts[0].name, "ps.read");
            assert!(acts[0].resources.is_empty());
        }
    }
}
