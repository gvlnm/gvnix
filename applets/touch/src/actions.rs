use gvnix_applet_api::prelude::*;

/// Spec card section 5, row 1 ("always"): a Write action with one `Resource::Path` per
/// operand; `-c` is its `no_create` attribute. `Action::paths` is used, not `Action::files`,
/// because a `-` operand is not a file named `-` for `touch` — it is the file associated
/// with standard output (`touch.c:127-128`) — and so is not a path resource.
///
/// Spec card section 5, row 2 ("-r"): a Read action on the reference file, which is stat'ed
/// before any operand is touched (`touch.c:445-452`).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "touch.write",
        class: ActionClass::Write,
        doc: "set the access and modification times of each FILE, creating it unless -c is given",
    },
    ActionDef {
        name: "touch.read",
        class: ActionClass::Read,
        doc: "stat the -r FILE to take the new times from it",
    },
];

/// The actions of this invocation, exactly as the card's table maps them.
pub fn actions(a: &crate::args::TouchArgs, _: &PlanCtx) -> Vec<Action> {
    let mut write = Action::new("touch.write").paths(&a.operands);
    if a.no_create {
        write = write.attr("no_create", true);
    }
    let mut out = vec![write];
    if let Some(r) = &a.reference {
        out.push(Action::new("touch.read").paths(std::slice::from_ref(r)));
    }
    out
}
