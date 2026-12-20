//! The row schema: one row per record, in the order they are printed (§4 of
//! `docs/applets/tac.md`).

use gvnix_applet_api::prelude::*;

/// The `line` field: the record's own bytes, without its separator.
pub const F_LINE: FieldId = 0;

/// The text schema `gvnix.text@1`, with only `line` present (§4.1).
///
/// `lineno` stays absent: the records are printed in the order the input does not have,
/// so no input numbering survives — the same answer `basename` and `dirname` give for a
/// stage whose rows are not lines of one stream. The `record` field that
/// `docs/applets/tac.md` §3.1 leaves open is not emitted: no gate asks for it, and
/// `line` alone answers `--sql 'SELECT count(*)'` (NOTES.md, "Open questions").
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(&["line"])
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_present_and_lineno_is_not() {
        let s = schema().expect("schema");
        // §4: the shared text schema, its id and fields unchanged.
        assert_eq!(s.id.applet, "gvnix.text");
        assert_eq!(s.id.version, "1");
        assert_eq!(
            s.fields.len(),
            2,
            "line and lineno, as the core declares them"
        );
        assert_eq!(s.present_names(), vec!["line"]);
        // Absent, not missing: the field is still there to name.
        assert!(!s.is_present(s.field_id("lineno").unwrap()));
    }
}
