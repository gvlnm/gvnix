use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "xzcat.read",
    class: ActionClass::Read,
    doc: "read the files",
}];

/// Their names for the shared program.
pub const NAMES: [&str; 4] = [
    "xzcat.read",
    "xzcat.write",
    "xzcat.remove_source",
    "xzcat.overwrite",
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::XzcatArgs, _: &PlanCtx) -> Vec<Action> {
    gvnix_compress::xz::actions(&crate::args::PROGRAM, a)
}
