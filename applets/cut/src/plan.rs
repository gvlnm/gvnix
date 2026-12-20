use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// Text input: the text schema with both fields present, and `opaque` — a byte or field
/// list is not expressible as plan operations (§4.2).
///
/// Structured input with `-f names`: that list *is* the projection (§4.1, §4.3), so the
/// output is the upstream schema restricted to the named fields and the lowering says so —
/// `PlanFragment::project_fields(&names)` (§4.2's `project`, named as it is in the contract
/// since api-0.21), which is what makes the core put rows on this stage's edge (api-0.24,
/// C3.2: an `Either` consumer gets rows when, told `input_rows`, its lowering reads fields)
/// and push the same projection upstream.
///
/// "Structured input" is decided by `PlanCtx::input_rows` (api-0.18): an upstream may name
/// a schema and still hand this stage rendered text, and then the list was never a
/// projection — `gvnix run 'seq 3 | cut -f value'` answers what `cut -f value` answers on any
/// input, the reference's message included. A name the upstream does not have is a plan-time
/// error (§7.5). `--complement` is honoured, over the upstream's own field set
/// (`FieldNames::select`); the options that describe a *delimited text* request (`-d`, `-s`,
/// `-z`, `--output-delimiter`) are refused further down — `parse` records them on the list
/// and `run::not_for_names` says why the refusal cannot be made here.
pub fn describe(
    a: &crate::args::CutArgs,
    input: &[Arc<Schema>],
    _: &Requirements,
    ctx: &PlanCtx,
) -> Result<Described, PlanError> {
    if let Some(names) = &a.names {
        let upstream = match input.first() {
            // the edge carries rows: the list names fields of the upstream schema
            Some(s) if ctx.input_rows => s.clone(),
            // bytes, or no schema at all: the list was never a projection
            _ => return Err(PlanError::new(names.message.clone())),
        };
        // The same selection `run::cut_projection` performs, in one place: the names as
        // asked for, or with `--complement` the upstream's fields that are not named.
        let chosen = names.select(&upstream).map_err(|n| {
            PlanError::new(format!(
                "unknown field {} in the input schema",
                quote_arg(&n)
            ))
        })?;
        // The output schema is the upstream's fields *in the order they were asked for*
        // (§4.1: the named fields only; the projection's column order is the request's, as
        // it is for the core's own `--select`/`SELECT`, which builds its `Project` fields in
        // list order — `crates/gvnix-plan/src/query.rs:428-473`). `with_present` cannot say that: it
        // keeps the upstream's field order, and the default row rendering follows the field
        // order of the schema it is given.
        let fields = chosen
            .iter()
            .map(|(_, id)| upstream.fields[*id as usize].clone())
            .collect();
        let schema = Schema::new(upstream.id.clone(), fields);
        let asked: Vec<String> = chosen.iter().map(|(f, _)| f.clone()).collect();
        return Ok(Described {
            schema: Arc::new(schema),
            lowering: PlanFragment::project_fields(&asked),
            supports: Supports {
                projection_pushdown: true,
                ..Supports::default()
            },
            output: OutputKind::Rows,
        });
    }
    Ok(Described {
        schema: crate::schema::schema(),
        ..Described::text_transform()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // `define_schema!` is not used here (the output is `gvnix.text@1`, spec card §4), so the
    // test schema is built from the same types the macro expands to.
    use gvnix_applet_api::__private::{FieldDef, SchemaId};

    fn d(args: &[&str], input: &[Arc<Schema>]) -> Described {
        describe(
            &a(args),
            input,
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    /// The same over an input edge that carries rows (api-0.18's `PlanCtx::input_rows`).
    fn d_rows(args: &[&str], input: &[Arc<Schema>]) -> Described {
        describe(
            &a(args),
            input,
            &Requirements::default(),
            &PlanCtx {
                input_rows: true,
                ..Default::default()
            },
        )
        .expect("describe")
    }

    fn e(args: &[&str], input: &[Arc<Schema>]) -> String {
        describe(
            &a(args),
            input,
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .err()
        .map(|e| e.message)
        .expect("a plan error")
    }

    fn e_rows(args: &[&str], input: &[Arc<Schema>]) -> String {
        describe(
            &a(args),
            input,
            &Requirements::default(),
            &PlanCtx {
                input_rows: true,
                ..Default::default()
            },
        )
        .err()
        .map(|e| e.message)
        .expect("a plan error")
    }

    fn a(args: &[&str]) -> crate::args::CutArgs {
        let argv: Vec<OsString> = args.iter().map(OsString::from).collect();
        let m = crate::args::command()
            .try_get_matches_from(
                std::iter::once(OsString::from("cut")).chain(argv.iter().cloned()),
            )
            .expect("args");
        let ctx = ParseCtx {
            prog: "cut".into(),
            args: argv,
            ..Default::default()
        };
        crate::args::parse(&m, &ctx).expect("parse")
    }

    /// A stand-in for a structured upstream (`coreutils.ls`-like), for the projection.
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
    fn text_input_keeps_the_text_schema() {
        for args in [
            vec!["-b1"],
            vec!["-c1-2"],
            vec!["-f1"],
            vec!["-f1", "-d", ",", "-s", "--complement", "-z"],
            vec!["-f1", "--output-delimiter=:"],
        ] {
            let s = d(&args, &[Schema::text()]);
            assert_eq!(s.schema.id.applet, "gvnix.text", "{args:?}");
            assert_eq!(s.schema.present_names(), vec!["line", "lineno"]);
            assert_eq!(s.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(s.supports, Supports::default());
        }
        // and with no announced upstream at all (a plain stdin)
        assert_eq!(
            d(&["-f1"], &[]).schema.present_names(),
            vec!["line", "lineno"]
        );
    }

    #[test]
    fn help_and_version_describe_as_text() {
        assert_eq!(
            d(&["--help"], &[]).schema.present_names(),
            vec!["line", "lineno"]
        );
    }

    #[test]
    fn field_names_project_onto_the_upstream_fields() {
        let s = d_rows(&["-f", "name,size"], &[upstream()]);
        assert_eq!(s.schema.present_names(), vec!["name", "size"]);
        assert_eq!(s.schema.id.applet, "test.structured");
        assert!(s.supports.projection_pushdown, "spec card §4.3");
        assert_eq!(s.output, OutputKind::Rows);
        // §4.2: the list *is* the lowering. This is what makes the runner put rows on the
        // edge (api-0.24: an Either consumer whose lowering reads fields gets rows) and what
        // pushes the projection into the producer.
        assert_eq!(s.lowering, PlanFragment::project_fields(&["name", "size"]));
        // and the fields keep the upstream's types and costs — a projection restricts, it
        // does not re-describe
        let size = &s.schema.fields[s.schema.field_id("size").expect("field") as usize];
        assert_eq!((size.ty, size.cost), (LogicalType::U64, FieldCost::Stat));
    }

    #[test]
    fn the_columns_are_in_the_order_they_were_asked_for() {
        // §4.1, and the same rule the core's own `--select line,n` follows
        // (`crates/gvnix-plan/src/query.rs`): the projected fields come in list order, not
        // the upstream's. The default row rendering follows the schema's field order, so the
        // order is part of the schema, not something a formatter would add back.
        let s = d_rows(&["-f", "mode,name"], &[upstream()]);
        assert_eq!(s.schema.present_names(), vec!["mode", "name"]);
        assert_eq!(s.lowering, PlanFragment::project_fields(&["mode", "name"]));
    }

    #[test]
    fn a_repeated_name_selects_that_field_once() {
        // a row has one column per field: unlike GNU's `-f 1,1`, which prints the field
        // twice (NOTES.md)
        let s = d_rows(&["-f", "name,name"], &[upstream()]);
        assert_eq!(s.schema.present_names(), vec!["name"]);
        assert_eq!(s.lowering, PlanFragment::project_fields(&["name"]));
    }

    /// `--complement` is the set operation `-f` performs, and a row edge has a fixed field
    /// set to complement over — so it is honoured, in the upstream's own field order.
    #[test]
    fn complement_selects_the_fields_that_are_not_named() {
        let s = d_rows(&["-f", "name", "--complement"], &[upstream()]);
        assert_eq!(s.schema.present_names(), vec!["size", "mode"]);
        assert_eq!(s.lowering, PlanFragment::project_fields(&["size", "mode"]));
        // complementing every field leaves no column: a blank line per row, which is what
        // `cut -f1,2 --complement` does over a two-field text line
        let s = d_rows(&["-f", "name,size,mode", "--complement"], &[upstream()]);
        assert_eq!(s.schema.present_names(), Vec::<&str>::new());
    }

    #[test]
    fn a_text_input_answers_with_gnus_message() {
        // the list is refused where GNU refuses it, message and usage hint included
        assert_eq!(
            e(&["-f", "name"], &[Schema::text()]),
            "invalid field value \u{2018}name\u{2019}\nTry 'cut --help' for more information."
        );
        assert_eq!(
            e(&["-f", "name"], &[]),
            "invalid field value \u{2018}name\u{2019}\nTry 'cut --help' for more information."
        );
    }

    #[test]
    fn an_announced_schema_that_arrives_as_text_is_still_text() {
        // api-0.18: `input_rows` is what decides, not the presence of a schema. This is
        // `gvnix run 'seq 3 | cut -f value'`: seq's schema is named, its rows reach this
        // stage as text, and the reference's answer is `invalid field value`.
        for args in [["-f", "name"], ["-f", "name,size"], ["-f", "nope"]] {
            assert_eq!(
                e(&args, &[upstream()]),
                format!(
                    "invalid field value \u{2018}{}\u{2019}\nTry 'cut --help' for more information.",
                    args[1]
                )
            );
        }
        // and the text schema over a row edge projects like any other schema
        let s = d_rows(&["-f", "line"], &[Schema::text()]);
        assert_eq!(s.schema.present_names(), vec!["line"]);
    }

    #[test]
    fn an_unknown_field_name_is_a_plan_error() {
        // spec card §7.5
        assert_eq!(
            e_rows(&["-f", "nope"], &[upstream()]),
            "unknown field \u{2018}nope\u{2019} in the input schema"
        );
        assert_eq!(
            e_rows(&["-f", "name,nope"], &[upstream()]),
            "unknown field \u{2018}nope\u{2019} in the input schema"
        );
        // with no row edge it is the reference's message instead, as above
        assert_eq!(
            e(&["-f", "nope"], &[upstream()]),
            "invalid field value \u{2018}nope\u{2019}\nTry 'cut --help' for more information."
        );
    }

    #[test]
    fn a_row_edge_with_no_announced_schema_is_refused() {
        // nothing to name fields of; the reference's message is the honest answer
        assert_eq!(
            e_rows(&["-f", "name"], &[]),
            "invalid field value \u{2018}name\u{2019}\nTry 'cut --help' for more information."
        );
    }
}
