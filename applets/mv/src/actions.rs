use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "mv.move",
        class: ActionClass::Write,
        doc: "rename each source to its destination, or copy it there when the rename \
              cannot be done (cross-device); with -t the destination is that directory",
    },
    ActionDef {
        name: "mv.remove_source",
        class: ActionClass::Delete,
        doc: "remove each source after it was copied (a rename needs no removal); for a \
              copied directory tree, its contents with it, as GNU's rm() call does",
    },
    ActionDef {
        name: "mv.overwrite",
        class: ActionClass::Delete,
        doc: "-f: replace an existing destination without asking",
    },
];

/// The plan-time view of the operands: `(sources, destination)`. With `-t DIR` every
/// operand is a source and DIR is the destination; otherwise the last operand is the
/// destination (`mv.c:440-441`, `mv.c:465-482`). Whether a two-operand `SOURCE DEST`
/// turns out to name a directory is decided at run time, like GNU's
/// `target_directory_operand` probe; the declared destination stays the operand.
pub fn layout(a: &crate::args::MvArgs) -> (Vec<OsString>, Option<OsString>) {
    if let Some(t) = &a.target_directory {
        (a.operands.clone(), Some(t.clone()))
    } else if a.operands.len() >= 2 {
        let dst = a.operands[a.operands.len() - 1].clone();
        (a.operands[..a.operands.len() - 1].to_vec(), Some(dst))
    } else {
        (a.operands.clone(), None)
    }
}

/// The actions of this invocation, exactly as spec card §5 maps them.
///
/// `Action::files`, not `Action::paths`: for `mv` a `-` operand is a file named `-`, not
/// the stage input (`mv - b` moves the file `-`; `mv` reads no port), so it is a resource
/// like any other.
pub fn actions(a: &crate::args::MvArgs, _: &PlanCtx) -> Vec<Action> {
    let (src, dst) = layout(a);
    let dsts: Vec<OsString> = dst.into_iter().collect();
    let mut v = vec![
        Action::new("mv.move").files(&dsts),
        Action::new("mv.remove_source").files(&src),
    ];
    if a.interactive == crate::args::Interactive::Yes {
        v.push(Action::new("mv.overwrite").files(&dsts));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// The resources as paths. `Resource::Path` is what `Action::files` adds (04 §5).
    fn paths(a: &Action) -> Vec<OsString> {
        a.resources
            .iter()
            .filter_map(|r| match r {
                Resource::Path(p) => Some(p.as_os_str().to_os_string()),
                _ => None,
            })
            .collect()
    }

    /// The manifest is the card's table: three actions, those classes, all documented.
    #[test]
    fn the_manifest_is_the_actions_table() {
        let names: Vec<&str> = MANIFEST.iter().map(|d| d.name).collect();
        assert_eq!(names, ["mv.move", "mv.remove_source", "mv.overwrite"]);
        for d in MANIFEST {
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
        assert_eq!(MANIFEST[0].class, ActionClass::Write);
        assert_eq!(MANIFEST[1].class, ActionClass::Delete);
        assert_eq!(MANIFEST[2].class, ActionClass::Delete);
    }

    /// G3 item 2, row 1 and 2: `mv.move` (Write, the destination) and
    /// `mv.remove_source` (Delete, each source) for every argument vector.
    #[test]
    fn move_and_remove_source_always() {
        for args in [
            &["a", "b"][..],
            &["-v", "a", "b"][..],
            &["-T", "a", "b"][..],
            &["--strip-trailing-slashes", "a", "b"][..],
        ] {
            let v = acts(args);
            assert_eq!(v.len(), 2, "{args:?}");
            assert_eq!(v[0].name, "mv.move");
            assert_eq!(paths(&v[0]), [OsString::from("b")], "{args:?}");
            assert_eq!(v[1].name, "mv.remove_source");
            assert_eq!(paths(&v[1]), [OsString::from("a")], "{args:?}");
        }
        // several sources: one `mv.move` on the last operand, one path per source
        let v = acts(&["a", "b", "dest"]);
        assert_eq!(paths(&v[0]), [OsString::from("dest")]);
        assert_eq!(paths(&v[1]), [OsString::from("a"), OsString::from("b")]);
        // `-t DIR`: DIR is the destination, every operand a source
        let v = acts(&["-t", "d", "a", "b"]);
        assert_eq!(paths(&v[0]), [OsString::from("d")]);
        assert_eq!(paths(&v[1]), [OsString::from("a"), OsString::from("b")]);
        // `-` names a file called `-`
        let v = acts(&["-", "b"]);
        assert_eq!(paths(&v[0]), [OsString::from("b")]);
        assert_eq!(paths(&v[1]), [OsString::from("-")]);
    }

    /// G3 item 2, row 3: `mv.overwrite` only with `-f`, on the destination.
    #[test]
    fn overwrite_only_with_force() {
        assert_eq!(acts(&["a", "b"]).len(), 2);
        for args in [
            &["-f", "a", "b"][..],
            &["--force", "a", "b"][..],
            &["-fv", "a", "b"][..],
        ] {
            let v = acts(args);
            assert_eq!(v.len(), 3, "{args:?}");
            assert_eq!(v[2].name, "mv.overwrite");
            assert_eq!(paths(&v[2]), [OsString::from("b")], "{args:?}");
        }
        // `-n` and `--update=…` do not add it, and `-n` after `-f` wins (args.rs)
        assert_eq!(acts(&["-n", "a", "b"]).len(), 2);
        assert_eq!(acts(&["-f", "-n", "a", "b"]).len(), 2);
        assert_eq!(acts(&["--update=none", "a", "b"]).len(), 2);
        // `--update=none` after `-f` wins: the last of those options sets
        // `x.interactive`, so there is nothing to overwrite without asking (mv.c:403-407)
        assert_eq!(acts(&["-f", "--update=none", "a", "b"]).len(), 2);
        assert_eq!(acts(&["--update=none", "-f", "a", "b"]).len(), 3);
        // with `-t` the destination is the target directory
        let v = acts(&["-f", "-t", "d", "a"]);
        assert_eq!(paths(&v[2]), [OsString::from("d")]);
    }

    /// The attributes of the card's table: none. Options that change what is *reported*
    /// or *replaced* are not action attributes; only `-f` changes the action set.
    #[test]
    fn no_attributes() {
        for args in [
            &["a", "b"][..],
            &["-f", "-v", "-u", "a", "b"][..],
            &["-t", "d", "a"][..],
        ] {
            for a in acts(args) {
                assert!(a.attrs.is_empty(), "{args:?} {}", a.name);
            }
        }
    }

    #[test]
    fn the_layout_splits_the_operands() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["x", "y", "z"]),
            &crate::args::ctx_for(&["x", "y", "z"]),
        )
        .expect("parse");
        assert_eq!(
            layout(&a),
            (
                vec![OsString::from("x"), OsString::from("y")],
                Some(OsString::from("z"))
            )
        );
    }
}
