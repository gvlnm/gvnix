use crate::args::SysctlArgs;
use gvnix_applet_api::prelude::*;

/// What this invocation emits, for the core to plan around (04 §2.2, spec card §5).
///
/// `sysctl` is a source: it reads no input, and no argument maps to a plan operation —
/// the lowering is `PlanFragment::opaque()`. The mask is spec card §4.1's constant one:
/// **no** argument activates a field, every row carries both `key` and `value`.
///
/// `-h`/`-V` are the exception: the reference prints its own text and exits, with no rows
/// (measured: `gnu-run sysctl -- -h`, `-V`), so those go out as bytes like `cat`'s do
/// (04 §9).
pub fn describe(
    a: &SysctlArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.help || a.version {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described::rows(crate::schema::schema())
        .lowering(PlanFragment::opaque())
        // Spec card §4.3: no pushdown. Which keys exist and which the pattern keeps is
        // known only when the stage runs.
        .supports(Supports::default())
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::SYSCTL;

    fn d(argv: &[&str]) -> SysctlArgs {
        let m = crate::args::command().try_get_matches_from(
            std::iter::once("sysctl".to_string()).chain(argv.iter().map(|s| s.to_string())),
        );
        crate::args::parse(&m.unwrap(), &ParseCtx::default()).expect("parse")
    }

    /// G3: the described schema and the mask, in every invocation form (spec card §5).
    #[test]
    fn the_described_schema_is_sysctl_one_in_every_form() {
        for argv in [
            &[][..],
            &["-n"][..],
            &["kernel.ostype"][..],
            &["-a"][..],
            &["-r", "^kernel", "-a"][..],
        ] {
            let a = d(argv);
            let described =
                describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
            assert_eq!(described.output, OutputKind::Rows, "{argv:?}");
            assert_eq!(
                described.schema.id.to_string(),
                "gvnix.sysctl@1",
                "{argv:?}"
            );
            assert_eq!(described.schema.fields.len(), 2, "{argv:?}");
            assert_eq!(
                described.schema.present_names(),
                vec!["key", "value"],
                "{argv:?}: the mask of spec card §4.1 is constant"
            );
        }
    }

    /// `-h`/`-V`: bytes out, no schema of ours (measured).
    #[test]
    fn help_and_version_are_bytes_not_rows() {
        for argv in [
            &["-h"][..],
            &["-V"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let a = d(argv);
            let described =
                describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
            assert_eq!(described.output, OutputKind::Bytes, "{argv:?}");
            assert_eq!(described.lowering, PlanFragment::opaque(), "{argv:?}");
        }
    }

    /// Spec card §4.3: no pushdown of anything.
    #[test]
    fn the_stage_pushes_nothing_down() {
        let a = d(&["kernel.ostype"]);
        let described =
            describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
        assert!(!described.supports.projection_pushdown);
        assert_eq!(described.supports.filter_pushdown, FilterSupport::None);
    }

    /// The field ids the rows are built with are the ids of the announced schema.
    #[test]
    fn the_field_ids_of_the_rows_are_the_schema_ids() {
        let a = d(&[]);
        let described =
            describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
        assert_eq!(described.schema.field_id("key"), Some(SYSCTL::KEY));
        assert_eq!(described.schema.field_id("value"), Some(SYSCTL::VALUE));
    }
}
