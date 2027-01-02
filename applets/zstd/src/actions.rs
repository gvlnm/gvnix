use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "zstd.read",
        class: ActionClass::Read,
        doc: "read the files",
    },
    ActionDef {
        name: "zstd.write",
        class: ActionClass::Write,
        doc: "write the packed (with -d: unpacked) files",
    },
    ActionDef {
        name: "zstd.remove_source",
        class: ActionClass::Delete,
        doc: "remove each file when its replacement is complete (--rm)",
    },
    ActionDef {
        name: "zstd.overwrite",
        class: ActionClass::Delete,
        doc: "-f: remove a file that has the name of an output",
    },
];

/// Their names for the shared program.
pub const NAMES: [&str; 4] = [
    "zstd.read",
    "zstd.write",
    "zstd.remove_source",
    "zstd.overwrite",
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::ZstdArgs, _: &PlanCtx) -> Vec<Action> {
    gvnix_compress::zstd::actions(&crate::args::PROGRAM, a)
}
