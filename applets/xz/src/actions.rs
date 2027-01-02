use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "xz.read",
        class: ActionClass::Read,
        doc: "read the files",
    },
    ActionDef {
        name: "xz.write",
        class: ActionClass::Write,
        doc: "write the packed (with -d: unpacked) files",
    },
    ActionDef {
        name: "xz.remove_source",
        class: ActionClass::Delete,
        doc: "remove each file when its replacement is complete (not with -k)",
    },
    ActionDef {
        name: "xz.overwrite",
        class: ActionClass::Delete,
        doc: "-f: remove a file that has the name of an output",
    },
];

/// Their names for the shared program.
pub const NAMES: [&str; 4] = ["xz.read", "xz.write", "xz.remove_source", "xz.overwrite"];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::XzArgs, _: &PlanCtx) -> Vec<Action> {
    gvnix_compress::xz::actions(&crate::args::PROGRAM, a)
}
