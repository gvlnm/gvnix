use gvnix_applet_api::prelude::*;
use gvnix_archive::tar::{Item, Mode, Old};
use gvnix_compress::opts::os_from_bytes;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "tar.read",
        class: ActionClass::Read,
        doc: "read the archive (-t, -x, -r, -u), and the files that are stored",
    },
    ActionDef {
        name: "tar.write",
        class: ActionClass::Write,
        doc: "-c, -r, -u: write the archive",
    },
    ActionDef {
        name: "tar.extract",
        class: ActionClass::Write,
        doc: "-x: create files and folders, with their modes and times",
    },
    ActionDef {
        name: "tar.overwrite",
        class: ActionClass::Delete,
        doc: "-x without -k: replace what has the name of a member",
    },
    ActionDef {
        name: "tar.set_owner",
        class: ActionClass::Admin,
        doc: "-x --same-owner: give files to the owners in the archive (root does it by itself)",
    },
];

fn action(name: &'static str, resources: Vec<Resource>) -> Action {
    resources
        .into_iter()
        .fold(Action::new(name), Action::resource)
}

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::TarArgs, _: &PlanCtx) -> Vec<Action> {
    if a.usage {
        return Vec::new();
    }
    let archive = Resource::Path(PathBuf::from(&a.file));
    let stores = matches!(a.mode, Mode::Create | Mode::Append | Mode::Update);
    let mut read = Vec::new();
    if a.mode != Mode::Create && !a.is_stdio() {
        read.push(archive.clone());
    }
    let mut dirs = Vec::new();
    let mut dir = PathBuf::new();
    let mut loose = false;
    for i in &a.items {
        match i {
            Item::Name(p) => {
                loose = true;
                if stores {
                    read.push(Resource::Path(dir.join(os_from_bytes(&p.text))));
                }
            }
            Item::Chdir(d) => {
                // names before the first -C go where the command runs
                if loose && dirs.is_empty() {
                    dirs.push(Resource::Path(".".into()));
                }
                dir.push(d);
                dirs.push(Resource::Path(dir.clone()));
            }
            Item::List(f, ..) | Item::ExcludeFrom(f, _) if f != "-" => {
                read.push(Resource::Path(f.into()));
            }
            _ => {}
        }
    }
    if dirs.is_empty() {
        dirs.push(Resource::Path(".".into()));
    }
    let mut v = vec![action("tar.read", read)];
    if stores {
        let to = (!a.is_stdio()).then_some(archive).into_iter().collect();
        v.push(action("tar.write", to));
    }
    if a.mode == Mode::Extract && !a.to_stdout {
        v.push(action("tar.extract", dirs.clone()));
        if !matches!(a.old, Old::Keep | Old::Skip) {
            v.push(action("tar.overwrite", dirs.clone()));
        }
        if a.same_owner == Some(true) {
            v.push(action("tar.set_owner", dirs));
        }
    }
    v
}
