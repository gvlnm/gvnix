use gvnix_applet_api::prelude::*;
use gvnix_archive::zip::Old;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "unzip.read",
        class: ActionClass::Read,
        doc: "read the archive",
    },
    ActionDef {
        name: "unzip.extract",
        class: ActionClass::Write,
        doc: "create files and folders, with their modes and times",
    },
    ActionDef {
        name: "unzip.overwrite",
        class: ActionClass::Delete,
        doc: "without -n: replace what has the name of a member (asked for, unless -o)",
    },
    ActionDef {
        name: "unzip.set_owner",
        class: ActionClass::Admin,
        doc: "-X: give files to the owners in the archive",
    },
];

fn action(name: &'static str, resources: Vec<Resource>) -> Action {
    resources
        .into_iter()
        .fold(Action::new(name), Action::resource)
}

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::UnzipArgs, _: &PlanCtx) -> Vec<Action> {
    if a.help || a.about {
        return Vec::new();
    }
    let archive = (!a.is_stdin()).then(|| Resource::Path(a.archive.clone().into()));
    let mut v = vec![action("unzip.read", archive.into_iter().collect())];
    if a.extracts() {
        let dir = a.dir.clone().unwrap_or_else(|| ".".into());
        let dir = || vec![Resource::Path(dir.clone().into())];
        v.push(action("unzip.extract", dir()));
        if a.old != Old::Keep {
            v.push(action("unzip.overwrite", dir()));
        }
        if a.owners {
            v.push(action("unzip.set_owner", dir()));
        }
    }
    v
}
