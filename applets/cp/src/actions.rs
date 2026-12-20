use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5). The table has five rows; two of them
/// name `cp.read`, so four distinct actions are declared here, and `cp-actions-5` in the
/// golden suite covers the second `cp.read` row (its `recursive` attribute).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "cp.read",
        class: ActionClass::Read,
        doc: "read each SOURCE: its metadata, and its contents unless -l/-s links it",
    },
    ActionDef {
        name: "cp.write",
        class: ActionClass::Write,
        doc: "write the destination: a new file, or an existing one being replaced",
    },
    ActionDef {
        name: "cp.overwrite",
        class: ActionClass::Delete,
        doc: "-f / --remove-destination: remove the destination before opening it",
    },
    ActionDef {
        name: "cp.preserve_owner",
        class: ActionClass::Admin,
        doc: "-p / -a / --preserve=ownership: chown the destination to the source's owner",
    },
];

/// The actions of this invocation, exactly as spec card §5 maps them.
///
/// The resources are the *operands*: `cp` names its destination by one operand
/// (`DEST`, or the `-t DIRECTORY` argument) and then makes one path per source under it, so
/// the paths of a recursive copy are authorized as they are reached, by `AuthFs` itself
/// (04 §5: "sub-paths via `authorize_path`"). The same holds for `cp.read` with `-r`: the
/// directory operand is listed here, and every file the walk opens is checked by the call
/// that opens it.
pub fn actions(a: &crate::args::CpArgs, _: &PlanCtx) -> Vec<Action> {
    let mut out = Vec::new();

    // §5 row 1 ("always") and row 5 ("-r/-R/-a"): one `cp.read`, with the sources and,
    // when the copy is recursive, the `recursive` attribute.
    let mut read = Action::new("cp.read").files(&a.operands);
    if a.recursive {
        read = read.attr("recursive", true);
    }
    out.push(read);

    // §5 row 2 ("always").
    let dst = a.destination_operand();
    if !dst.is_empty() {
        out.push(Action::new("cp.write").files(&dst));
    }

    // §5 row 3: `-f` and `--remove-destination` both remove a destination file (GNU's
    // `unlink_dest_after_failed_open` and `unlink_dest_before_opening`).
    if a.unlink_dest_after_failed_open || a.unlink_dest_before_opening {
        out.push(Action::new("cp.overwrite").files(&dst));
    }

    // §5 row 4: any way of asking for the owner (`-p`, `-a`, `--preserve=ownership`).
    if a.preserve.ownership {
        out.push(Action::new("cp.preserve_owner").files(&dst));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    fn find(args: &[&str], name: &str) -> Action {
        acts(args)
            .into_iter()
            .find(|x| x.name == name)
            .unwrap_or_else(|| panic!("{} has no {name} action: {args:?}", args.join(" ")))
    }

    /// G3 item 2, spec card §5 row 1: `cp.read` always, with every source in order. `-` is
    /// a file called `-` for `cp` too (measured: `cp - f` copies the file `-`), so it is a
    /// resource like any other, and `files` is the right constructor (04 §5).
    #[test]
    fn read_is_always_there_with_the_sources() {
        let v = find(&["a", "-", "b c", "dest"], "cp.read");
        assert_eq!(
            v.resources,
            vec![
                Resource::Path("a".into()),
                Resource::Path("-".into()),
                Resource::Path("b c".into()),
                Resource::Path("dest".into()),
            ]
        );
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "cp.read")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Read);
        assert!(!def.doc.trim().is_empty());
        for d in MANIFEST {
            assert!(d.name.starts_with("cp."), "{}", d.name);
            assert!(!d.doc.trim().is_empty(), "{}", d.name);
        }
    }

    /// Spec card §5 row 2: `cp.write` with the destination operand — the last one, or the
    /// `-t` argument.
    #[test]
    fn write_names_the_destination_operand() {
        assert_eq!(
            find(&["s", "d"], "cp.write").resources,
            vec![Resource::Path("d".into())]
        );
        assert_eq!(
            find(&["-t", "dir", "a", "b"], "cp.write").resources,
            vec![Resource::Path("dir".into())]
        );
        assert_eq!(
            find(&["-T", "s", "d"], "cp.write").resources,
            vec![Resource::Path("d".into())],
            "-T makes the last operand a file: still the destination"
        );
    }

    /// Spec card §5 row 3: only `-f` and `--remove-destination` add `cp.overwrite`.
    #[test]
    fn overwrite_is_the_force_options() {
        assert!(acts(&["s", "d"]).iter().all(|a| a.name != "cp.overwrite"));
        assert!(
            acts(&["-r", "-p", "s", "d"])
                .iter()
                .all(|a| a.name != "cp.overwrite")
        );
        for args in [
            &["-f", "s", "d"][..],
            &["--remove-destination", "s", "d"][..],
        ] {
            let a = find(args, "cp.overwrite");
            assert_eq!(a.resources, vec![Resource::Path("d".into())]);
        }
        assert_eq!(
            MANIFEST
                .iter()
                .find(|d| d.name == "cp.overwrite")
                .expect("in manifest")
                .class,
            ActionClass::Delete
        );
    }

    /// Spec card §5 row 4: `cp.preserve_owner` for `-p`, `-a` and `--preserve=ownership`
    /// (and not for `-v` or `-r` alone). `--no-preserve=ownership` takes it away again, as
    /// it clears the flag in GNU's `decode_preserve_arg`.
    #[test]
    fn preserve_owner_is_the_ownership_options() {
        for args in [
            &["-p", "s", "d"][..],
            &["-a", "s", "d"][..],
            &["--preserve=ownership", "s", "d"][..],
            &["--preserve=mode,ownership", "s", "d"][..],
            &["--preserve=all", "s", "d"][..],
            &["--pr=own", "s", "d"][..],
        ] {
            let a = find(args, "cp.preserve_owner");
            assert_eq!(a.resources, vec![Resource::Path("d".into())]);
        }
        for args in [
            &["s", "d"][..],
            &["-r", "-v", "s", "d"][..],
            &["--preserve=mode", "s", "d"][..],
            &["-p", "--no-preserve=ownership", "s", "d"][..],
            &["--preserve=all", "--no-preserve=all", "s", "d"][..],
        ] {
            assert!(
                acts(args).iter().all(|a| a.name != "cp.preserve_owner"),
                "{args:?}"
            );
        }
        assert_eq!(
            MANIFEST
                .iter()
                .find(|d| d.name == "cp.preserve_owner")
                .expect("in manifest")
                .class,
            ActionClass::Admin
        );
    }

    /// Spec card §5 row 5: `-r`, `-R`, `-a` put `recursive` on the `cp.read` action; the
    /// sub-paths are not resources of the plan, they are authorized by the walk.
    #[test]
    fn recursive_is_an_attribute_of_read() {
        assert_eq!(find(&["s", "d"], "cp.read").attrs, Vec::new());
        for args in [
            &["-r", "s", "d"][..],
            &["-R", "s", "d"][..],
            &["--recursive", "s", "d"][..],
            &["-a", "s", "d"][..],
        ] {
            assert_eq!(
                find(args, "cp.read").attrs,
                vec![("recursive", Value::Bool(true))],
                "{args:?}"
            );
        }
        // one `cp.read`, whatever the flags
        assert_eq!(
            acts(&["-rfpa", "s", "d"])
                .iter()
                .filter(|a| a.name == "cp.read")
                .count(),
            1
        );
    }

    /// `-v`, `-l`, `-s`, `-u`, `-n`, `-d`, `-H/-L/-P`, `--parents`, `-t`: none of them adds
    /// or removes an action beyond what the table says.
    #[test]
    fn the_other_flags_change_nothing() {
        for args in [
            &["-v", "s", "d"][..],
            &["-l", "s", "d"][..],
            &["-s", "s", "d"][..],
            &["-u", "s", "d"][..],
            &["-n", "s", "d"][..],
            &["-d", "-r", "s", "d"][..],
            &["-H", "s", "d"][..],
            &["-L", "s", "d"][..],
            &["-P", "s", "d"][..],
            &["--parents", "s", "d"][..],
            &["-t", "dir", "s"][..],
        ] {
            let names: Vec<&str> = acts(args).iter().map(|a| a.name).collect();
            assert_eq!(names, ["cp.read", "cp.write"], "{args:?}");
        }
    }
}
