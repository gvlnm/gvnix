use gvnix_applet_api::prelude::*;
use gvnix_archive::zip::{Filter, Mode};

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "zip.read",
        class: ActionClass::Read,
        doc: "read the files that are stored, and the archive that is there",
    },
    ActionDef {
        name: "zip.write",
        class: ActionClass::Write,
        doc: "write the archive",
    },
    ActionDef {
        name: "zip.remove",
        class: ActionClass::Delete,
        doc: "-m: remove the files that were stored",
    },
];

fn action(name: &'static str, resources: Vec<Resource>) -> Action {
    resources
        .into_iter()
        .fold(Action::new(name), Action::resource)
}

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::ZipArgs, _: &PlanCtx) -> Vec<Action> {
    if a.help || a.about {
        return Vec::new();
    }
    let archive = (!a.to_output()).then(|| Resource::Path(a.file().into()));
    let mut files: Vec<Resource> = Vec::new();
    if a.mode != Mode::Delete {
        let names = a.names.iter().filter(|n| *n != "-");
        files.extend(names.map(|n| Resource::Path(n.into())));
    }
    let lists = a.exclude.iter().chain(a.include.iter().flatten());
    let lists = lists.filter_map(|f| match f {
        Filter::File(f, _) => Some(Resource::Path(f.into())),
        Filter::Pattern(_) => None,
    });
    let mut read: Vec<Resource> = archive.iter().cloned().collect();
    read.extend(files.iter().cloned());
    read.extend(lists);
    let mut v = vec![
        action("zip.read", read),
        action("zip.write", archive.into_iter().collect()),
    ];
    if a.remove {
        v.push(action("zip.remove", files));
    }
    v
}
