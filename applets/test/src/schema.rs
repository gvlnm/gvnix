use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the standard text schema `gvnix.text@1`, with no
/// custom fields. The presence mask is empty (card §4.1: "always | (no rows)") — `test`
/// writes nothing on success or failure, so no field is ever present.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Schema::text()
        .with_present(&[])
        .map_err(PlanError::new)
        .map(Arc::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: the text schema, `gvnix.text@1 = { line, lineno }`, no custom fields.
    #[test]
    fn the_schema_is_the_text_schema() {
        let s = schema().expect("s");
        assert_eq!(s.id.to_string(), "gvnix.text@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["line", "lineno"]);
    }

    /// Spec card §4.1: the mask is empty — no rows are ever produced, so no field is
    /// present, ever (the field list is unchanged: the mask hides, never removes).
    #[test]
    fn no_field_is_ever_present() {
        assert_eq!(schema().expect("s").present_names(), Vec::<String>::new());
        assert_eq!(schema().expect("s").fields.len(), 2);
    }
}
