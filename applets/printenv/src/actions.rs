use gvnix_applet_api::prelude::*;

/// Spec card §9: `printenv` has one action. It reads the stage's environment and changes
/// nothing — not even when an operand looks like an assignment (`printenv A=B` prints nothing
/// and assigns nothing, spec card §7 pitfall 2), so there is no write action to declare and no
/// resource: the environment is not a path, and the core hands it to the stage.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "printenv.read",
    class: ActionClass::Read,
    doc: "print the values of the named variables, or every variable of the environment",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them: one
/// row, `always` → `printenv.read`, with **no** resources and **no** attrs.
///
/// The operands are deliberately not carried as an attribute. The card's column says `none`,
/// and one action is the whole authority `printenv` asks for: it reads the stage's environment
/// as a unit, so naming which entries this run happens to print would let a policy allow
/// `HOME` and refuse `PATH` on the same single read — a distinction the action model does not
/// make here (the environment is not a path, and `printenv` can be asked for any name by the
/// same command line).
pub fn actions(a: &crate::args::PrintenvArgs, _: &PlanCtx) -> Vec<Action> {
    let _ = a; // spec card §5: `always`, whatever the operands
    vec![Action::new("printenv.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The actions of the command line `argv`, with the class the dispatcher takes from the
    /// manifest. The tables below spell the whole command line; `parse_of` takes what comes
    /// after the program word, which is what the core hands the applet (04 §2).
    fn acts(argv: &[&str]) -> Vec<Action> {
        let a = crate::args::parse_of(&argv[1..]);
        actions(&a, &PlanCtx::default())
            .into_iter()
            .map(|mut x| {
                x.class = MANIFEST.iter().find(|d| d.name == x.name).map(|d| d.class);
                x
            })
            .collect()
    }

    /// G3 item 2: the row of spec card §5 — `always`, one `printenv.read`, no resources, no
    /// attrs.
    #[test]
    fn listing_the_environment_reads_it() {
        for argv in [
            vec!["printenv"],
            vec!["printenv", "-0"],
            vec!["printenv", "--"],
        ] {
            let v = acts(&argv);
            assert_eq!(v.len(), 1, "{argv:?}");
            assert_eq!(v[0].name, "printenv.read", "{argv:?}");
            assert_eq!(v[0].class, Some(ActionClass::Read), "{argv:?}");
            assert!(v[0].attrs.is_empty(), "{argv:?}: {:?}", v[0].attrs);
            assert!(v[0].resources.is_empty(), "{argv:?}");
        }
    }

    /// The same row for the named form: naming variables asks for the same read of the same
    /// environment, so the action carries neither resources nor attrs (spec card §5).
    #[test]
    fn naming_variables_is_the_same_action() {
        for argv in [
            vec!["printenv", "HOME", "PATH"],
            vec!["printenv", "HOME", "HOME"],
            vec!["printenv", "-0", "A"],
            vec!["printenv", "--null", "A", "B"],
            vec!["printenv", "--", "A"],
            vec!["printenv", "A=B"],
            vec!["printenv", ""],
            vec!["printenv", "-"],
            vec!["printenv", "NOPE"],
        ] {
            let v = acts(&argv);
            assert_eq!(v.len(), 1, "{argv:?}");
            assert_eq!(v[0].name, "printenv.read", "{argv:?}");
            assert_eq!(v[0].class, Some(ActionClass::Read), "{argv:?}");
            assert!(v[0].resources.is_empty(), "the environment is not a path");
            assert!(v[0].attrs.is_empty(), "{}: {:?}", v[0].name, v[0].attrs);
        }
    }

    /// The usage errors (`--bogus`, `-Z`) never reach `actions()`: the core stops the run at
    /// the option check (04 §2), so nothing here invents an action for them.
    #[test]
    fn a_usage_error_has_no_action_to_give() {
        for argv in [&["--bogus"][..], &["-Z"][..], &["--=x"][..], &["-h"][..]] {
            assert!(
                crate::args::command()
                    .try_get_matches_from(
                        std::iter::once(OsString::from("printenv"))
                            .chain(argv.iter().map(OsString::from))
                    )
                    .is_err(),
                "{argv:?} is no option of this command, so the core stops the run there"
            );
        }
    }

    /// Every action this module can return is in the manifest (04 §5, gate G8), and the
    /// manifest holds nothing else.
    #[test]
    fn the_manifest_covers_every_action() {
        for argv in [
            vec!["printenv"],
            vec!["printenv", "-0"],
            vec!["printenv", "HOME"],
            vec!["printenv", "HOME", "PATH"],
        ] {
            for act in acts(&argv) {
                assert!(
                    MANIFEST.iter().any(|d| d.name == act.name),
                    "{} not in manifest()",
                    act.name
                );
            }
        }
        assert_eq!(MANIFEST.len(), 1);
        for d in MANIFEST {
            assert!(!d.doc.is_empty(), "{}", d.name);
            assert_eq!(d.class, ActionClass::Read, "{}", d.name);
        }
    }
}
