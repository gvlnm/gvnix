use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "numfmt.convert",
    class: ActionClass::Read,
    doc: "always",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::NumfmtArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("numfmt.convert").paths(&a.operands)]
}
