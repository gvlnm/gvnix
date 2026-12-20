//! Output schema, presence mask and plan lowering (docs/applets/pkill.md §4). Pure: no I/O.

use crate::args::PkillArgs;
use gvnix_applet_api::prelude::*;

/// The rows are `proc.pkill@1` with all four fields present, always (§4.1): every target
/// pkill considered is reported, with what came of it, so a `--sql` over the rows can count
/// the `gone` ones without knowing pkill's internals.
///
/// §4.2: no lowering — which processes exist, and whether a signal reaches one, is not
/// expressible as a plan operation. §4.3: no pushdown. A `WHERE` over these rows filters
/// what is *reported* after the signals went out; it must never decide who is signalled,
/// and since it cannot (the run has already sent by the time a filter could be applied to
/// its result), declaring support would invite exactly that. `-c` counts the rows, so
/// filtering them here would change the printed count too: use the matcher's flags.
pub fn describe(
    a: &PkillArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.display.is_some() {
        // `-h`/`-V` print text and no rows, as pgrep's do.
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    let schema = crate::schema::PKILL
        .with_present(crate::schema::PRESENT)
        .map_err(PlanError::new)?;
    Ok(Described::rows(Arc::new(schema))
        .lowering(PlanFragment::opaque())
        .supports(Supports {
            projection_pushdown: false,
            filter_pushdown: FilterSupport::None,
        })
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::Requirements;

    fn d(args: &[&str], req: Requirements) -> Described {
        let a = crate::args::parse_words(args);
        describe(&a, &[], &req, &PlanCtx::default()).expect("describe")
    }

    #[test]
    fn the_rows_are_the_four_fields_whatever_the_options() {
        for args in [
            &["sh"][..],
            &["-e", "-c", "sh"],
            &["-9", "sh"],
            &["-0", "-f", "sh"],
        ] {
            let d = d(args, Requirements::default());
            assert_eq!(d.output, OutputKind::Rows, "{args:?}");
            assert_eq!(d.schema.id.to_string(), "proc.pkill@1", "{args:?}");
            assert_eq!(
                d.schema.present_names(),
                ["pid", "comm", "signal", "result"],
                "{args:?}"
            );
        }
    }

    #[test]
    fn the_display_options_describe_text() {
        for args in [&["--help"][..], &["-V"]] {
            let d = d(args, Requirements::default());
            assert_eq!(d.output, OutputKind::Bytes, "{args:?}");
            assert_eq!(d.schema.id.to_string(), "gvnix.text@1", "{args:?}");
        }
    }

    /// §4.2, §4.3: nothing is lowered and nothing is pushed down — not even when a query
    /// asks for one field, which is what makes `pkill --select pid x` still signal
    /// everything the matcher selected.
    #[test]
    fn nothing_is_lowered_or_pushed_down() {
        let req = Requirements {
            fields: Some(vec!["pid".to_string()]),
            ..Default::default()
        };
        let d = d(&["sh"], req);
        assert!(!d.supports.projection_pushdown);
        assert_eq!(d.supports.filter_pushdown, FilterSupport::None);
        assert_eq!(
            d.schema.present_names(),
            ["pid", "comm", "signal", "result"],
            "§4.1: the mask does not follow the query"
        );
        assert_eq!(d.lowering, PlanFragment::Opaque, "§4.2");
    }
}
