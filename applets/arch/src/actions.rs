use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always. `arch` reads this
/// system's own machine name, which is not a path, a device or a clock the policy can name,
/// so the action carries no resources.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "arch.read",
    class: ActionClass::Read,
    doc: "read this system's machine hardware name (uname(2)) and print it",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `always` → `arch.read`, whatever the arguments are.
pub fn actions(_: &crate::args::ArchArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("arch.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::ArchArgs {
        crate::args::parse(&crate::args::matches_for(a), &crate::args::ctx_for(a)).expect("parse")
    }

    /// G3 item 2, spec card §5 row 1: one Read action, no resources and no attributes, for
    /// every argument vector — no argument changes what `arch` does to the system.
    #[test]
    fn always_one_read_action_without_resources() {
        for a in [&[][..], &["--"][..], &["--help"][..], &["--version"][..]] {
            let acts = actions(&args_of(a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "arch.read", "{a:?}");
            assert!(acts[0].resources.is_empty(), "{a:?}");
            assert!(acts[0].attrs.is_empty(), "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "arch.read");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.trim().is_empty());
    }
}
