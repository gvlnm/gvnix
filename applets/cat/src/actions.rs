use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "cat.read",
    class: ActionClass::Read,
    doc: "read each operand (and/or stdin)",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::CatArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("cat.read").paths(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_action_lists_operands_but_not_stdin() {
        let m = crate::args::command()
            .try_get_matches_from(["cat", "-n", "a", "-", "b"])
            .expect("args");
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        let acts = actions(&a, &PlanCtx::default());
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].name, "cat.read");
        assert_eq!(
            acts[0].resources,
            vec![Resource::Path("a".into()), Resource::Path("b".into())]
        );
        assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
    }
}
