use gvnix_applet_api::prelude::*;

// Spec card §4: the output schema is present only under `-v`, in pushdown mode, and no
// pushdown widens the mask (§4.3 says None), so the plan is `with_present(verbose)` with
// `lowering: opaque`: the schema is not a table, and nothing here reads a column back.
// The Rows kind is what `-v` (or `--debug`, which implies it) produces; without it the
// stage writes no rows at all and `Bytes` is the kind that means "no rows to render".

pub fn describe(
    a: &crate::args::InstallArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::with_present(a.verbose)?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: if a.verbose {
            OutputKind::Rows
        } else {
            OutputKind::Bytes
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str]) -> Described {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        describe(
            &a,
            &[],
            &Requirements {
                fields: None,
                filters: Vec::new(),
                ..Default::default()
            },
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    fn present(args: &[&str]) -> Vec<String> {
        d(args)
            .schema
            .present_names()
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    /// Spec card §4.1: `-v` activates the fields, nothing else.
    #[test]
    fn v_activates_fields() {
        assert_eq!(present(&["a", "b"]), Vec::<String>::new());
        assert_eq!(present(&["-v", "a", "b"]), ["source", "dest", "action"]);
        // `--debug` implies `-v`, so it activates them too.
        assert_eq!(
            present(&["--debug", "a", "b"]),
            ["source", "dest", "action"]
        );
    }

    /// Spec card §4.3: no pushdown — the lowering is opaque for every invocation.
    #[test]
    fn the_plan_does_not_push_down() {
        assert_eq!(d(&["a", "b"]).lowering, PlanFragment::opaque());
        assert_eq!(d(&["-v", "a", "b"]).lowering, PlanFragment::opaque());
    }

    /// Spec card §4: the Rows kind only under `-v`.
    #[test]
    fn output_kind() {
        assert_eq!(d(&["a", "b"]).output, OutputKind::Bytes);
        assert_eq!(d(&["-v", "a", "b"]).output, OutputKind::Rows);
    }

    /// Every invocation describes: `-d`, `-t`, `-D`, with and without flags.
    #[test]
    fn every_invocation_describes() {
        for args in [
            &["a", "b"][..],
            &["-d", "a/b"][..],
            &["-D", "a/b/c", "d"][..],
            &["-t", "dir", "a", "b"][..],
            &["-v", "-m", "755", "-o", "root", "-g", "root", "a", "b"][..],
            &["-C", "-b", "a", "b"][..],
        ] {
            assert!(d(args).schema.fields.len() >= 3, "{args:?}");
        }
    }
}
