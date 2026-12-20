use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema, with only `line` ever
/// present (§4.1). `mktemp` writes one line — the path it created — and has no input to
/// number, so `lineno` stays absent (as in `echo`, whose card §4.1 says the same).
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

    /// Spec card §4/§4.1: the text schema, and `line` as the only field it makes present.
    #[test]
    fn the_schema_is_the_text_schema_with_line_only() {
        let s = schema().expect("schema");
        assert_eq!(s.id.to_string(), "gvnix.text@1");
        assert_eq!(s.present_names(), vec!["line"]);
        // the mask hides fields, never the field list
        let all = Schema::text();
        assert_eq!(s.fields.len(), all.fields.len());
        assert_eq!(all.fields.len(), 2);
        assert!(!s.is_present(1), "lineno is absent");
    }
}
