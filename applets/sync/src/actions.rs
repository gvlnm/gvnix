use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): two actions, one per argument shape.
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "sync.all",
        class: ActionClass::Write,
        doc: "no FILE: flush every file system's cached writes (sync(2))",
    },
    ActionDef {
        name: "sync.file",
        class: ActionClass::Read,
        doc: "FILE…: flush each FILE's cached writes (fsync); -d only the data \
              (fdatasync), -f the whole file system holding it (syncfs)",
    },
];

/// The actions of this invocation, exactly as spec card §5 maps them: no FILE →
/// `sync.all`, no resources; FILEs → `sync.file`, `Path(each FILE)`, and the `mode`
/// attribute — `file` (the default), `data` (`-d`) or `file-system` (`-f`).
///
/// `Action::files`, not `Action::paths`: for `sync` a `-` operand is a FILE called `-`,
/// not the stage input (the card's Input is none; `sync -` opens the file `-`, measured),
/// so it is a resource like any other.
pub fn actions(a: &crate::args::SyncArgs, _: &PlanCtx) -> Vec<Action> {
    if a.operands.is_empty() {
        // `sync`, and `sync -f`: `sync(2)`, not a path operation — the action says it.
        return vec![Action::new("sync.all")];
    }
    let mode = if a.data {
        "data"
    } else if a.file_system {
        "file-system"
    } else {
        "file"
    };
    vec![
        Action::new("sync.file")
            .files(&a.operands)
            .attr("mode", mode),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// G3 item 2, spec card §5: no FILE → `sync.all` with no resources.
    #[test]
    fn no_file_is_sync_all() {
        for args in [&[][..], &["-f"][..]] {
            let v = acts(args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "sync.all", "{args:?}");
            assert!(v[0].resources.is_empty(), "{args:?}");
            assert!(v[0].attrs.is_empty(), "{args:?}");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "sync.all")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Write);
        assert!(!def.doc.is_empty());
    }

    /// Spec card §5: FILEs → `sync.file`, each FILE a resource, in order.
    #[test]
    fn files_are_sync_file_with_every_operand() {
        let v = acts(&["a", "-", "b c", "./d/e"]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "sync.file");
        assert_eq!(
            v[0].resources,
            vec![
                Resource::Path("a".into()),
                Resource::Path("-".into()),
                Resource::Path("b c".into()),
                Resource::Path("./d/e".into()),
            ],
            "`-` names a FILE called `-` for sync, so it is a resource"
        );
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "sync.file")
            .expect("in manifest");
        assert_eq!(
            def.class,
            ActionClass::Read,
            "the core checks the open as Read"
        );
        assert!(!def.doc.is_empty());
    }

    /// Spec card §5: the `mode` attribute, one of `file`, `data`, `file-system`.
    #[test]
    fn mode_is_an_attribute() {
        assert_eq!(
            acts(&["a"])[0].attrs,
            vec![("mode", Value::from("file"))],
            "the default flush is fsync: mode=file"
        );
        assert_eq!(
            acts(&["-d", "a"])[0].attrs,
            vec![("mode", Value::from("data"))]
        );
        assert_eq!(
            acts(&["-f", "a"])[0].attrs,
            vec![("mode", Value::from("file-system"))]
        );
    }
}
