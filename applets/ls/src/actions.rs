use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "ls.read",
    class: ActionClass::Read,
    doc: "read the operands (`.` without any); with -R the attr recursive=true, and every subdirectory is checked as it is read",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::LsArgs, _: &PlanCtx) -> Vec<Action> {
    let ops: Vec<OsString> = if a.operands.is_empty() {
        vec![OsString::from(".")]
    } else {
        a.operands.clone()
    };
    let mut act = Action::new("ls.read").paths(&ops);
    if a.recursive {
        // sub-paths are checked as they are read (AuthFs::read_dir, ctx.authorize_path)
        act = act.attr("recursive", true);
    }
    vec![act]
}
