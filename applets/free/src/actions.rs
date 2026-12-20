use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "free.read",
    class: ActionClass::Read,
    doc: "always",
}];

/// The actions of this invocation: `free.read` always (spec card §5), no resources.
pub fn actions(_a: &crate::args::FreeArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("free.read")]
}
