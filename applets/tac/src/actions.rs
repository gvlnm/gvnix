use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, reading its operands.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "tac.read",
    class: ActionClass::Read,
    doc: "read every operand and write its records in reverse",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
/// `-` is not a path, so `paths` skips it and the stage input is read through `in`.
pub fn actions(a: &crate::args::TacArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("tac.read").paths(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::AppletImpl;

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in crate::Tac::manifest() {
            assert!(d.name.starts_with("tac."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn the_action_declares_its_operand_paths() {
        // §5: `tac.read` reads the operands; `-` is the stage input, not a path.
        for argv in [&["a"][..], &["-b", "a", "-", "b"], &[]] {
            let Ok(a) =
                crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            else {
                continue;
            };
            let acts = crate::Tac::actions(&a, &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{argv:?}");
            assert_eq!(acts[0].name, "tac.read", "{argv:?}");
            let paths: Vec<String> = acts[0]
                .resources
                .iter()
                .filter_map(|r| match r {
                    Resource::Path(p) => Some(p.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect();
            let want: Vec<String> = argv
                .iter()
                .filter(|a| **a != "-")
                .filter(|a| !a.starts_with('-'))
                .map(|a| (*a).to_string())
                .collect();
            assert_eq!(paths, want, "{argv:?}");
        }
    }
}
