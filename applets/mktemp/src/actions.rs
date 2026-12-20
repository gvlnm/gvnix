use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always, `Write`, on the
/// target directory.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "mktemp.create",
    class: ActionClass::Write,
    doc: "create one temporary file (mode 0600) or, with -d, one directory (mode 0700) in \
          the target directory and print its name; -u only prints a name it would create",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: `mktemp.create` for
/// every argument vector, with `Path(target directory)`.
///
/// The directory is the one `parse()` resolved — `-p`/`--tmpdir`'s value, `$TMPDIR`,
/// `/tmp`, or the parent of a TEMPLATE that names one itself — so the policy sees the
/// directory the name will be created in, not the name (which does not exist yet).
pub fn actions(a: &crate::args::MktempArgs, _: &PlanCtx) -> Vec<Action> {
    vec![
        Action::new("mktemp.create").resource(Resource::Path(crate::platform::path_from_bytes(
            &a.directory,
        ))),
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

    /// G3 item 2, spec card §5 row 1: one action, always, with the target directory.
    #[test]
    fn one_action_always() {
        for args in [
            &[][..],
            &["-d"][..],
            &["-u"][..],
            &["-q"][..],
            &["-p", "d"][..],
            &["--tmpdir"][..],
            &["-t", "f.XXXX"][..],
            &["--suffix=.txt", "a/bXXX"][..],
        ] {
            let v = acts(args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "mktemp.create", "{args:?}");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "mktemp.create")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Write);
        assert!(!def.doc.trim().is_empty());
    }

    /// Which directory the resource names: the `-p` value as typed, else `$TMPDIR`, else
    /// `/tmp`, else the TEMPLATE's own parent.
    #[test]
    fn the_resource_is_the_target_directory() {
        for (args, want) in [
            (vec![], "/tmp"),
            (vec!["-p", "."], "."),
            (vec!["--tmpdir=d"], "d"),
            (vec!["-p", "a", "--tmpdir=b"], "b"),
            (vec!["-t", "f.XXXX"], "/tmp"),
            (vec!["fXXX"], "."),
            (vec!["a/bXXX"], "a"),
            (vec!["./fXXX"], "."),
            (vec!["/fXXX"], "/"),
        ] {
            let v = acts(&args);
            assert_eq!(
                v[0].resources,
                vec![Resource::Path(want.into())],
                "{args:?}"
            );
        }
    }

    /// The card's §5 row has no attributes: no flag changes the action, only what it does.
    #[test]
    fn no_attributes() {
        for args in [
            &[][..],
            &["-d"][..],
            &["-u", "fXXX"][..],
            &["-q", "-t", "f.XXXX"][..],
        ] {
            assert!(acts(args)[0].attrs.is_empty(), "{args:?}");
        }
    }
}
