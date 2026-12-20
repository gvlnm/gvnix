//! Output schema and plan (docs/applets/uptime.md §4). Pure: no I/O.

use crate::args::UptimeArgs;
use gvnix_applet_api::prelude::*;

/// The rows are `proc.uptime@1` with all six fields present (§4.1). §4.2 gives the plan
/// lowering as `opaque` and §4.3 no pushdown, so the schema never narrows: the run always
/// reads `/proc/uptime`, `/proc/loadavg` and utmp and emits the one row they make. `-h`,
/// `-V` and `-s` print one line of text and no rows, so they answer bytes with the text
/// schema (as `pidof -h` does).
pub fn describe(
    a: &UptimeArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if let Some(d) = a.display {
        // `-h`, `-V`: text and no rows. `-s`: one line too, but computed at run time.
        let _ = d;
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described::rows(crate::schema::schema()?)
        .lowering(PlanFragment::opaque())
        .supports(Supports::default())
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Display;

    /// [`crate::args::parse`] over a word list; [`parse_words`] of `ps`.
    fn parse_words(words: &[&str]) -> UptimeArgs {
        use std::ffi::OsString;
        let c = ParseCtx {
            args: words.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        let m = crate::args::command()
            .get_matches_from(std::iter::once("uptime").chain(words.iter().copied()));
        crate::args::parse(&m, &c).expect("parse")
    }

    #[test]
    fn the_described_schema_is_the_six_fields() {
        let a = parse_words(&[]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(
            d.schema.present_names(),
            ["time", "up_secs", "users", "load1", "load5", "load15"]
        );
        assert_eq!(d.output, OutputKind::Rows);
    }

    #[test]
    fn the_displays_are_bytes() {
        for (w, want) in [
            (["-h"], Display::Help),
            (["-V"], Display::Version),
            (["-s"], Display::Since),
        ] {
            let a = parse_words(&w);
            assert_eq!(a.display, Some(want));
            let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
            assert_eq!(d.output, OutputKind::Bytes, "{w:?}");
        }
    }

    #[test]
    fn a_query_naming_a_field_that_is_not_there_is_a_plan_error() {
        // §4.1 has no activation to widen: the six fields are always all present.
        let s = crate::schema::UPTIME::schema();
        assert!(s.with_present(&["time", "nope"]).is_err());
        assert_eq!(
            s.with_present(&["users", "time"]).unwrap().present_names(),
            ["time", "users"]
        );
    }
}
