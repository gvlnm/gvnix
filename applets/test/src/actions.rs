use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): `always` when the expression
/// reads a file (a file test, or `-nt`/`-ot`/`-ef`), and nothing at all for the
/// string and integer tests.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "test.read",
    class: ActionClass::Read,
    doc: "always",
}];

// upstream: src/uu/test/src/main.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69: upstream
// declares no actions (fresh code, approach 4, card §5): the resource is each file
// operand of a file test, in GNU's evaluation order; `Path` rather than `paths()` so a
// literal `-` operand is still a resource (GNU stats the file named `-`).
pub fn actions(a: &crate::args::TestArgs, _: &PlanCtx) -> Vec<Action> {
    // A syntax error never reaches the plan's resources: `run()` prints GNU's message
    // and exits 2 (card §7), so there is nothing to authorize.
    let Ok(e) = &a.parsed else {
        return vec![];
    };
    let mut idx = Vec::new();
    e.file_paths(&mut idx);
    if idx.is_empty() {
        return vec![];
    }
    let mut act = Action::new("test.read");
    for i in idx {
        act = act.resource(Resource::Path(PathBuf::from(&a.operands[i])));
    }
    vec![act]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args;

    fn acts(args: &[&str]) -> Vec<Action> {
        let ctx = args::ctx_for(args);
        let a = args::parse(
            &args::command()
                .try_get_matches_from(["test"])
                .expect("clap"),
            &ctx,
        )
        .expect("parse");
        actions(&a, &PlanCtx::default())
    }

    #[test]
    fn the_string_and_integer_tests_declare_nothing() {
        assert!(acts(&[]).is_empty(), "no expression: no resources");
        assert!(acts(&["a", "=", "b"]).is_empty(), "a string test");
        assert!(acts(&["1", "-eq", "1"]).is_empty(), "an integer test");
        assert!(acts(&["-n", "x"]).is_empty(), "a length test");
        assert!(
            acts(&["-t", "1"]).is_empty(),
            "-t is a descriptor, not a path"
        );
    }

    #[test]
    fn the_file_tests_declare_their_operand() {
        let a = acts(&["-f", "some file"]);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].name, "test.read");
        // The class is filled from the manifest by the dispatcher when left `None`.
        assert!(a[0].class.is_none() || a[0].class == Some(ActionClass::Read));
        let paths: Vec<_> = a[0]
            .resources
            .iter()
            .map(|r| match r {
                Resource::Path(p) => p.display().to_string(),
                _ => panic!("not a path: {r:?}"),
            })
            .collect();
        assert_eq!(paths, ["some file"]);
    }

    #[test]
    fn the_file_comparisons_declare_both_sides() {
        let a = acts(&["a", "-nt", "b"]);
        assert_eq!(a[0].resources.len(), 2, "-nt stats both files");
        // A `-l` operand is a length, not a path.
        assert!(acts(&["-l", "x", "-eq", "1"]).is_empty());
        // Both operands of a compound expression appear.
        let a = acts(&["-f", "x", "-a", "-d", "y"]);
        assert_eq!(a[0].resources.len(), 2);
    }

    #[test]
    fn a_syntax_error_declares_nothing() {
        assert!(acts(&["1", "-eq", "x"]).is_empty());
        assert!(acts(&["a", "b", "c"]).is_empty());
    }
}
