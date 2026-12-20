use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "dircolors.read",
    class: ActionClass::Read,
    doc: "a file operand",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::DircolorsArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("dircolors.read").paths(&a.operands)]
}
