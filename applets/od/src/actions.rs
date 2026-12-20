use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "od.read",
    class: ActionClass::Read,
    doc: "a file operand",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
/// `--help`/`--version` read nothing, so they have no actions.
pub fn actions(a: &crate::args::OdArgs, _: &PlanCtx) -> Vec<Action> {
    if a.display.is_some() {
        return Vec::new();
    }
    vec![Action::new("od.read").paths(&a.inv.files)]
}
