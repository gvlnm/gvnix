use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): `gvnix.text@1`, nothing custom.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    // Spec card §4.1: `line` is the only field present, for every argument vector. `lineno`
    // stays absent — the lines of `yes` are not the lines of any input, and numbering them
    // would announce a value nothing in the applet computes.
    Schema::text()
        .with_present(&["line"])
        .map(Arc::new)
        .map_err(PlanError::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4/§4.1: the id, and only `line` present.
    #[test]
    fn schema_matches_the_spec_card() {
        let s = schema().expect("schema");
        assert_eq!(s.id.applet, "gvnix.text");
        assert_eq!(s.id.version, "1");
        assert_eq!(s.present_names(), vec!["line"]);
        assert!(s.field_id("line").is_some());
    }
}
