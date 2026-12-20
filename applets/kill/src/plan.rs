//! The description of one `kill` run (`docs/applets/kill.md` §4).
//!
//! Two shapes and nothing between them: a run that signals describes `proc.kill@1` with the
//! three fields of §4.1 — and `comm` too when the query names it (job 326), and a run that
//! prints — `-l`, `-L`, `-h`, `-V`, `--help` — describes the shared text schema, because it
//! writes one block of bytes and makes no row.
//!
//! §4.2 and §4.3 say there is no lowering and no pushdown to declare, so the rows are `Opaque`
//! and `Supports::default()` says "nothing": `kill` has no input port to filter or project, and
//! the pids it acts on are in the arguments, not in a stream.

use gvnix_applet_api::prelude::*;

use crate::args::{Display, KillArgs};

pub fn describe(
    a: &KillArgs,
    _: &[Arc<Schema>],
    r: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if displays(a) {
        // `Schema::text()` as it stands, all its fields, the way `base64` hands it out: the
        // block is written as bytes by `run`, so which fields are "present" changes nothing
        // a reader can see, and a half-empty mask would only make the JSONL of a pipeline
        // differ from the text for no reason.
        return Ok(Described {
            schema: Schema::text(),
            ..Described::text_source()
        });
    }
    // A query that reads `comm` gets it (job 326): `run` then fills it from the pinned
    // process. Nothing else in the requirements changes the mask — kill computes the three
    // fields of §4.1 whatever is asked.
    let asks_comm = r.fields.iter().flatten().any(|f| f == "comm");
    Ok(Described::rows(crate::schema::row(asks_comm)?)
        .lowering(PlanFragment::opaque())
        .supports(Supports::default())
        .build())
}

/// Whether this invocation prints something and leaves, instead of signalling (§4). Every
/// variant of [`Display`] is one of procps' `exit` paths (kill.c:93-117).
pub fn displays(a: &KillArgs) -> bool {
    matches!(
        a.display,
        Some(
            Display::Usage
                | Display::Help
                | Display::Version
                | Display::Signals { .. }
                | Display::Convert(_)
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_words;

    #[test]
    fn a_signalling_run_describes_the_three_fields() {
        for w in [
            &["7"][..],
            &["-9", "7"],
            &["-0", "7"],
            &["--signal", "HUP", "7", "8"],
        ] {
            let d = describe(
                &parse_words(w),
                &[],
                &Requirements::default(),
                &PlanCtx::default(),
            )
            .unwrap();
            assert_eq!(d.output, OutputKind::Rows, "{w:?}");
            assert_eq!(d.schema.id.to_string(), "proc.kill@1", "{w:?}");
            assert_eq!(
                d.schema.present_names(),
                ["pid", "signal", "result"],
                "{w:?}"
            );
            assert!(!d.supports.projection_pushdown, "{w:?}");
            assert_eq!(d.supports.filter_pushdown, FilterSupport::None, "{w:?}");
        }
    }

    /// Job 326: `--select pid,comm` (or any query that reads `comm`) activates the field,
    /// so the column is computed instead of printing empty.
    #[test]
    fn a_query_naming_comm_gets_the_field() {
        let req = Requirements {
            fields: Some(vec!["pid".to_string(), "comm".to_string()]),
            ..Default::default()
        };
        let d = describe(&parse_words(&["-0", "7"]), &[], &req, &PlanCtx::default()).unwrap();
        assert_eq!(
            d.schema.present_names(),
            ["pid", "comm", "signal", "result"]
        );
        // a query that does not name it leaves the mask as §4.1 fixes it
        let req2 = Requirements {
            fields: Some(vec!["pid".to_string()]),
            ..Default::default()
        };
        let d2 = describe(&parse_words(&["-0", "7"]), &[], &req2, &PlanCtx::default()).unwrap();
        assert_eq!(d2.schema.present_names(), ["pid", "signal", "result"]);
    }

    #[test]
    fn a_display_run_describes_text() {
        for w in [
            &["-l"][..],
            &["-l", "9"],
            &["-L"],
            &["-h"],
            &["-V"],
            &["--help"],
        ] {
            let d = describe(
                &parse_words(w),
                &[],
                &Requirements::default(),
                &PlanCtx::default(),
            )
            .unwrap();
            // §4: "text only" is the shared `gvnix.text@1` schema, which the API hands out as
            // `Described::text_source()` for every applet that prints rather than rows; `run`
            // writes the block itself with `StageIo::bytes`, so no row is ever made.
            assert_eq!(d.schema.id.to_string(), "gvnix.text@1", "{w:?}");
            assert_eq!(d.lowering, PlanFragment::Opaque, "{w:?}");
        }
    }

    #[test]
    fn only_a_display_run_displays() {
        assert!(!displays(&parse_words(&["80"])));
        assert!(!displays(&parse_words(&["-9", "80", "7"])));
        for w in [
            &["-l"][..],
            &["-L"],
            &["-h"],
            &["-V"],
            &["--help"],
            &["-l", "x"],
        ] {
            assert!(displays(&parse_words(w)), "{w:?}");
        }
    }
}
