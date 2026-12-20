use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "stty.read",
        class: ActionClass::Read,
        doc: "always",
    },
    ActionDef {
        name: "stty.set",
        class: ActionClass::Write,
        doc: "any setting given",
    },
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `stty.read` always, `stty.set` when a setting is given (the display runs then, and
/// changes nothing). With `-F DEVICE` both carry the device as their path; the core checks
/// opening it as the Read and every change as a Write of the terminal's path (api-0.136).
pub fn actions(a: &crate::args::SttyArgs, _: &PlanCtx) -> Vec<Action> {
    let mut out = vec![read(&a.device)];
    if !a.show() {
        out.push(set(&a.device));
    }
    out
}

fn with_device(action: Action, device: &Option<OsString>) -> Action {
    match device {
        Some(p) => action.resource(Resource::Path(p.clone().into())),
        None => action,
    }
}

fn read(device: &Option<OsString>) -> Action {
    with_device(Action::new("stty.read"), device)
}

fn set(device: &Option<OsString>) -> Action {
    with_device(Action::new("stty.set"), device)
}
