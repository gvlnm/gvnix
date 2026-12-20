use gvnix_applet_api::prelude::*;

/// The bits a *special* mode sets: `chmod.c:132` (`S_ISUID | S_ISGID | S_ISVTX`) and
/// gnulib's `CHMOD_MODE_BITS` upper half.
const SPECIAL: u32 = 0o7000;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "chmod.set_mode",
        class: ActionClass::Write,
        doc: "set the mode bits of each FILE operand, and of everything under it with -R",
    },
    ActionDef {
        name: "chmod.set_special",
        class: ActionClass::Admin,
        doc: "the mode adds setuid, setgid or the sticky bit, which the system may refuse \
              or silently clear",
    },
    ActionDef {
        name: "chmod.recursive_root",
        class: ActionClass::Admin,
        doc: "--no-preserve-root with -R: the walk may reach the root of the file system",
    },
];

/// Whether a mode specification can add a special bit. `actions()` is pure (04 §2), so
/// the file's own mode is not known here: what is asked is whether the specification
/// *can* set one, which is its effect on a mode with no bits set. That is the largest
/// result of gnulib's `mode_adjust`: for a directory the unmentioned setuid/setgid bits
/// are dropped from the value (`lib/modechange.c:338-380`, `omit_change`) and a real
/// umask only shrinks it further, so a specification that adds none here adds none to
/// any file.
pub fn adds_special_bits(spec: &str) -> bool {
    parse_gnu_mode_bits(spec, 0o100_000, 0).is_ok_and(|m| m.mode & SPECIAL != 0)
}

