use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "zcat.read",
    class: ActionClass::Read,
    doc: "read the files (with -r, those of a directory)",
}];

/// Their names for the shared program; `zcat` writes no file, so it only ever uses the first.
pub const NAMES: [&str; 4] = [
    "zcat.read",
    "zcat.write",
    "zcat.remove_source",
    "zcat.overwrite",
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::ZcatArgs, _: &PlanCtx) -> Vec<Action> {
    gvnix_compress::gzip::actions(&crate::args::PROGRAM, a)
}
