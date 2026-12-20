use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, whatever the arguments.
/// Nothing `comm` does is a change to the system — reading, comparing and printing are the
/// one action — and no flag adds or removes one: `-1`/`-2`/`-3`, `--output-delimiter`,
/// `--total` and `-z` change only what is printed, and `--check-order`/`--nocheck-order`
/// only how far the input is checked.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "comm.read",
    class: ActionClass::Read,
    doc: "read FILE1 and FILE2 in line order and print the three columns",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `comm.read` with one `Path` resource per operand. `-` names no path (the stage input is
/// not a path); an operand that cannot be opened is reported by the run, as the reference
/// does.
pub fn actions(a: &crate::args::CommArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("comm.read").paths(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(argv: &[&str]) -> Vec<Action> {
        let (m, ctx) = crate::args::matches_for(argv);
        let a = crate::args::parse(&m, &ctx).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// Spec card §5, the one row of the table: `comm.read`, Read, Path(FILE1) Path(FILE2).
    #[test]
    fn the_one_action_names_both_operands() {
        for argv in [
            vec!["a", "b"],
            vec!["-1", "a", "b"],
            vec!["--total", "--output-delimiter=,", "a", "b"],
            vec!["-z", "--check-order", "a", "b"],
            vec!["--nocheck-order", "-123", "a", "b"],
        ] {
            let got = acts(&argv);
            assert_eq!(got.len(), 1, "{argv:?}");
            assert_eq!(got[0].name, "comm.read", "{argv:?}");
            assert_eq!(
                got[0].resources,
                [Resource::Path("a".into()), Resource::Path("b".into())],
                "{argv:?}"
            );
            assert!(got[0].attrs.is_empty(), "{argv:?}");
        }
    }

    /// `-` is the stage input, not a path (04 §5: `Action::paths` skips it).
    #[test]
    fn a_dash_operand_adds_no_path() {
        for (argv, want) in [
            (vec!["-", "b"], vec![Resource::Path("b".into())]),
            (vec!["a", "-"], vec![Resource::Path("a".into())]),
            (vec!["-", "-"], vec![]),
        ] {
            let got = acts(&argv);
            assert_eq!(got[0].resources, want, "{argv:?}");
        }
    }

    /// Every action `actions()` can return is in the manifest (04 §5, G8).
    #[test]
    fn actions_are_in_the_manifest() {
        for argv in [
            vec!["a", "b"],
            vec!["-1", "-2", "-3", "--total", "-z", "a", "b"],
            vec!["-", "-"],
        ] {
            for act in acts(&argv) {
                assert!(
                    MANIFEST.iter().any(|d| d.name == act.name),
                    "{} not in the manifest",
                    act.name
                );
            }
        }
        for d in MANIFEST {
            assert!(!d.doc.is_empty(), "{} has no doc", d.name);
            assert!(d.name.starts_with("comm."), "{}", d.name);
        }
    }
}
