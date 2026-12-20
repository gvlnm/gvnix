use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "join.read",
    class: ActionClass::Read,
    doc: "open FILE1 and FILE2, read them in line order, write the join",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::JoinArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("join.read").paths(&a.operands)]
}
