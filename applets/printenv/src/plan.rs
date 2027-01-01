use crate::args::PrintenvArgs;
use gvnix_applet_api::prelude::*;

/// What this invocation emits, for the core to plan around (04 §2.2, spec card §5).
///
/// `printenv` is a source: it reads no input, and no argument of it maps to a plan operation
/// — the lowering is `PlanFragment::opaque()`. The mask is spec card
/// §4.1's constant one: **no** argument activates a field, every row carries both `name` and
/// `value`, whether the names were given or not. So `req` asks for nothing here: the stage
/// computes both fields of every row it emits, and a query may read either.
///
/// `a` decides *which* rows, in which order, and the text formatter needs it too (an entry
/// prints as `NAME=value` or as the bare value, spec card §1).
///
/// The `input` schemas are ignored, as every source here ignores them (`uname`, `seq`,
/// `date`): the core announces `Schema::text()` to the first stage of a pipeline whether or
/// not the applet reads it (`crates/gvnix-runner/src/exec.rs`, `upstream` starts at
/// `Schema::text()`), so a `printenv` stage sees one it never consumes. Refusing it would
/// fail `gvnix printenv` itself.
pub fn describe(
    a: &PrintenvArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let _ = req;
    // `--help`/`--version`: GNU prints its own text and exits (measured: `printenv -0
    // --version` is the version text, not a NUL-separated environment). No row, and the bytes
    // are the applet's, so they go out as text like `cat`'s do (04 §9).
    if a.display.is_some() {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described::rows(crate::schema::schema())
        .lowering(PlanFragment::opaque())
        // Spec card §4.3: the projection is the core's — the two fields of a row are the entry
        // the stage already holds, so nothing is *computed* that a request did not ask for, and
        // `run()` sets exactly the fields of the settled mask. Spec card §5: no filter
        // pushdown, because which entries the environment holds is known only when the stage
        // runs: no predicate can be answered earlier than in `run()`.
        .supports(Supports {
            projection_pushdown: true,
            filter_pushdown: FilterSupport::None,
        })
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::PRINTENV;

    fn d(argv: &[&str]) -> Described {
        describe(
            &crate::args::parse_of(argv),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    /// G3 item 5: the schema and the mask, in every invocation form (spec card §5).
    #[test]
    fn the_described_schema_is_printenv_one_whether_names_are_given_or_not() {
        for argv in [
            &[][..],
            &["-0"][..],
            &["HOME"][..],
            &["HOME", "PATH"][..],
            &["-0", "HOME", "HOME"][..],
            &["NOPE"][..],
            &["a=b"][..],
            &[""][..],
            &["-"][..],
        ] {
            let described = d(argv);
            assert_eq!(described.output, OutputKind::Rows, "{argv:?}");
            assert_eq!(
                described.schema.id.to_string(),
                "coreutils.printenv@1",
                "{argv:?}"
            );
            assert_eq!(described.schema.fields.len(), 2, "{argv:?}");
            assert_eq!(
                described.schema.present_names(),
                vec!["name", "value"],
                "{argv:?}: the mask of spec card §4.1 is constant"
            );
            for f in &described.schema.fields {
                assert_eq!(f.ty, LogicalType::StrOrBytes, "{argv:?}: {}", f.path);
                assert_eq!(f.cost, FieldCost::Free, "{argv:?}: {}", f.path);
            }
        }
    }

    /// Spec card §4.3: the projection is the core's, no predicate is answered early.
    #[test]
    fn the_stage_projects_but_does_not_filter() {
        for argv in [&[][..], &["HOME"][..], &["-0"][..]] {
            let described = d(argv);
            assert!(described.supports.projection_pushdown, "{argv:?}");
            assert_eq!(
                described.supports.filter_pushdown,
                FilterSupport::None,
                "{argv:?}"
            );
        }
    }

    /// Spec card §4.1: nothing activates a field. The mask of a run with names, with an unset
    /// name, with an operand that is no name, is the mask of a run without operands.
    #[test]
    fn no_argument_activates_a_field() {
        let described = d(&[]);
        let base = described.schema.present_names();
        assert_eq!(base, vec!["name", "value"]);
        for argv in [
            &["HOME"][..],
            &["-0"][..],
            &["NOPE"][..],
            &["HOME", "HOME"][..],
            &["a=b"][..],
            &["-"][..],
            &[""][..],
            &["--null"][..],
        ] {
            assert_eq!(d(argv).schema.present_names(), base, "{argv:?}");
        }
    }

    /// Spec card §4.1 with a query's request: the mask is already the whole field list, so a
    /// request can only ask for fields that are present anyway (04 §2.2). Nothing here shrinks
    /// it — `printenv` computes both fields of every row from the one entry it selected.
    #[test]
    fn a_field_request_does_not_change_the_mask() {
        for argv in [&[][..], &["HOME"][..]] {
            let req = Requirements {
                fields: Some(vec!["value".into()]),
                filters: Vec::new(),
                ..Default::default()
            };
            let described = describe(&crate::args::parse_of(argv), &[], &req, &PlanCtx::default())
                .expect("describe");
            assert_eq!(
                described.schema.present_names(),
                vec!["name", "value"],
                "{argv:?}"
            );
            assert!(described.supports.projection_pushdown, "{argv:?}");
            assert_eq!(
                described.supports.filter_pushdown,
                FilterSupport::None,
                "{argv:?}"
            );
        }
    }

    /// §5: the plan lowers to nothing. Which entries the environment holds is a run-time fact.
    #[test]
    fn the_plan_lowers_to_nothing() {
        for argv in [&[][..], &["HOME"][..], &["-0", "A", "B"][..], &["NOPE"][..]] {
            assert_eq!(
                d(argv).lowering,
                PlanFragment::opaque(),
                "{argv:?} is nothing to hand down"
            );
        }
    }

    /// The two rows of the card's Plan notes: one run for two names, one run for none. The
    /// plan's shape does not depend on the number of operands, and there is nothing per-name.
    #[test]
    fn one_run_whatever_the_number_of_names() {
        for argv in [
            &[][..],
            &["HOME"][..],
            &["HOME", "PATH"][..],
            &["A", "B", "C"][..],
        ] {
            let described = d(argv);
            assert_eq!(described.lowering, PlanFragment::opaque(), "{argv:?}");
            assert_eq!(described.schema.fields.len(), 2, "{argv:?}");
            assert_eq!(described.output, OutputKind::Rows, "{argv:?}");
        }
    }

    /// `--help`/`--version`: bytes out, no schema of ours — GNU prints and exits (measured).
    #[test]
    fn help_and_version_are_bytes_not_rows() {
        for argv in [&["--help"][..], &["--version"][..], &["-0", "--help"][..]] {
            let described = d(argv);
            assert_eq!(described.output, OutputKind::Bytes, "{argv:?}");
            assert_eq!(described.lowering, PlanFragment::opaque(), "{argv:?}");
        }
    }

    /// A source ignores whatever input schema the core announces (spec card §5): `gvnix
    /// printenv` runs as the first stage of a pipeline, which the core wires with
    /// `Schema::text()`, and a `printenv` that refused it would not run at all.
    #[test]
    fn an_announced_input_schema_changes_nothing() {
        for input in [
            vec![],
            vec![Schema::text()],
            vec![Schema::text(), crate::schema::schema()],
        ] {
            let described = describe(
                &crate::args::parse_of(&[]),
                &input,
                &Requirements::default(),
                &PlanCtx::default(),
            )
            .expect("describe");
            assert_eq!(described.output, OutputKind::Rows);
            assert_eq!(described.schema.id.to_string(), "coreutils.printenv@1");
            assert_eq!(described.schema.present_names(), vec!["name", "value"]);
            assert_eq!(described.lowering, PlanFragment::opaque());
        }
    }

    /// The field ids the rows are built with are the ids of the announced schema — the one
    /// place `run()` and the schema could drift apart is checked here.
    #[test]
    fn the_field_ids_of_the_rows_are_the_schema_ids() {
        let described = d(&[]);
        assert_eq!(described.schema.field_id("name"), Some(PRINTENV::NAME));
        assert_eq!(described.schema.field_id("value"), Some(PRINTENV::VALUE));
    }
}
