use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "paste.read",
    class: ActionClass::Read,
    doc: "read every operand and write the merged lines",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::PasteArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("paste.read").paths(&a.operands)]
}
