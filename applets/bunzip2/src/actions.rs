use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "bunzip2.read",
        class: ActionClass::Read,
        doc: "read the files",
    },
    ActionDef {
        name: "bunzip2.write",
        class: ActionClass::Write,
        doc: "write the unpacked files",
    },
    ActionDef {
        name: "bunzip2.remove_source",
        class: ActionClass::Delete,
        doc: "remove each file when its replacement is complete (not with -k)",
    },
    ActionDef {
        name: "bunzip2.overwrite",
        class: ActionClass::Delete,
        doc: "-f: remove a file that has the name of an output",
    },
];

/// Their names for the shared program.
pub const NAMES: [&str; 4] = [
    "bunzip2.read",
    "bunzip2.write",
    "bunzip2.remove_source",
    "bunzip2.overwrite",
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::Bunzip2Args, _: &PlanCtx) -> Vec<Action> {
    gvnix_compress::bzip2::actions(&crate::args::PROGRAM, a)
}
