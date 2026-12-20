use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "rev.read",
    class: ActionClass::Read,
    doc: "always",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them: one
/// `rev.read` (class Read) with a `Path` resource per operand.
///
/// `Action::files`, not `Action::paths`: util-linux `rev` opens every operand with `fopen`,
/// so `-` is a file like any other and its resource must be listed (api-0.13, from this
/// applet's CONTRACT_REQUEST 1; it matches what `run` opens with `StageIo::open_files`).
pub fn actions(a: &crate::args::RevArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("rev.read").files(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(argv: &[&str]) -> Vec<Action> {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("rev").chain(argv.iter().copied()))
            .expect("args");
        let ctx = ParseCtx {
            prog: "rev".into(),
            args: argv.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        let a = crate::args::parse(&m, &ctx).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    fn paths(a: &Action) -> Vec<String> {
        a.resources
            .iter()
            .map(|r| match r {
                Resource::Path(p) => p.to_string_lossy().into_owned(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn always_one_read_action() {
        // Spec card §5: the mapping does not depend on the flags.
        for argv in [
            vec![],
            vec!["-0"],
            vec!["--zero", "-0"],
            vec!["a"],
            vec!["-0", "a", "b"],
        ] {
            let v = acts(&argv);
            assert_eq!(v.len(), 1, "{argv:?}");
            assert_eq!(v[0].name, "rev.read");
            assert_eq!(v[0].attrs, []);
        }
    }

    #[test]
    fn one_path_resource_per_operand_in_order() {
        assert_eq!(paths(&acts(&["a.txt", "b.txt"])[0]), ["a.txt", "b.txt"]);
        // `-` is an ordinary operand for this tool, so it is a resource too (see above).
        assert_eq!(
            paths(&acts(&["-0", "a.txt", "-", "b c"])[0]),
            ["a.txt", "-", "b c"]
        );
        // No operands: the stage input needs no resource.
        assert_eq!(paths(&acts(&[])[0]), Vec::<String>::new());
    }

    #[test]
    fn every_listed_action_is_in_the_manifest() {
        for a in acts(&["x"]) {
            assert!(
                MANIFEST.iter().any(|d| d.name == a.name),
                "{} is not in the manifest",
                a.name
            );
        }
    }
}
