use gvnix_applet_api::prelude::*;

/// The text schema, with **no** field present (spec card §4.1: "always → no output").
/// `sleep` writes nothing on any port: the schema it announces is the text schema, because
/// that is what a stage with no rows declares, and the empty mask is what says "no field is
/// ever computed".
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text().with_present(&[]).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4/§4.1: the text schema with an empty present mask.
    #[test]
    fn text_schema_with_no_field_present() {
        let s = schema().expect("schema");
        assert_eq!(s.id.applet, "gvnix.text");
        assert!(s.present_names().is_empty(), "sleep has no output");
        for name in ["line", "lineno"] {
            let id = s.field_id(name).expect("the text schema has the field");
            assert!(!s.is_present(id), "{name} is never computed (§4.1)");
        }
    }
}
