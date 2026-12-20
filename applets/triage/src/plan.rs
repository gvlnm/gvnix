use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The upstream schema, unchanged (card §4): `describe` returns `input[0]` — the schema
/// `describe` receives — as its own, with every field present (card §4.1: the pass-through
/// of the input schema). A byte stream arrives as `gvnix.text@1` rows (`line`, `lineno`), so
/// with no row-carrying edge announced the text schema is the answer. Which of the two it
/// is, is `PlanCtx::input_rows` (api-0.18, as in `cut`): an upstream may name a schema and
/// still hand this stage rendered text, and then the rows on the edge are text rows.
///
/// Lowering: `PlanFragment::None` — `triage` adds no plan operation of its own. The routing
/// is the core's: the `Route` plan node (02 §6: "Internally, routing is the `Route` plan
/// node with a `PredicateMatcher`. The standalone `triage` applet uses the same node.") is
/// wrapped around this stage by the runner from the reserved `--out_*`/`--err_*`/`--port`
/// options (04 §8), so there is nothing here to lower.
///
/// Pushdown (card §4.3): pass-through; the triage condition fields are pushed upstream —
/// which the core does for every stage (02 §6: the fields `--out_*` conditions read are
/// added to `present` and computed even when the text does not show them). Nothing to
/// declare: `triage` neither projects nor filters.
pub fn describe(
    _: &crate::args::TriageArgs,
    input: &[Arc<Schema>],
    _: &Requirements,
    ctx: &PlanCtx,
) -> Result<Described, PlanError> {
    let schema = match input.first() {
        // the edge carries rows: pass the upstream's schema through
        Some(s) if ctx.input_rows => s.clone(),
        // bytes, or no schema at all: the rows on this edge are `gvnix.text@1`
        _ => crate::schema::schema(),
    };
    Ok(Described {
        schema,
        lowering: PlanFragment::none(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // `define_schema!` is not used here (the output is the input's own schema), so the
    // test schema is built from the same types the macro expands to.
    use gvnix_applet_api::__private::{FieldDef, SchemaId};

    fn d(input: &[Arc<Schema>], ctx: &PlanCtx) -> Described {
        let m = crate::args::command().get_matches_from(["triage"]);
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        describe(&a, input, &Requirements::default(), ctx).expect("describe")
    }

    fn rows_ctx() -> PlanCtx {
        PlanCtx {
            input_rows: true,
            ..Default::default()
        }
    }

    /// A stand-in for a structured upstream (`coreutils.ls`-like).
    fn upstream() -> Arc<Schema> {
        Arc::new(Schema::new(
            SchemaId::new("test.structured", "1"),
            vec![
                FieldDef::new("name", LogicalType::Path, FieldCost::Free, "name"),
                FieldDef::new("size", LogicalType::U64, FieldCost::Stat, "size"),
                FieldDef::new("mode", LogicalType::Mode, FieldCost::Stat, "mode"),
            ],
        ))
    }

    #[test]
    fn a_byte_stream_describes_as_text() {
        for input in [vec![], vec![Schema::text()]] {
            let s = d(&input, &PlanCtx::default());
            assert_eq!(s.schema.id.applet, "gvnix.text");
            assert_eq!(s.schema.present_names(), vec!["line", "lineno"]);
            assert_eq!(s.lowering, PlanFragment::none());
            assert_eq!(s.supports, Supports::default());
            assert_eq!(s.output, OutputKind::Rows);
        }
        // and with a schema announced but no row edge (api-0.18): still text
        let s = d(&[upstream()], &PlanCtx::default());
        assert_eq!(s.schema.id.applet, "gvnix.text");
    }

    #[test]
    fn a_row_edge_passes_the_upstream_schema_through() {
        let s = d(&[upstream()], &rows_ctx());
        // card §4: the upstream schema, unchanged — every field, its order, types and costs
        assert_eq!(s.schema.id.applet, "test.structured");
        assert_eq!(s.schema.present_names(), vec!["name", "size", "mode"]);
        let size = &s.schema.fields[s.schema.field_id("size").expect("field") as usize];
        assert_eq!((size.ty, size.cost), (LogicalType::U64, FieldCost::Stat));
        // card §4.2: no plan operation of the applet's own; the core's `Route` node is
        // wrapped around this stage from the reserved options
        assert_eq!(s.lowering, PlanFragment::none());
        assert_eq!(s.output, OutputKind::Rows);
    }
}
