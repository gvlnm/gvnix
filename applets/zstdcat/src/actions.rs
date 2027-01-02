use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "zstdcat.read",
    class: ActionClass::Read,
    doc: "read the files",
}];

/// Their names for the shared program.
pub const NAMES: [&str; 4] = [
    "zstdcat.read",
    "zstdcat.write",
    "zstdcat.remove_source",
    "zstdcat.overwrite",
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::ZstdcatArgs, _: &PlanCtx) -> Vec<Action> {
    gvnix_compress::zstd::actions(&crate::args::PROGRAM, a)
}
