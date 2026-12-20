use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, no resources — echo's
/// arguments are data, not paths (spec card §6.1).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "echo.print",
    class: ActionClass::Read,
    doc: "print the arguments to the output",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(_: &crate::args::EchoArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("echo.print")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::EchoArgs {
        let m = crate::args::matches_for(a);
        crate::args::parse(&m, &crate::args::ctx_for(a)).expect("parse")
    }

    /// G3 item 2, spec card §5 row 1: always exactly `echo.print`, with no resources,
    /// whatever the arguments are (they are data, not paths).
    #[test]
    fn always_one_read_action_without_resources() {
        for a in [
            &[][..],
            &["-n"][..],
            &["-e", "a\\tb"][..],
            &["a", "b"][..],
            &["--help"][..],
            &["-n", "x", "/tmp/f"][..],
        ] {
            let acts = actions(&args_of(a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "echo.print");
            assert!(acts[0].resources.is_empty(), "{a:?}");
            assert!(acts[0].attrs.is_empty(), "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "echo.print");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.is_empty());
    }
}
