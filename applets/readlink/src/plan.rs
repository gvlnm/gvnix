use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O — the file
/// system is only touched in `run()`, which is also why no flag can change the mask here.
///
/// `readlink` is a source: one row per FILE operand; no argument maps to a plan operation
/// (spec card §4.2: `opaque`); nothing is pushed down (§4.3). The output kind is bytes, as in
/// `realpath`/`basename`/`dirname`: what `run()` produces is a path (or a link's stored
/// target) and its terminator, and the core decides how to frame it.
pub fn describe(
    _: &crate::args::ReadlinkArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema()?,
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

    /// Spec card §4.1: `line` is the only field present for every argument vector. No flag
    /// activates anything else — `-z` changes the terminator, `-n` removes it, `-f`/`-e`/`-m`
    /// change the text of the row, `-q`/`-v` the messages.
    #[test]
    fn only_line_is_present_whatever_the_arguments_are() {
        for a in [
            &["x"][..],
            &["x", "y"][..],
            &["-f", "x"][..],
            &["-e", "x"][..],
            &["-m", "x"][..],
            &["-n", "x"][..],
            &["-q", "-v", "x"][..],
            &["-z", "x", "y", "z"][..],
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
        for a in [
            &["x"][..],
            &["x", "y"][..],
            &["-z", "x"][..],
            &["-f", "-n", "x"][..],
            &["-m", "a/b", "c"][..],
        ] {
            assert_eq!(d(a).lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(d(a).supports, Supports::default(), "{a:?}");
            assert_eq!(d(a).output, OutputKind::Bytes, "{a:?}");
        }
    }

    /// A source stage ignores any announced input schema: `readlink` has no input port, so an
    /// edge into it carries nothing it would read.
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
}