/// The actions of this invocation, exactly as spec card §5 maps them.
///
/// `Action::files`, not `Action::paths`: for `chmod` a `-` operand is a file called `-`
/// (`chmod 755 -` changes it), not the stage input, so it is a resource like any other.
/// Card §5 row 3: `-R` with `--no-preserve-root` (GNU's default, so no flag is needed
/// to ask for it) may reach `/`; `--preserve-root` is what stops it.
pub fn actions(a: &crate::args::ChmodArgs, _: &PlanCtx) -> Vec<Action> {
    let mut out = Vec::new();
    let mut set_mode = Action::new("chmod.set_mode").files(&a.operands);
    if a.recursive {
        set_mode = set_mode.attr("recursive", true);
    }
    out.push(set_mode);
    if a.mode.as_deref().is_some_and(adds_special_bits) {
        out.push(Action::new("chmod.set_special").files(&a.operands));
    }
    if a.recursive && !a.preserve_root {
        out.push(Action::new("chmod.recursive_root").resource(Resource::Path("/".into())));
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

    /// G3 item 2, card §5 row 1: `chmod.set_mode` always, with every operand as a path.
    #[test]
    fn set_mode_is_always_there() {
        for (args, want) in [
            (&["755", "f"][..], "f"),
            (&["-c", "u+x", "f"][..], "f"),
            (&["--reference", "r", "f"][..], "f"),
            (&["-R", "-v", "755", "d"][..], "d"),
            (&["-w", "-"][..], "-"),
        ] {
            let v = acts(args);
            assert_eq!(v[0].name, "chmod.set_mode", "{args:?}");
            assert_eq!(
                v[0].resources,
                vec![Resource::Path(want.into())],
                "{args:?}"
            );
        }
        let v = acts(&["755", "a", "-", "b c", "./d/e"]);
        assert_eq!(
            v[0].resources,
            vec![
                Resource::Path("a".into()),
                Resource::Path("-".into()),
                Resource::Path("b c".into()),
                Resource::Path("./d/e".into()),
            ],
            "`-` is a file named `-` for chmod"
        );
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "chmod.set_mode")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Write);
        assert!(!def.doc.is_empty());
    }

    /// `-R` is the `recursive` attribute of that action, nothing else (card §5).
    #[test]
    fn recursive_is_an_attribute() {
        assert_eq!(acts(&["755", "f"])[0].attrs, []);
        assert_eq!(
            acts(&["-R", "755", "f"])[0].attrs,
            [("recursive", Value::Bool(true))]
        );
        assert_eq!(
            acts(&["--recursive", "755", "f"])[0].attrs,
            [("recursive", Value::Bool(true))]
        );
        // the reporting flags change nothing here
        for args in [
            &["-v", "755", "f"][..],
            &["-c", "755", "f"][..],
            &["-f", "755", "f"][..],
        ] {
            assert_eq!(acts(args)[0].attrs, Vec::<(&str, Value)>::new(), "{args:?}");
            assert_eq!(acts(args).len(), 1, "{args:?}");
        }
    }

    /// Card §5 row 2: `chmod.set_special` (Admin) when the mode adds a special bit.
    #[test]
    fn a_special_mode_adds_an_admin_action() {
        for spec in [
            "u+s", "g+s", "o+t", "+s", "a+s", "4755", "7777", "2755", "04755", "a=st", "=s", "+t",
        ] {
            let v = acts(&[spec, "f"]);
            assert_eq!(v.len(), 2, "{spec}");
            assert_eq!(v[1].name, "chmod.set_special", "{spec}");
            assert_eq!(v[1].resources, vec![Resource::Path("f".into())], "{spec}");
        }
        for spec in [
            "755", "0755", "u+x", "a=rwx", "u-s", "a-t", "go-w", "-s", "00755",
        ] {
            let v = acts(&[spec, "f"]);
            assert_eq!(v.len(), 1, "{spec} adds no special bit");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "chmod.set_special")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Admin);
        assert!(!def.doc.is_empty());
    }

    /// Card §5 row 3: with `-R` and the default (or explicit) `--no-preserve-root`, the
    /// walk may reach `/`.
    #[test]
    fn no_preserve_root_with_recursive_names_the_root() {
        let v = acts(&["-R", "--no-preserve-root", "755", "d"]);
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].name, "chmod.recursive_root");
        assert_eq!(v[1].resources, vec![Resource::Path("/".into())]);
        // GNU's default is `--no-preserve-root`, so `-R` alone may reach `/` too
        // (measured: `chmod -R 755 /` changes `/`).
        assert_eq!(acts(&["-R", "755", "d"])[1].name, "chmod.recursive_root");
        // without `-R` the walk never runs, and `--preserve-root` stops it at `/`
        assert_eq!(acts(&["--no-preserve-root", "755", "d"]).len(), 1);
        assert_eq!(acts(&["-R", "--preserve-root", "755", "d"]).len(), 1);
        // and `--preserve-root` after `--no-preserve-root` takes the ask back
        assert_eq!(
            acts(&["-R", "--no-preserve-root", "--preserve-root", "755", "d"]).len(),
            1
        );
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "chmod.recursive_root")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Admin);
        assert!(!def.doc.is_empty());
    }

    /// The predicate itself (G3 item 4): it is the specification, not the file.
    #[test]
    fn the_special_bit_predicate() {
        assert!(adds_special_bits("u+s"));
        assert!(adds_special_bits("a+t"));
        assert!(adds_special_bits("7777"));
        assert!(!adds_special_bits("a=rwx"));
        assert!(!adds_special_bits("u-s"));
        assert!(
            !adds_special_bits("0755"),
            "5 digits clear them, they do not add"
        );
        assert!(!adds_special_bits("bogus"), "an invalid mode is not a mode");
    }

    #[test]
    fn every_action_name_is_in_the_manifest() {
        for args in [
            &["755", "f"][..],
            &["-R", "--no-p", "u+s", "d"][..],
            &["--reference", "r", "f"][..],
        ] {
            for act in acts(args) {
                assert!(
                    MANIFEST.iter().any(|d| d.name == act.name),
                    "{} not in the manifest",
                    act.name
                );
            }
        }
    }
}
