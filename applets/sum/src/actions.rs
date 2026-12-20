use gvnix_applet_api::prelude::*;

use crate::args::SumArgs;

/// Spec card §5, the only row: this applet reads and never writes.
///
/// `-r`/`-s` choose an algorithm, which changes the bytes of the output, not the files this
/// stage may read: the action is the same whatever the algorithm.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "sum.read",
    class: ActionClass::Read,
    doc: "read the operands and print their BSD or System V checksum and block count",
}];

/// The actions of this invocation: one `sum.read`, with a `Resource::Path` per operand
/// (`Action::paths` skips `-`, which is the stage input and has no path). With no operand the
/// stage input is read and there is no path at all (spec card §5, "always").
pub fn actions(a: &SumArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("sum.read").paths(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        actions(&a, &PlanCtx::default())
    }

    fn names(ops: &[&str]) -> Vec<String> {
        let a = SumArgs {
            operands: ops.iter().map(OsString::from).collect(),
            display: None,
            sysv: false,
        };
        actions(&a, &PlanCtx::default())
            .first()
            .map(|x| {
                x.resources
                    .iter()
                    .filter_map(|r| match r {
                        Resource::Path(p) => Some(p.display().to_string()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The default action: one `sum.read`, no path for the stage input (spec card §5,
    /// "always").
    #[test]
    fn no_operand_is_one_read_with_no_path() {
        let v = acts(&[]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "sum.read");
        // `actions()` leaves the class for the dispatcher to fill from the manifest.
        assert_eq!(v[0].class, None);
        assert_eq!(
            MANIFEST[0].class,
            ActionClass::Read,
            "spec card §5: a Read row"
        );
        assert!(v[0].resources.is_empty());
    }

    /// Each operand becomes a `Resource::Path`, in order; `-` does not (04 §5).
    #[test]
    fn each_operand_is_a_path() {
        assert_eq!(names(&["a", "b c"]), ["a", "b c"]);
        assert_eq!(names(&["-", "a"]), ["a"]);
    }

    /// `-r`/`-s` choose an algorithm, which changes what is computed, never the action: same
    /// name, same class, same paths (spec card §5).
    #[test]
    fn the_algorithm_options_use_the_same_action() {
        for args in [
            vec!["-s", "f"],
            vec!["-r", "f"],
            vec!["f"],
            vec!["-sr", "a", "b"],
        ] {
            let v = acts(&args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "sum.read", "{args:?}");
        }
        assert_eq!(acts(&["-s", "f"])[0].name, acts(&["f"])[0].name);
    }

    /// `--help`/`--version` ask for nothing.
    #[test]
    fn display_reads_nothing() {
        for args in [vec!["--help"], vec!["--version"]] {
            let v = acts(&args);
            assert_eq!(v.len(), 1);
            assert!(v[0].resources.is_empty(), "{args:?}");
        }
    }

    /// Every action name this file can return is in `manifest()` (G8.4).
    #[test]
    fn actions_are_in_the_manifest() {
        for args in [
            &[][..],
            &["-s"][..],
            &["-r", "a", "b"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            for act in acts(args) {
                assert!(MANIFEST.iter().any(|d| d.name == act.name), "{}", act.name);
            }
        }
    }
}
