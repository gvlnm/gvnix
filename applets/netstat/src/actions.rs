use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "netstat.read",
    class: ActionClass::Read,
    doc: "always",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(_: &crate::args::NetstatArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("netstat.read")]
}
