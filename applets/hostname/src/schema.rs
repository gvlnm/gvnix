use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema `gvnix.text@1` —
/// `{ line: Str|Bytes, lineno: U64 }` — with no custom fields, and only `line` ever
/// present (§4.1, as `arch`'s is): `hostname` generates its one output line, it has no
/// input lines to number.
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

    /// Spec card §4: the schema is `gvnix.text@1` and the §4.1 mask holds `line` only.
    #[test]
    fn the_schema_is_the_text_schema_with_line_present() {
        let s = schema().expect("schema");
        assert_eq!(s.id.to_string(), "gvnix.text@1");
        assert_eq!(s.present_names(), ["line"]);
        assert!(s.field_id("lineno").is_some(), "the field exists, unmasked");
    }
}
