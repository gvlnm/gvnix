use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "gzip.read",
        class: ActionClass::Read,
        doc: "read the files (with -r, those of a directory)",
    },
    ActionDef {
        name: "gzip.write",
        class: ActionClass::Write,
        doc: "write the packed or unpacked files",
    },
    ActionDef {
        name: "gzip.remove_source",
        class: ActionClass::Delete,
        doc: "remove each file when its replacement is complete (not with -k)",
    },
    ActionDef {
        name: "gzip.overwrite",
        class: ActionClass::Delete,
        doc: "-f: remove a file that has the name of an output",
    },
];

/// Their names for the shared program.
pub const NAMES: [&str; 4] = [
    "gzip.read",
    "gzip.write",
    "gzip.remove_source",
    "gzip.overwrite",
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::GzipArgs, _: &PlanCtx) -> Vec<Action> {
    gvnix_compress::gzip::actions(&crate::args::PROGRAM, a)
}
