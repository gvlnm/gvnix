use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "unxz.read",
        class: ActionClass::Read,
        doc: "read the files",
    },
    ActionDef {
        name: "unxz.write",
        class: ActionClass::Write,
        doc: "write the unpacked files",
    },
    ActionDef {
        name: "unxz.remove_source",
        class: ActionClass::Delete,
        doc: "remove each file when its replacement is complete (not with -k)",
    },
    ActionDef {
        name: "unxz.overwrite",
        class: ActionClass::Delete,
        doc: "-f: remove a file that has the name of an output",
    },
];

/// Their names for the shared program.
pub const NAMES: [&str; 4] = [
    "unxz.read",
    "unxz.write",
    "unxz.remove_source",
    "unxz.overwrite",
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::UnxzArgs, _: &PlanCtx) -> Vec<Action> {
    gvnix_compress::xz::actions(&crate::args::PROGRAM, a)
}
