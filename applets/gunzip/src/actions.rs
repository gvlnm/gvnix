use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "gunzip.read",
        class: ActionClass::Read,
        doc: "read the files (with -r, those of a directory)",
    },
    ActionDef {
        name: "gunzip.write",
        class: ActionClass::Write,
        doc: "write the unpacked files",
    },
    ActionDef {
        name: "gunzip.remove_source",
        class: ActionClass::Delete,
        doc: "remove each file when its replacement is complete (not with -k)",
    },
    ActionDef {
        name: "gunzip.overwrite",
        class: ActionClass::Delete,
        doc: "-f: remove a file that has the name of an output",
    },
];

/// Their names for the shared program.
pub const NAMES: [&str; 4] = [
    "gunzip.read",
    "gunzip.write",
    "gunzip.remove_source",
    "gunzip.overwrite",
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::GunzipArgs, _: &PlanCtx) -> Vec<Action> {
    gvnix_compress::gzip::actions(&crate::args::PROGRAM, a)
}
