use gvnix_applet_api::prelude::*;

/// The text schema with `line` present (spec card §4: `gvnix.text@1` →
/// `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`; §4.1: `line` is present
/// always). No rows are produced — `unlink` prints nothing on success — so the mask is
/// the only thing the schema says, and `lineno` is never present.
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

    /// Spec card §4/§4.1: the text schema with `line` present and nothing else.
    #[test]
    fn text_schema_with_line_present() {
        let s = schema().expect("schema");
        assert_eq!(s.id.to_string(), "gvnix.text@1");
        assert_eq!(s.present_names(), ["line"]);
        assert_eq!(
            s.fields.len(),
            2,
            "the mask hides fields, never the field list"
        );
        let id = s.field_id("lineno").expect("the text schema has the field");
        assert!(!s.is_present(id), "lineno is never present (§4.1)");
    }
}
