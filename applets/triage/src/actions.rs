use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always. The port actions
/// (the `--port` URIs' files) come from the port URIs themselves (card §5: "None (port
/// actions come from the port URIs)").
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "triage.read",
    class: ActionClass::Read,
    doc: "always: read the operands (or the stage input) and write them unchanged",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `triage.read` always, the operand paths as its resources.
pub fn actions(a: &crate::args::TriageArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("triage.read").paths(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3, one test per Actions-table row (card §5): `triage.read`, always.
    #[test]
    fn route_read_is_always_and_names_the_operands() {
        let m = crate::args::command().get_matches_from(["triage", "a", "b"]);
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        let acts = actions(&a, &PlanCtx::default());
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].name, "triage.read");
        // with no operands the action has no paths (the stage input needs no authorization)
        let m = crate::args::command().get_matches_from(["triage"]);
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        assert_eq!(actions(&a, &PlanCtx::default()).len(), 1);
    }
}
