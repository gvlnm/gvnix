use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, no resources — printf's
/// operands are data, not paths (spec card §6.1).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "printf.print",
    class: ActionClass::Read,
    doc: "format the operands and write them to the output",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(_: &crate::args::PrintfArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("printf.print")]
}
