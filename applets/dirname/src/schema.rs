use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema. `line` is always present;
/// `lineno` is present only when the caller reads it (`describe()`'s `req.fields`, §4.1) —
/// `dirname` has no input stream to number, so it never numbers a row on its own.
pub fn schema_with(present: &[&str]) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(present)
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4/§4.1: the text schema with `line` present and `lineno` not present.
    #[test]
    fn text_schema_with_only_line_present() {
        let s = schema_with(&["line"]).expect("schema");
        assert_eq!(s.id.applet, "gvnix.text");
        assert_eq!(s.present_names(), vec!["line"]);
        let both = schema_with(&["line", "lineno"]).expect("schema with lineno");
        assert_eq!(both.present_names(), vec!["line", "lineno"]);
        let lineno = s.field_id("lineno").expect("the text schema has a lineno");
        assert!(!s.is_present(lineno), "lineno is never computed (§4.1)");
        let line = s.field_id("line").expect("line");
        assert!(s.is_present(line));
    }
}
