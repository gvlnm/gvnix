use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "vmstat.read",
    class: ActionClass::Read,
    doc: "always",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// one `vmstat.read` per run (the card §5), whatever the mode.
pub fn actions(_: &crate::args::VmstatArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("vmstat.read")]
}
