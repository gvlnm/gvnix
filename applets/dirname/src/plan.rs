use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
/// `dirname` is a source: it writes one row per NAME operand, no argument maps to a plan
/// operation (spec card §4.2 says `opaque`), and nothing is pushed down (§4.3). The output
/// kind is bytes, as in `cat`/`echo`/`basename`: what `run()` produces is the row text plus
/// its terminator, and the core decides how to frame it (`--emit jsonl` is M3).
pub fn describe(
    _: &crate::args::DirnameArgs,
    _: &[Arc<Schema>],
    r: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    // Spec card §4.1: `line` is present for every argument vector. `lineno` joins the
    // mask only when the caller reads it (04 §2.2's `req.fields`): an `--emit 'fmt:…'
    // template that names `{lineno}` or a routing condition on it. The rows then reach
    // the query stage as full `gvnix.text@1` rows and the core numbers them; the
    // applet's own rendering never carries `lineno` (`--emit jsonl` asks for
    // `Need::All`, whose requirement is `None`, so the mask stays `line` alone).
    let mut present = vec!["line"];
    if let Some(fields) = &r.fields
        && fields.iter().any(|f| f == "lineno")
    {
        present.push("lineno");
    }
    Ok(Described {
        schema: crate::schema::schema_with(&present)?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str]) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    /// Spec card §4.1: `line` is the only field present, for every argument vector; no flag
    /// activates anything else (`-z` changes only the terminator).
    #[test]
    fn only_line_is_present_whatever_the_arguments_are() {
        for a in [
            &["x"][..],
            &["x", "y"][..],
            &["-z", "x"][..],
            &["--zero", "//", "a//b//"][..],
            &["--", "-z"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let s = d(a).schema;
            assert_eq!(s.id.applet, "gvnix.text", "{a:?}");
            assert_eq!(s.present_names(), vec!["line"], "{a:?}");
        }
    }

    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in &[
            &["x"][..],
            &["x", "y"][..],
            &["-z", "x"][..],
            &["--zero", "x", "y"][..],
        ] {
            assert_eq!(d(a).lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(d(a).supports, Supports::default(), "{a:?}");
            assert_eq!(d(a).output, OutputKind::Bytes, "{a:?}");
        }
    }

    /// A source stage ignores any announced input schema: the output does not depend on it.
    #[test]
    fn ignores_any_announced_input_schema() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["x"]),
            &crate::args::ctx_for(&["x"]),
        )
        .expect("parse");
        for input in [
            vec![],
            vec![Schema::text()],
            vec![Schema::err()],
            vec![Schema::text(), Schema::err()],
        ] {
            let with_input = describe(
                &a,
                &input,
                &Requirements {
                    fields: Some(vec!["line".into()]),
                    ..Default::default()
                },
                &PlanCtx::default(),
            )
            .expect("describe");
            assert_eq!(with_input.schema.present_names(), vec!["line"]);
            assert_eq!(with_input.lowering, PlanFragment::Opaque);
        }
    }

    /// Job 367: a caller that reads `lineno` (an `--emit 'fmt:{lineno}'` template or a
    /// route condition) gets it in the mask; without such a demand it is never present.
    #[test]
    fn lineno_is_present_only_when_the_caller_reads_it() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["/a", "b/c"]),
            &crate::args::ctx_for(&["/a", "b/c"]),
        )
        .expect("parse");
        let d = describe(
            &a,
            &[Schema::text()],
            &Requirements {
                fields: Some(vec!["line".into(), "lineno".into()]),
                ..Default::default()
            },
            &PlanCtx::default(),
        )
        .expect("describe");
        assert_eq!(d.schema.present_names(), vec!["line", "lineno"]);
        // the default requirement (what `--emit jsonl` asks) keeps §4.1's mask
        let d0 = describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe");
        assert_eq!(d0.schema.present_names(), vec!["line"]);
    }
}
