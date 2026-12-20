use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "pr.read",
    class: ActionClass::Read,
    doc: "a file operand",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// one `pr.read` per file operand; with no operands, the stage input (`-`).
pub fn actions(a: &crate::args::PrArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("pr.read").paths(&a.files)]
}
