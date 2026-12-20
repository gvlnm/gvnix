//! Actions (spec card §5): one, `df.read`, whose resources are the FILE operands.

use gvnix_applet_api::prelude::*;

/// The single row of the spec card's Actions table (§5): `always`, class `Read`.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "df.read",
    class: ActionClass::Read,
    doc: "read the mount table and each file system's usage, for every FILE operand or for \
          all mounted file systems",
}];

/// `Path(each operand) or None` (spec card §5).
///
/// `Action::files`, not `paths`: for `df` a `-` operand is a file named `-`, not the stage
/// input (GNU stats it, `df.c:1776-1787`), so it is a resource too.
pub fn actions(a: &crate::args::DfArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("df.read").files(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(argv: &[&str]) -> Vec<Action> {
        crate::actions::actions(
            &crate::args::parsed(argv, &[]).expect("parses"),
            &PlanCtx::default(),
        )
    }

    #[test]
    fn one_action_whatever_the_arguments() {
        // spec card §5, the one row of the table: no flag adds, removes or changes an
        // action — `--total`, `-a`, `-t` and `--output` change the rows, not the actions.
        for argv in [
            vec![],
            vec!["-a"],
            vec!["--total"],
            vec!["-t", "ext4", "-x", "nfs"],
            vec!["-i", "-T", "-h"],
        ] {
            let a = acts(&argv);
            assert_eq!(a.len(), 1, "{argv:?}");
            assert_eq!(a[0].name, "df.read", "{argv:?}");
            // The class is the manifest's: the core reads it from `MANIFEST` when the
            // applet registers (`Action::class` is filled in at that point, not here).
            let d = MANIFEST
                .iter()
                .find(|d| d.name == a[0].name)
                .expect("row 1");
            assert_eq!(d.class, ActionClass::Read);
            assert_eq!(d.name, "df.read");
            assert_eq!(a[0].resources, vec![], "{argv:?}");
            assert!(MANIFEST.iter().any(|d| d.name == a[0].name));
        }
    }

    #[test]
    fn every_operand_is_a_resource_including_dash() {
        let a = acts(&["-t", "ext4", "f1", "-", "g 2", ""]);
        assert_eq!(a[0].name, "df.read");
        assert_eq!(
            a[0].resources,
            vec![
                Resource::Path("f1".into()),
                // `-` is a file named `-` for df: GNU stats it (df.c:1776-1787), so it is
                // a resource and not the stage input.
                Resource::Path("-".into()),
                Resource::Path("g 2".into()),
                Resource::Path("".into()),
            ]
        );
    }

    #[test]
    fn an_operand_after_the_end_of_options_marker_is_a_resource_too() {
        let a = acts(&["--", "-a"]);
        assert_eq!(a[0].resources, vec![Resource::Path("-a".into())]);
    }
}
