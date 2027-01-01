use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `tty` is a source (§input `None`): one row whose `line` is the terminal's name (or
/// `not a tty`). The mask is §4.1 exactly — `line` always, `lineno` never: the name is
/// not the line of any input. Nothing is pushed down (§4.3): the one field is the name,
/// and `run()` has it or the failure, never a piece of an input. The lowering is `opaque`
/// (§4.2): there is no plan operation a source of one computed row lowers to.
pub fn describe(
    _: &crate::args::TtyArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::printed()?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d() -> Described {
        describe(
            &crate::args::TtyArgs {
                silent: false,
                stdin_tty: false,
                operands: Vec::new(),
            },
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    /// Spec card §4.1: the one row presents `line`, and only `line`.
    #[test]
    fn the_row_presents_line() {
        let x = d();
        assert_eq!(x.schema.id.to_string(), "gvnix.text@1");
        assert_eq!(x.schema.present_names(), ["line"]);
        assert_eq!(x.output, OutputKind::Rows);
    }

    /// The whole schema is published even when the mask is one field wide (04 §3).
    #[test]
    fn the_text_schema_keeps_both_fields() {
        let names: Vec<String> = d()
            .schema
            .fields
            .iter()
            .map(|f| f.path.to_string())
            .collect();
        assert_eq!(names, ["line", "lineno"]);
    }

    /// Spec card §4.2, §4.3: opaque lowering, and nothing is pushed down — a query that
    /// names a field cannot widen the mask (§4.3 "None"), so `req.fields` is not read.
    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        let x = d();
        assert_eq!(x.lowering, PlanFragment::Opaque);
        assert_eq!(x.supports, Supports::default());
        let a = crate::args::TtyArgs {
            silent: false,
            stdin_tty: false,
            operands: Vec::new(),
        };
        for fields in [
            None,
            Some(vec!["line".to_string()]),
            Some(vec!["lineno".to_string()]),
            Some(vec!["nope".to_string()]),
        ] {
            let req = Requirements {
                fields,
                filters: Vec::new(),
                ..Default::default()
            };
            let x = describe(&a, &[], &req, &PlanCtx::default()).expect("describe");
            assert_eq!(x.schema.present_names(), ["line"]);
            assert_eq!(x.output, OutputKind::Rows);
        }
    }
}
